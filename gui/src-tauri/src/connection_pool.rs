//! Multi-window connection pool.
//!
//! A daemon connection is attached to at most one window, so
//! watching N windows takes N connections. This module holds them, plus the
//! one attach-less *control* connection that carries the window-scoped
//! requests (`list_windows`, `list_detections`, `open_window`, `close_window`,
//! `interrupt_window`, `rename_window`), and it is the only place that knows
//! which connection a window id routes to.
//!
//! It also holds each window's [`WindowRecord`], which outlives the window's
//! connections: what the WebView asks of a window is written there whether a
//! connection is attached or not, and an attach restores it from there.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use tokio::sync::Mutex;
use yagura_protocol::{
    ClientMessage, DefaultPalettes, LaunchOptionAlias, McpRegistrationAction, OnNameTaken, Palette,
    PlanInfo, PlanSummary, PromptCarry, RoleEntry, TaskAssignment, TerminalSize, TranscriptPlace,
    WindowInfo, WindowStatus,
};

use crate::commands::{
    ApprovalSettingsReply, AttachmentReadReply, ChatMessagesReply, ChatPostedReply,
    ChatRoomListReply, DaemonHealthReply, DetectionListReply, McpRegistrationRequestedReply,
    McpRegistrationsListedReply, ModelAliasesSavedReply, ModelChoicesRequestedReply,
    OpenWindowReply, ProfileCommandSetReply, ProfileDetailReply, ProfileEnabledSetReply,
    ProfileListReply, RestoreCandidateListReply, RoleDetailReply, RoleListReply,
    TranscriptPlaceReply, UpdateWindowLayoutReply,
};
use crate::events::{DaemonCompatibilityPayload, DaemonConnectedPayload};
use crate::frame_mailbox::FrameMailbox;
use crate::host::GuiHost;
use crate::ipc_client::{DestructiveRequest, ERROR_CODE_SUPERSEDED, IpcClient, IpcError};
use crate::pool_outcomes::{
    ApprovalSyncOutcome, CloseOutcome, DecideApprovalOutcome, map_close_result,
    map_decide_approval_result, map_sync_approvals_result,
};
use crate::window_record::{LinkState, RecordState, SentSize, WindowRecord};

/// How one request wants its control connection established.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ControlConnect {
    /// Start the daemon when none is running.
    Spawn,
    /// Use the daemon that is already running, or fail.
    Existing,
}

/// The connections the GUI holds to the daemon: one per attached window, plus
/// the control connection.
#[derive(Debug)]
pub struct ConnectionPool {
    /// Per-window connections, indexed by window ID.
    windows: Mutex<BTreeMap<String, Arc<IpcClient>>>,
    /// Per-window records, indexed by window ID. Only a live window of the
    /// last daemon list the pool applied has one, so they are bounded by the
    /// daemon's windows; nothing the WebView names creates one.
    records: Mutex<BTreeMap<String, Arc<WindowRecord>>>,
    /// Held across a list's round trip and its application to the records,
    /// so lists are applied in the order the daemon answered them.
    listing: Mutex<()>,
    /// One guard per window ID, held for the whole "already connected? ->
    /// establish -> record" sequence so that the poll loop and an explicit
    /// attach cannot both establish a connection for the same window.
    ///
    /// Entries are reclaimed only while nobody holds the guard: dropping one
    /// out from under a holder would hand the next caller a fresh, uncontended
    /// mutex and bring the race back.
    connect_guards: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    /// The attach-less connection every window-scoped request goes through.
    /// Keeping it separate from the window connections is what stops a
    /// request from depending on any particular window being attached.
    control: Arc<IpcClient>,
    /// Frames the daemon sent that the WebView has not pulled yet.
    frames: Arc<FrameMailbox>,
}

impl Default for ConnectionPool {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectionPool {
    /// Creates a pool with no connections established yet. `control` is
    /// built with [`IpcClient::new`], not [`IpcClient::new_window`]: only
    /// this one connection may register as an approver.
    pub fn new() -> Self {
        Self {
            windows: Mutex::new(BTreeMap::new()),
            records: Mutex::new(BTreeMap::new()),
            listing: Mutex::new(()),
            connect_guards: Mutex::new(BTreeMap::new()),
            control: Arc::new(IpcClient::new()),
            frames: Arc::new(FrameMailbox::new()),
        }
    }

    /// The mailbox the WebView pulls the daemon's frames from.
    pub fn frames(&self) -> &Arc<FrameMailbox> {
        &self.frames
    }

    /// Gives each window id a client of its record, strictly one at a time,
    /// and has `connect` establish it; returns the ids that failed in input
    /// order. The client is in the pool before `connect` runs, so a window
    /// is never attached without its client being there; one that fails is
    /// let go of, and its record kept. An id with no record (a list retired
    /// it meanwhile) is skipped, and so is one that already has a
    /// connection, so calling this twice does not open a second connection
    /// to the same window, unless its link was lost: that connection gave
    /// up, so it is replaced. A window another GUI took over is never
    /// connected again.
    ///
    /// Sequential rather than concurrent: the daemon offers a single pending
    /// endpoint instance at a time, so simultaneous attempts
    /// would race for that one instance.
    ///
    /// The window's guard is held across the check and the establishment, so a
    /// concurrent [`Self::attach_window`] cannot end up with two connections
    /// attached to one window.
    pub async fn connect_windows<F, Fut>(&self, window_ids: &[String], connect: F) -> Vec<String>
    where
        F: Fn(String, Arc<IpcClient>) -> Fut,
        Fut: Future<Output = Result<(), IpcError>>,
    {
        let mut failed = Vec::new();
        for window_id in window_ids {
            let guard = self.connect_guard(window_id).await;
            let _establishing = guard.lock().await;
            let Ok(record) = self.record_or_error(window_id).await else {
                continue;
            };
            let link = record.lock().await.link;
            match (link, self.get_window(window_id).await) {
                (LinkState::Superseded, _) => continue,
                (_, None) => {}
                (LinkState::Lost(_), Some(_)) => self.remove_client(window_id).await,
                (_, Some(_)) => continue,
            }
            let client = Arc::new(IpcClient::new_window(record));
            self.windows
                .lock()
                .await
                .insert(window_id.clone(), Arc::clone(&client));
            if connect(window_id.clone(), client).await.is_err() {
                self.remove_client(window_id).await;
                failed.push(window_id.clone());
            }
        }
        failed
    }

    /// The guard that serialises connection establishment for one window.
    ///
    /// Guards are per window so that establishing a connection, which waits on
    /// the daemon, never blocks input, resize or lookups for other windows.
    async fn connect_guard(&self, window_id: &str) -> Arc<Mutex<()>> {
        let mut guards = self.connect_guards.lock().await;
        Arc::clone(guards.entry(window_id.to_owned()).or_default())
    }

    /// Returns the connection attached to a window, or `None` if the pool
    /// tracks no such window.
    pub async fn get_window(&self, window_id: &str) -> Option<Arc<IpcClient>> {
        let windows = self.windows.lock().await;
        windows.get(window_id).map(Arc::clone)
    }

    /// Stops tracking a window the daemon no longer lists: releases its
    /// connection and drops its record, with the input it held. The
    /// connection is closed deliberately, so it neither reconnects nor
    /// reports a disconnect for a window that is gone on purpose.
    pub async fn remove_window(&self, window_id: &str) {
        self.remove_client(window_id).await;
        self.records.lock().await.remove(window_id);
        self.prune_connect_guard(window_id).await;
        self.frames.discard_window(window_id);
    }

    /// Releases a window's connection, keeping its record for the next one.
    async fn remove_client(&self, window_id: &str) {
        let removed = self.windows.lock().await.remove(window_id);
        if let Some(client) = removed {
            client.disconnect().await;
        }
    }

    /// The window's record.
    ///
    /// # Errors
    /// Returns [`IpcError::WindowNotAttached`] when the window has none.
    async fn record_or_error(&self, window_id: &str) -> Result<Arc<WindowRecord>, IpcError> {
        self.records
            .lock()
            .await
            .get(window_id)
            .map(Arc::clone)
            .ok_or_else(|| IpcError::WindowNotAttached {
                window_id: window_id.to_owned(),
            })
    }

    /// The window's connection when its link is attached: the only time what
    /// the record is told also goes to the daemon at once.
    async fn attached_client(
        &self,
        window_id: &str,
        state: &RecordState,
    ) -> Option<Arc<IpcClient>> {
        if state.link == LinkState::Attached {
            self.get_window(window_id).await
        } else {
            None
        }
    }

    /// Drops the window's guard entry once this map is its last holder, so
    /// that opening and closing windows does not grow the map without bound.
    ///
    /// The count is read under the map lock, which is also the only place a
    /// clone can be taken ([`Self::connect_guard`]), so a guard nobody holds
    /// cannot gain a holder before the entry is gone.
    async fn prune_connect_guard(&self, window_id: &str) {
        let mut guards = self.connect_guards.lock().await;
        if guards
            .get(window_id)
            .is_some_and(|guard| Arc::strong_count(guard) == 1)
        {
            guards.remove(window_id);
        }
    }

    /// Lists the IDs of the windows that have a connection.
    pub async fn window_ids(&self) -> Vec<String> {
        let windows = self.windows.lock().await;
        windows.keys().cloned().collect()
    }

    /// Every window the pool tracks: those with a connection and those with
    /// a record only.
    async fn tracked_ids(&self) -> Vec<String> {
        let mut ids = self.window_ids().await;
        for id in self.records.lock().await.keys() {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids
    }

    /// Attaches to `window_id` on its own connection, establishing one on
    /// first use, at `size`. The window's link reaches the WebView as events,
    /// not as this result. A failed attach lets go of the connection and
    /// keeps the record, which the next window-list poll attaches again.
    ///
    /// Runs under the window's guard: the window either already has a
    /// connection here (re-attaching on it kicks nobody) or it has none and no
    /// other task can be establishing one meanwhile.
    ///
    /// # Errors
    /// Returns [`IpcError::WindowNotAttached`] when no daemon list the pool
    /// applied names the window, and [`IpcError`] when the daemon cannot be
    /// reached, the window does not exist, or another GUI took it over.
    pub async fn attach_window(
        &self,
        app: &impl GuiHost,
        window_id: &str,
        size: Option<TerminalSize>,
    ) -> Result<(), IpcError> {
        let record = self.record_or_error(window_id).await?;
        let attached = {
            let guard = self.connect_guard(window_id).await;
            let _establishing = guard.lock().await;
            {
                let mut state = record.lock().await;
                if state.link == LinkState::Superseded {
                    // Reported again for a view that subscribed after the
                    // first report; the window stays the other GUI's.
                    state.report(app, window_id);
                    return Err(IpcError::Rejected {
                        code: ERROR_CODE_SUPERSEDED.to_owned(),
                        message: "another client took the window over".to_owned(),
                        rejected_argument: None,
                    });
                }
                if state.link == LinkState::Attached {
                    state.move_to(app, window_id, LinkState::Connecting);
                }
            }
            let client = {
                let mut windows = self.windows.lock().await;
                Arc::clone(
                    windows
                        .entry(window_id.to_owned())
                        .or_insert_with(|| Arc::new(IpcClient::new_window(Arc::clone(&record)))),
                )
            };
            match client.attach_window(app, window_id, size).await {
                Ok(_) => Ok(()),
                Err(error) => {
                    // The window-list poll attaches it again on its next tick,
                    // restoring what the record kept.
                    self.remove_client(window_id).await;
                    Err(error)
                }
            }
        };
        // Outside the block, and so past the drop of this call's own clone of
        // the guard, which is what stopped it from being reclaimed.
        if attached.is_err() {
            self.prune_connect_guard(window_id).await;
        }
        attached
    }

    /// Lists the windows the daemon currently manages, after applying the
    /// list to the records.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached.
    pub async fn list_windows(&self, app: &impl GuiHost) -> Result<Vec<WindowInfo>, IpcError> {
        self.control(app).await?;
        self.listed_windows().await
    }

    /// Asks the control connection, as it stands, for the daemon's window
    /// list and applies it to the records before handing it out, so every
    /// window the list names has a record by the time anyone sees the list.
    /// The caller establishes the control connection first.
    ///
    /// A daemon of another wire revision is written nothing, so none of its
    /// windows can be shown: its refusal is read as an empty list, and every
    /// record goes.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the round trip fails.
    pub(crate) async fn listed_windows(&self) -> Result<Vec<WindowInfo>, IpcError> {
        let _listing = self.listing.lock().await;
        let windows = match self.control.list_windows().await {
            Err(IpcError::Unsupported { .. }) => Vec::new(),
            listed => listed?,
        };
        self.track(&windows).await;
        Ok(windows)
    }

    /// Applies `windows` to the records the way a list from the daemon is.
    #[cfg(test)]
    pub(crate) async fn track_window_list(&self, windows: &[WindowInfo]) {
        let _listing = self.listing.lock().await;
        self.track(windows).await;
    }

    /// Retires every tracked window `windows` does not name alive, and makes
    /// a record for each live one that has none: the only place a record is
    /// made. Called under `listing`.
    async fn track(&self, windows: &[WindowInfo]) {
        let live = live_window_ids(windows);
        // Waits for each `disconnect` under `listing`: a later list finds this one applied.
        self.retire_windows_except(&live).await;
        let mut records = self.records.lock().await;
        for window_id in live {
            records.entry(window_id.to_owned()).or_default();
        }
    }

    /// Lists the detection definition names the daemon can offer.
    ///
    /// Goes through the control connection, like every other request that is
    /// not bound to a particular window.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached.
    pub async fn list_detections(
        &self,
        app: &impl GuiHost,
    ) -> Result<DetectionListReply, IpcError> {
        self.control(app).await?.list_detections().await
    }

    /// Lists the launch profiles the daemon can offer.
    ///
    /// Goes through the control connection, like every other request that is
    /// not bound to a particular window.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached.
    pub async fn list_profiles(&self, app: &impl GuiHost) -> Result<ProfileListReply, IpcError> {
        self.control(app).await?.list_profiles().await
    }

    /// Posts a message to the chat room through the control connection: the
    /// GUI posts as the approver it registered as, not as an unidentified
    /// client.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// post.
    pub async fn send_chat(
        &self,
        app: &impl GuiHost,
        room_id: Option<String>,
        body: String,
    ) -> Result<ChatPostedReply, IpcError> {
        self.control(app).await?.send_chat(room_id, body).await
    }

    /// Posts a message to every participant in the chat room but the GUI.
    ///
    /// Goes through the control connection, like [`Self::send_chat`].
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// post.
    pub async fn broadcast_chat(
        &self,
        app: &impl GuiHost,
        room_id: Option<String>,
        body: String,
    ) -> Result<ChatPostedReply, IpcError> {
        self.control(app).await?.broadcast_chat(room_id, body).await
    }

    /// Reads a page of the chat room's history.
    ///
    /// Goes through the control connection, whose caller kind decides what an
    /// omitted `after_seq` means.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn read_chat(
        &self,
        app: &impl GuiHost,
        room_id: Option<String>,
        after_seq: Option<u64>,
        limit: Option<u32>,
    ) -> Result<ChatMessagesReply, IpcError> {
        self.control(app)
            .await?
            .read_chat(room_id, after_seq, limit)
            .await
    }

    /// Lists every chat room the daemon knows of, through the control
    /// connection: the daemon lists rooms only for the approver it registered
    /// this connection as.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn list_chat_rooms(&self, app: &impl GuiHost) -> Result<ChatRoomListReply, IpcError> {
        self.control(app).await?.list_chat_rooms().await
    }

    /// Clears one chat room's history, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn clear_chat_room(
        &self,
        app: &impl GuiHost,
        room_id: String,
    ) -> Result<String, IpcError> {
        self.control(app).await?.clear_chat_room(room_id).await
    }

    /// Deletes one chat room, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn delete_chat_room(
        &self,
        app: &impl GuiHost,
        room_id: String,
    ) -> Result<String, IpcError> {
        self.control(app).await?.delete_chat_room(room_id).await
    }

    /// Lists the plans the daemon lets this GUI see, through the control
    /// connection: the daemon answers it as the approver it registered, which
    /// is what every plan-ledger request from the GUI relies on.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn list_plans(&self, app: &impl GuiHost) -> Result<Vec<PlanSummary>, IpcError> {
        self.control(app).await?.list_plans().await
    }

    /// Reads one plan in full, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn get_plan(
        &self,
        app: &impl GuiHost,
        plan_id: String,
    ) -> Result<PlanInfo, IpcError> {
        self.control(app).await?.get_plan(plan_id).await
    }

    /// Reads part of an attachment, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn read_attachment(
        &self,
        app: &impl GuiHost,
        attachment_id: String,
        offset: Option<u64>,
        length: Option<u64>,
    ) -> Result<AttachmentReadReply, IpcError> {
        self.control(app)
            .await?
            .read_attachment(attachment_id, offset, length)
            .await
    }

    /// Deletes one plan, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn delete_plan(
        &self,
        app: &impl GuiHost,
        plan_id: String,
    ) -> Result<String, IpcError> {
        self.control(app).await?.delete_plan(plan_id).await
    }

    /// Sets the user's assignment override for one task, through the control
    /// connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn set_task_assignment(
        &self,
        app: &impl GuiHost,
        plan_id: String,
        task_id: String,
        assignment: TaskAssignment,
    ) -> Result<PlanInfo, IpcError> {
        self.control(app)
            .await?
            .set_task_assignment(plan_id, task_id, assignment)
            .await
    }

    /// Removes the user's assignment override from one task, through the
    /// control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn clear_task_assignment(
        &self,
        app: &impl GuiHost,
        plan_id: String,
        task_id: String,
    ) -> Result<PlanInfo, IpcError> {
        self.control(app)
            .await?
            .clear_task_assignment(plan_id, task_id)
            .await
    }

    /// Names a window as a plan's owner, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn set_plan_owner(
        &self,
        app: &impl GuiHost,
        plan_id: String,
        window_id: String,
    ) -> Result<PlanInfo, IpcError> {
        self.control(app)
            .await?
            .set_plan_owner(plan_id, window_id)
            .await
    }

    /// Approves a plan awaiting review, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn approve_plan(
        &self,
        app: &impl GuiHost,
        plan_id: String,
        version: u64,
    ) -> Result<PlanInfo, IpcError> {
        self.control(app)
            .await?
            .approve_plan(plan_id, version)
            .await
    }

    /// Clears the review marks of a plan, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn mark_plan_seen(
        &self,
        app: &impl GuiHost,
        plan_id: String,
        version: u64,
    ) -> Result<PlanInfo, IpcError> {
        self.control(app)
            .await?
            .mark_plan_seen(plan_id, version)
            .await
    }

    /// Reads the role-to-assignment table, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn list_roles(&self, app: &impl GuiHost) -> Result<RoleListReply, IpcError> {
        self.control(app).await?.list_roles().await
    }

    /// Replaces the whole role-to-assignment table, through the control
    /// connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// table.
    pub async fn save_roles(
        &self,
        app: &impl GuiHost,
        roles: Vec<RoleEntry>,
        default_role: Option<String>,
        carry_prompts: Vec<PromptCarry>,
    ) -> Result<RoleListReply, IpcError> {
        self.control(app)
            .await?
            .save_roles(roles, default_role, carry_prompts)
            .await
    }

    /// Reads one role's row and prompt, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn get_role(
        &self,
        app: &impl GuiHost,
        name: Option<String>,
    ) -> Result<RoleDetailReply, IpcError> {
        self.control(app).await?.get_role(name).await
    }

    /// Writes or deletes one role's prompt file, through the control
    /// connection: the daemon accepts the write only from the approver.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// write.
    pub async fn save_role_prompt(
        &self,
        app: &impl GuiHost,
        name: String,
        text: Option<String>,
        seen_text: Option<String>,
    ) -> Result<RoleDetailReply, IpcError> {
        self.control(app)
            .await?
            .save_role_prompt(name, text, seen_text)
            .await
    }

    /// Asks for the models a profile's `model` launch option can take,
    /// through the control connection. The list arrives later as a push on
    /// that connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn list_model_choices(
        &self,
        app: &impl GuiHost,
        profile: String,
        request_id: u64,
    ) -> Result<ModelChoicesRequestedReply, IpcError> {
        self.control(app)
            .await?
            .list_model_choices(profile, request_id)
            .await
    }

    /// Replaces the values of a profile's model aliases, through the control
    /// connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// aliases.
    pub async fn save_model_aliases(
        &self,
        app: &impl GuiHost,
        profile: String,
        aliases: Vec<LaunchOptionAlias>,
    ) -> Result<ModelAliasesSavedReply, IpcError> {
        self.control(app)
            .await?
            .save_model_aliases(profile, aliases)
            .await
    }

    /// Turns a profile's launching on or off, through the control
    /// connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn set_profile_enabled(
        &self,
        app: &impl GuiHost,
        profile: String,
        enabled: bool,
    ) -> Result<ProfileEnabledSetReply, IpcError> {
        self.control(app)
            .await?
            .set_profile_enabled(profile, enabled)
            .await
    }

    /// Reads every value a profile uses, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn get_profile_detail(
        &self,
        app: &impl GuiHost,
        profile: String,
    ) -> Result<ProfileDetailReply, IpcError> {
        self.control(app).await?.get_profile_detail(profile).await
    }

    /// Sets or puts back a profile's argv on this host, through the control
    /// connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn set_profile_command(
        &self,
        app: &impl GuiHost,
        profile: String,
        argv: Option<Vec<String>>,
    ) -> Result<ProfileCommandSetReply, IpcError> {
        self.control(app)
            .await?
            .set_profile_command(profile, argv)
            .await
    }

    /// Gives the daemon the palettes a window it opens from now on answers
    /// color queries with, through the control connection. Neither connects
    /// nor starts a daemon: the control connection sends them once its next
    /// connection opens.
    ///
    /// # Errors
    /// Returns [`IpcError`] when a connected daemon could not be written to.
    pub async fn set_default_palettes(
        &self,
        app: &impl GuiHost,
        palettes: DefaultPalettes,
    ) -> Result<(), IpcError> {
        self.control.set_default_palettes(app, palettes).await
    }

    /// Reads the daemon's current approval settings, through the control
    /// connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn get_approval_settings(
        &self,
        app: &impl GuiHost,
    ) -> Result<ApprovalSettingsReply, IpcError> {
        self.control(app).await?.get_approval_settings().await
    }

    /// Turns automatic approval of one destructive tool on or off, through
    /// the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn set_auto_approve(
        &self,
        app: &impl GuiHost,
        tool: String,
        auto_approve: bool,
    ) -> Result<ApprovalSettingsReply, IpcError> {
        self.control(app)
            .await?
            .set_auto_approve(tool, auto_approve)
            .await
    }

    /// Turns the plan review gate on or off, through the control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn set_plan_approval_required(
        &self,
        app: &impl GuiHost,
        required: bool,
    ) -> Result<ApprovalSettingsReply, IpcError> {
        self.control(app)
            .await?
            .set_plan_approval_required(required)
            .await
    }

    /// Asks which profiles describe how to register the MCP bridge with their
    /// CLI, through the control connection. Each row's state arrives later as
    /// a push on that connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn list_mcp_registrations(
        &self,
        app: &impl GuiHost,
        request_id: u64,
    ) -> Result<McpRegistrationsListedReply, IpcError> {
        self.control(app)
            .await?
            .list_mcp_registrations(request_id)
            .await
    }

    /// Asks the daemon to change one profile's MCP registration, through the
    /// control connection. The outcome arrives later as a push on that
    /// connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn run_mcp_registration(
        &self,
        app: &impl GuiHost,
        profile: String,
        action: McpRegistrationAction,
        request_id: u64,
    ) -> Result<McpRegistrationRequestedReply, IpcError> {
        self.control(app)
            .await?
            .run_mcp_registration(profile, action, request_id)
            .await
    }

    /// Opens a new window and returns the id the daemon assigned to it,
    /// together with the detection definition's load warning, if any.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or refuses to
    /// open the window.
    // One parameter per `open_window` wire argument, plus the host.
    #[allow(clippy::too_many_arguments)]
    pub async fn open_window(
        &self,
        app: &impl GuiHost,
        command: Vec<String>,
        cwd: Option<String>,
        name: Option<String>,
        on_name_taken: OnNameTaken,
        detection: Option<String>,
        vendor: Option<String>,
    ) -> Result<OpenWindowReply, IpcError> {
        self.control(app)
            .await?
            .open_window(command, cwd, name, on_name_taken, detection, vendor)
            .await
    }

    /// Opens a new window from a launch profile, which supplies the command,
    /// the detection definition and the vendor badge. A `role` without a
    /// `profile` takes the profile from the role's row.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, does not know
    /// the profile or role, or refuses to open the window.
    // One parameter per `open_window` wire argument, plus the host.
    #[allow(clippy::too_many_arguments)]
    pub async fn open_window_from_profile(
        &self,
        app: &impl GuiHost,
        profile: Option<String>,
        role: Option<String>,
        cwd: Option<String>,
        name: Option<String>,
        on_name_taken: OnNameTaken,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<OpenWindowReply, IpcError> {
        self.control(app)
            .await?
            .open_window_from_profile(profile, role, cwd, name, on_name_taken, model, effort)
            .await
    }

    /// Asks where a window's transcript is, through the control connection:
    /// the daemon tells it to the approver alone.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, knows no place,
    /// or rejects the request.
    pub async fn get_transcript_place(
        &self,
        app: &impl GuiHost,
        window_id: String,
        profile: Option<String>,
    ) -> Result<TranscriptPlaceReply, IpcError> {
        self.control(app)
            .await?
            .get_transcript_place(window_id, profile)
            .await
    }

    /// Opens a window that goes on with the work of `window_id`, through the
    /// control connection: the daemon takes it from the approver alone.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, the place is no
    /// longer the one seen, or the daemon refuses to open the window.
    pub async fn continue_window(
        &self,
        app: &impl GuiHost,
        window_id: String,
        profile: String,
        cwd: Option<String>,
        request: String,
        seen: TranscriptPlace,
    ) -> Result<OpenWindowReply, IpcError> {
        self.control(app)
            .await?
            .continue_window(window_id, profile, cwd, request, seen)
            .await
    }

    /// Lists the windows whose holder ended without the window being closed,
    /// for the restore UI; the daemon removes what it returns at its next
    /// start. Goes through the control connection, like every other request that is
    /// not bound to a particular window.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached.
    pub async fn list_restore_candidates(
        &self,
        app: &impl GuiHost,
    ) -> Result<RestoreCandidateListReply, IpcError> {
        self.control(app).await?.list_restore_candidates().await
    }

    /// Asks the daemon what keeps it from opening windows, through the
    /// control connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached.
    pub async fn get_daemon_health(
        &self,
        app: &impl GuiHost,
    ) -> Result<DaemonHealthReply, IpcError> {
        self.control(app).await?.get_daemon_health(app).await
    }

    /// Reports a window's presentation layout to the daemon, verbatim.
    ///
    /// Connects without starting a daemon: this is a report about what the
    /// view shows, and there is nothing to tell a daemon that is not running.
    ///
    /// # Errors
    /// Returns [`IpcError`] when no daemon is running or it cannot be
    /// reached, the window does not exist, or the daemon rejects the layout
    /// as too large.
    pub async fn update_window_layout(
        &self,
        app: &impl GuiHost,
        window_id: &str,
        layout_json: String,
    ) -> Result<UpdateWindowLayoutReply, IpcError> {
        self.control_connected(app, ControlConnect::Existing)
            .await?
            .update_window_layout(window_id, layout_json)
            .await
    }

    /// The whole close path as one result: connecting to a running daemon,
    /// confirming the approver registration, and the round trip itself.
    /// Folding them together is what lets [`ConnectionPool::close_window`]
    /// map an unreachable daemon, which fails before the round trip.
    ///
    /// # Errors
    /// Returns [`IpcError`] when no daemon is running or it cannot be
    /// reached, this connection has not registered as an approver yet
    /// ([`IpcError::ApproverNotRegistered`]), or the daemon rejects the
    /// request.
    async fn close_round_trip(
        &self,
        app: &impl GuiHost,
        window_id: &str,
        force: Option<bool>,
    ) -> Result<(), IpcError> {
        self.send_destructive(
            app,
            ControlConnect::Existing,
            &DestructiveRequest::close_window(window_id, force),
        )
        .await
    }

    /// Closes a window, terminating its process tree, and lets go of its
    /// connection. Its record goes with the next daemon list that no longer
    /// names the window, so a window the close did not end keeps it.
    ///
    /// GUI-originated closes bypass the daemon's human approval gate
    /// entirely once this connection has registered as an approver, so the
    /// request is refused here rather than sent
    /// unregistered.
    ///
    /// Every outcome drops the window's connection: it is unusable whether
    /// the daemon closed the window, holds no such window, or cannot be
    /// reached -- and a window that is in fact alive is attached again by the
    /// next reconcile.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon rejects the request for any
    /// reason other than the window not existing, answers off-contract,
    /// speaks another wire revision ([`IpcError::Unsupported`]), or this
    /// connection has not registered as an approver yet
    /// ([`IpcError::ApproverNotRegistered`]).
    pub async fn close_window(
        &self,
        app: &impl GuiHost,
        window_id: &str,
        force: Option<bool>,
    ) -> Result<CloseOutcome, IpcError> {
        let outcome = map_close_result(self.close_round_trip(app, window_id, force).await)?;
        self.remove_client(window_id).await;
        Ok(outcome)
    }

    /// Sends an interrupt signal to a window's child process.
    ///
    /// GUI-originated interrupts bypass the daemon's human approval gate
    /// entirely once this connection has registered as an approver, so the
    /// request is refused here rather than sent
    /// unregistered.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision ([`IpcError::Unsupported`]), the window does not exist,
    /// or this connection has not registered as an approver yet
    /// ([`IpcError::ApproverNotRegistered`]).
    pub async fn interrupt_window(
        &self,
        app: &impl GuiHost,
        window_id: &str,
    ) -> Result<(), IpcError> {
        self.send_destructive(
            app,
            ControlConnect::Spawn,
            &DestructiveRequest::interrupt_window(window_id),
        )
        .await
    }

    /// Settles one pending approval request.
    ///
    /// A request the daemon no longer has pending (`approval_not_pending` --
    /// already decided elsewhere, or expired) is reported as
    /// [`DecideApprovalOutcome::NotPending`] rather than an error: the
    /// approver's decision itself was not refused, it simply arrived too
    /// late to matter.
    ///
    /// # Errors
    /// Returns [`IpcError`] for a rejection other than `approval_not_pending`,
    /// and when the daemon cannot be reached and cannot be started. Once the
    /// decision is handed to a connection, no answer (a failed write, a lost
    /// connection or no open generation) is not an error: it returns
    /// `Ok(`[`DecideApprovalOutcome::Unconfirmed`]`)`, because the daemon may
    /// have applied it.
    pub async fn decide_approval(
        &self,
        app: &impl GuiHost,
        request_id: &str,
        approved: bool,
    ) -> Result<DecideApprovalOutcome, IpcError> {
        map_decide_approval_result(
            self.control(app)
                .await?
                .decide_approval(request_id, approved)
                .await,
        )
    }

    /// Pulls the requests pending for this GUI's approver registration, so the
    /// WebView starts from the daemon's list instead of from whatever events
    /// happened to arrive after its subscription opened.
    ///
    /// [`ControlConnect::Existing`], not [`ControlConnect::Spawn`]: a pull is
    /// a resynchronisation of a running daemon, so a missing daemon is
    /// reported rather than started.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// registration for a reason other than refusing this approver (which is
    /// reported as [`ApprovalSyncOutcome::Refused`]).
    pub async fn sync_approvals(
        &self,
        app: &impl GuiHost,
    ) -> Result<ApprovalSyncOutcome, IpcError> {
        self.control_connected(app, ControlConnect::Existing)
            .await?;
        map_sync_approvals_result(self.control.sync_approvals(app).await)
    }

    /// Writes `request` on the control connection only once it is open and
    /// registered as the approver: the gate of the destructive operations,
    /// which the daemon lets through without asking a human once this
    /// connection is the approver. The gate weighs the request it writes.
    ///
    /// `connect` follows the caller's intent: an operation on a live window
    /// starts a daemon when none runs, whereas tidying the view up does not.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached,
    /// [`IpcError::Unsupported`] when it speaks another wire revision, which
    /// `request` is never written to,
    /// [`IpcError::ApproverNotRegistered`] when the open connection's
    /// registration was refused, and as [`IpcClient::send_destructive`].
    async fn send_destructive(
        &self,
        app: &impl GuiHost,
        connect: ControlConnect,
        request: &DestructiveRequest,
    ) -> Result<(), IpcError> {
        let control = self.control_connected(app, connect).await?;
        // Such a daemon was never asked to register, so its refusal is the
        // wire's, not the registration's.
        control.weigh(request.message())?;
        // Opening settles the registration, so a connection that opened with
        // it refused stays unregistered until another generation opens.
        if !control.is_approver_registered() {
            return Err(IpcError::ApproverNotRegistered);
        }
        control.send_destructive(request).await
    }

    /// Renames a window and returns the name as the daemon stored it.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, the window
    /// does not exist, or the name is invalid.
    pub async fn rename_window(
        &self,
        app: &impl GuiHost,
        window_id: &str,
        name: &str,
    ) -> Result<String, IpcError> {
        self.control(app)
            .await?
            .rename_window(window_id, name)
            .await
    }

    /// Sends an already validated message to the connection attached to
    /// `window_id`; the daemon applies it to that connection's window. For a
    /// message that is not worth keeping while the window is not attached.
    ///
    /// # Errors
    /// Returns [`IpcError::WindowNotAttached`] when no connection serves that
    /// window, and [`IpcError`] when the write fails.
    pub async fn send_to_window(
        &self,
        window_id: &str,
        message: &ClientMessage,
    ) -> Result<(), IpcError> {
        self.window_or_error(window_id).await?.send(message).await
    }

    /// Reads the text selected in `window_id`; `None` when nothing is
    /// selected.
    ///
    /// # Errors
    /// Returns [`IpcError::WindowNotAttached`] when no connection serves that
    /// window, and [`IpcError`] when the round trip fails.
    pub async fn copy_selection(&self, window_id: &str) -> Result<Option<String>, IpcError> {
        self.window_or_error(window_id)
            .await?
            .copy_selection()
            .await
    }

    /// Records the size `window_id` is drawn at, and resizes its PTY when the
    /// window is attached and was not given this size on this connection
    /// already. A window that is not attached is given it by its next attach.
    ///
    /// # Errors
    /// Returns [`IpcError::WindowNotAttached`] when the pool has no record of
    /// that window, and [`IpcError`] when the write fails.
    pub async fn resize(&self, window_id: &str, cols: u16, rows: u16) -> Result<(), IpcError> {
        let record = self.record_or_error(window_id).await?;
        let mut state = record.lock().await;
        let size = TerminalSize { cols, rows };
        state.size = Some(size);
        let Some(client) = self.attached_client(window_id, &state).await else {
            return Ok(());
        };
        let sent = SentSize {
            size: Some(size),
            connection: client.connection_id(),
        };
        if state.sent == Some(sent) {
            return Ok(());
        }
        client.resize(cols, rows).await?;
        state.sent = Some(sent);
        Ok(())
    }

    /// Records whether `window_id` is on screen, and tells the daemon at once
    /// when the window is attached.
    ///
    /// # Errors
    /// Returns [`IpcError::WindowNotAttached`] when the pool has no record of
    /// that window, and [`IpcError`] when the write fails.
    pub async fn set_window_visible(&self, window_id: &str, visible: bool) -> Result<(), IpcError> {
        let record = self.record_or_error(window_id).await?;
        let mut state = record.lock().await;
        state.visible = Some(visible);
        match self.attached_client(window_id, &state).await {
            Some(client) => client.send(&ClientMessage::SetVisible { visible }).await,
            None => Ok(()),
        }
    }

    /// Records the colors `window_id` is drawn with, and gives them to the
    /// daemon at once when the window is attached.
    ///
    /// # Errors
    /// Returns [`IpcError::WindowNotAttached`] when the pool has no record of
    /// that window, and [`IpcError`] when the write fails.
    pub async fn set_window_palette(
        &self,
        window_id: &str,
        palette: Palette,
    ) -> Result<(), IpcError> {
        let record = self.record_or_error(window_id).await?;
        let mut state = record.lock().await;
        state.palette = Some(palette.clone());
        match self.attached_client(window_id, &state).await {
            Some(client) => client.send(&ClientMessage::SetPalette(palette)).await,
            None => Ok(()),
        }
    }

    /// Sends one already validated input to `window_id`. While the window is
    /// not attached the input is held, in the order it came, for its next
    /// attach to deliver; a window that cannot be reached drops it. "Sent"
    /// means written to the connection, not read by the daemon.
    ///
    /// # Errors
    /// Returns [`IpcError::WindowNotAttached`] when the pool has no record of
    /// that window, [`IpcError::InvalidArgument`] when the input held is past
    /// its bound, and [`IpcError`] when the daemon refuses the write.
    pub async fn send_window_input(
        &self,
        window_id: &str,
        input: &ClientMessage,
    ) -> Result<(), IpcError> {
        let record = self.record_or_error(window_id).await?;
        let mut state = record.lock().await;
        match state.link {
            LinkState::Lost(_) | LinkState::Superseded | LinkState::Exited => Ok(()),
            LinkState::Connecting => state.hold(input),
            // Held input goes first, so a later input does not overtake it.
            LinkState::Attached if state.has_pending() => state.hold(input),
            LinkState::Attached => {
                let Some(client) = self.get_window(window_id).await else {
                    return state.hold(input);
                };
                match client.send(input).await {
                    // The connection just dropped: the reconnect delivers it.
                    Err(IpcError::NotConnected | IpcError::Write) => state.hold(input),
                    sent => sent,
                }
            }
        }
    }

    /// The control connection, established the way `connect` asks for before
    /// it is handed out. Starting a daemon is a side effect a caller opts
    /// into: making a window, or acting on one that is live, is worth
    /// starting one for; tidying the view up after a close is not.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the connection cannot be established --
    /// which, for [`ControlConnect::Existing`], includes no daemon running.
    pub(crate) async fn control_connected(
        &self,
        app: &impl GuiHost,
        connect: ControlConnect,
    ) -> Result<&Arc<IpcClient>, IpcError> {
        match connect {
            ControlConnect::Existing => {
                self.control.connect_existing(app).await?;
                Ok(&self.control)
            }
            ControlConnect::Spawn => self.control(app).await,
        }
    }

    /// The control connection, connected (starting the daemon when none is
    /// running) before it is handed out.
    async fn control(&self, app: &impl GuiHost) -> Result<&Arc<IpcClient>, IpcError> {
        self.control.connect(app).await?;
        Ok(&self.control)
    }

    /// Brings a daemon up when none is running, returning once one accepts
    /// the control connection, before that connection opens: whether a
    /// daemon runs is all the recovery supervisor asks.
    ///
    /// This is the entry point the application takes on its own initiative;
    /// every other start follows a user action. A caller that only wants to
    /// know whether a daemon is there uses
    /// [`Self::has_live_control_connection`] instead.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon can neither be reached nor
    /// started.
    pub(crate) async fn ensure_daemon_running(&self, app: &impl GuiHost) -> Result<(), IpcError> {
        self.control.reach_daemon(app).await
    }

    /// Whether the daemon answers the control connection right now: it
    /// accepted it, the connection is open, or the daemon answered while it
    /// was opening.
    ///
    /// Side-effect free, unlike [`Self::control_connected`], which
    /// establishes the connection before handing it out: an observation must
    /// not be what repairs the thing it observes.
    pub(crate) async fn has_live_control_connection(&self) -> bool {
        self.control.is_connected().await
    }

    /// The control connection as it stands, without connecting it or
    /// starting a daemon.
    #[cfg(test)]
    pub(crate) fn control_connection(&self) -> &Arc<IpcClient> {
        &self.control
    }

    /// The daemon start the control connection last announced, `None` before
    /// the first. Kept after it is sent, for a WebView that starts listening
    /// later.
    pub(crate) fn daemon_connection(&self) -> Option<DaemonConnectedPayload> {
        self.control.daemon_connection()
    }

    /// Whether the control connection is open to a daemon of another wire
    /// revision, for a WebView that starts listening after a change went out.
    pub(crate) fn daemon_compatibility(&self) -> DaemonCompatibilityPayload {
        self.control.daemon_compatibility()
    }

    async fn window_or_error(&self, window_id: &str) -> Result<Arc<IpcClient>, IpcError> {
        self.get_window(window_id)
            .await
            .ok_or_else(|| IpcError::WindowNotAttached {
                window_id: window_id.to_owned(),
            })
    }

    /// Gives every live window the daemon reports a connection of its own.
    /// Ids that fail to connect are left out and retried on the next poll.
    /// Retiring the windows that are gone or have exited is the list's, done
    /// when it was applied.
    pub(crate) async fn reconcile(&self, app: &impl GuiHost, windows: &[WindowInfo]) {
        let ids: Vec<String> = live_window_ids(windows)
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        let _failed = self
            .connect_windows(&ids, |window_id, client: Arc<IpcClient>| {
                let app = app.clone();
                async move {
                    client
                        .attach_window(&app, &window_id, None)
                        .await
                        .map(|_| ())
                }
            })
            .await;
    }

    /// Tears down the connection and record of every tracked window not in
    /// `live`.
    ///
    /// Tearing an exited window's connection down is what keeps the daemon
    /// able to evict its entry: only entries that are exited *and* unattached
    /// can be evicted.
    async fn retire_windows_except(&self, live: &[&str]) {
        for tracked in self.tracked_ids().await {
            if !live.contains(&tracked.as_str()) {
                self.remove_window(&tracked).await;
            }
        }
    }
}

/// The ids of the windows that still want a connection: every one the daemon
/// reports except those that have exited.
fn live_window_ids(windows: &[WindowInfo]) -> Vec<&str> {
    windows
        .iter()
        .filter(|window| window.status != WindowStatus::Exited)
        .map(|window| window.window_id.as_str())
        .collect()
}

#[cfg(test)]
mod host_tests;

#[cfg(test)]
mod tests {
    use std::sync::Arc as StdArc;

    use tokio::sync::{Barrier, Mutex as TokioMutex};

    use super::*;

    /// Records connection-establishment events in the order they occur so
    /// tests can assert on interleaving (or lack thereof).
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Event {
        Start(String),
        End(String),
    }

    #[tokio::test]
    async fn connect_windows_establishes_connections_strictly_one_at_a_time() {
        // Only a strictly sequential implementation can produce this exact
        // interleaving of Start/End events.
        let log = StdArc::new(TokioMutex::new(Vec::new()));
        let pool = ConnectionPool::new();
        let ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];

        listed(&pool, &ids).await;

        let log_for_connect = StdArc::clone(&log);
        let failed = pool
            .connect_windows(&ids, move |id: String, _client: StdArc<IpcClient>| {
                let log = StdArc::clone(&log_for_connect);
                async move {
                    log.lock().await.push(Event::Start(id.clone()));
                    tokio::task::yield_now().await;
                    log.lock().await.push(Event::End(id.clone()));
                    Ok(())
                }
            })
            .await;

        assert!(failed.is_empty());
        let log = log.lock().await.clone();
        assert_eq!(
            log,
            vec![
                Event::Start("a".to_string()),
                Event::End("a".to_string()),
                Event::Start("b".to_string()),
                Event::End("b".to_string()),
                Event::Start("c".to_string()),
                Event::End("c".to_string()),
            ]
        );
    }

    #[tokio::test]
    async fn concurrent_execution_of_the_same_recording_logic_interleaves() {
        // Keeps the sequential assertion above from being a truism: the same
        // Start-yield-End logic run concurrently produces a log it would reject.
        let log = StdArc::new(TokioMutex::new(Vec::new()));
        let barrier = StdArc::new(Barrier::new(3));
        let mut tasks = Vec::new();

        for id in ["a", "b", "c"] {
            let log = StdArc::clone(&log);
            let barrier = StdArc::clone(&barrier);
            tasks.push(tokio::spawn(async move {
                log.lock().await.push(Event::Start(id.to_string()));
                barrier.wait().await;
                log.lock().await.push(Event::End(id.to_string()));
            }));
        }
        for task in tasks {
            task.await.expect("spawned task panicked");
        }

        let log = log.lock().await.clone();
        assert_eq!(log.len(), 6);
        let starts_before_ends = log[0..3].iter().all(|e| matches!(e, Event::Start(_)));
        let ends_after = log[3..6].iter().all(|e| matches!(e, Event::End(_)));
        assert!(
            starts_before_ends && ends_after,
            "expected all Starts to precede all Ends under concurrent execution, got {log:?}"
        );

        let strict_sequential = vec![
            Event::Start("a".to_string()),
            Event::End("a".to_string()),
            Event::Start("b".to_string()),
            Event::End("b".to_string()),
            Event::Start("c".to_string()),
            Event::End("c".to_string()),
        ];
        assert_ne!(log, strict_sequential);
    }

    #[tokio::test]
    async fn connect_windows_returns_failed_ids_in_input_order() {
        let ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];

        let pool = ConnectionPool::new();
        listed(&pool, &ids).await;

        let failed = pool
            .connect_windows(&ids, |id: String, _client: StdArc<IpcClient>| async move {
                if id == "b" {
                    Err(IpcError::ConnectTimeout)
                } else {
                    Ok(())
                }
            })
            .await;

        assert_eq!(failed, vec!["b".to_string()]);
    }

    #[tokio::test]
    async fn connect_windows_reports_multiple_failures_in_input_order() {
        let ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];

        let pool = ConnectionPool::new();
        listed(&pool, &ids).await;

        let failed = pool
            .connect_windows(&ids, |id: String, _client: StdArc<IpcClient>| async move {
                if id == "a" || id == "c" {
                    Err(IpcError::ConnectTimeout)
                } else {
                    Ok(())
                }
            })
            .await;

        assert_eq!(failed, vec!["a".to_string(), "c".to_string()]);
    }

    #[tokio::test]
    async fn has_live_control_connection_is_false_for_a_freshly_created_pool() {
        let pool = ConnectionPool::new();
        assert!(!pool.has_live_control_connection().await);
    }

    #[tokio::test]
    async fn get_remove_window_ids_are_independent_per_window_and_connecting_twice_does_not_duplicate()
     {
        let pool = ConnectionPool::new();
        let ids = vec!["a".to_string(), "b".to_string()];
        listed(&pool, &ids).await;
        let failed = pool
            .connect_windows(&ids, |_id: String, _client: StdArc<IpcClient>| async move {
                Ok(())
            })
            .await;
        assert!(failed.is_empty());

        // Re-connecting the same id must not duplicate the entry.
        let again = vec!["a".to_string()];
        let failed_again = pool
            .connect_windows(
                &again,
                |_id: String, _client: StdArc<IpcClient>| async move { Ok(()) },
            )
            .await;
        assert!(failed_again.is_empty());

        let mut ids_now = pool.window_ids().await;
        ids_now.sort();
        assert_eq!(ids_now, vec!["a".to_string(), "b".to_string()]);

        assert!(pool.get_window("a").await.is_some());
        assert!(pool.get_window("b").await.is_some());
        assert!(pool.get_window("nonexistent").await.is_none());

        pool.remove_window("a").await;
        assert!(pool.get_window("a").await.is_none());
        assert!(pool.get_window("b").await.is_some());
    }

    /// Applies a list that names `ids` as running windows, so each has a record.
    async fn listed(pool: &ConnectionPool, ids: &[String]) {
        let windows: Vec<WindowInfo> = ids
            .iter()
            .map(|id| window_info(id, WindowStatus::Running))
            .collect();
        pool.track_window_list(&windows).await;
    }

    async fn pool_with_windows(ids: &[&str]) -> ConnectionPool {
        let pool = ConnectionPool::new();
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
        listed(&pool, &ids).await;
        let failed = pool
            .connect_windows(&ids, |_id: String, _client: StdArc<IpcClient>| async move {
                Ok(())
            })
            .await;
        assert!(failed.is_empty());
        pool
    }

    #[tokio::test]
    async fn concurrent_connects_for_one_window_establish_a_single_connection() {
        let pool = ConnectionPool::new();
        let calls = StdArc::new(std::sync::atomic::AtomicUsize::new(0));
        let ids = vec!["a".to_owned()];
        listed(&pool, &ids).await;
        let connect = |_id: String, _client: StdArc<IpcClient>| {
            let calls = StdArc::clone(&calls);
            async move {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                // Suspends mid-establishment so the other connect runs meanwhile.
                tokio::task::yield_now().await;
                Ok::<_, IpcError>(())
            }
        };

        let (first, second) = tokio::join!(
            pool.connect_windows(&ids, &connect),
            pool.connect_windows(&ids, &connect)
        );

        assert!(first.is_empty() && second.is_empty());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn removing_a_window_reclaims_its_connect_guard() {
        let pool = pool_with_windows(&["a"]).await;

        pool.remove_window("a").await;

        assert!(!pool.connect_guards.lock().await.contains_key("a"));
    }

    #[tokio::test]
    async fn a_connect_guard_someone_holds_survives_the_window_removal() {
        let pool = pool_with_windows(&["a"]).await;
        let held = pool.connect_guard("a").await;

        pool.remove_window("a").await;

        assert!(StdArc::ptr_eq(&held, &pool.connect_guard("a").await));
    }

    #[tokio::test]
    async fn requests_to_a_window_without_a_connection_report_it_as_not_attached() {
        let pool = ConnectionPool::new();

        let sent = pool
            .send_to_window("gone", &ClientMessage::ClearSelection)
            .await;
        let copied = pool.copy_selection("gone").await;
        let resized = pool.resize("gone", 80, 24).await;

        assert!(names_gone_as_not_attached(
            &sent.expect_err("send must fail")
        ));
        assert!(names_gone_as_not_attached(
            &copied.expect_err("copy must fail")
        ));
        assert!(names_gone_as_not_attached(
            &resized.expect_err("resize must fail")
        ));

        // Refusing a window nobody listed leaves no record behind for it, so
        // asking again is refused the same way.
        let input = ClientMessage::Text {
            text: "x".to_owned(),
        };
        for _ in 0..2 {
            let held = pool.send_window_input("gone", &input).await;
            assert!(names_gone_as_not_attached(
                &held.expect_err("input must fail")
            ));
            let shown = pool.set_window_visible("gone", false).await;
            assert!(names_gone_as_not_attached(
                &shown.expect_err("visibility must fail")
            ));
        }
    }

    fn names_gone_as_not_attached(error: &IpcError) -> bool {
        matches!(error, IpcError::WindowNotAttached { window_id } if window_id == "gone")
    }

    #[tokio::test]
    async fn the_frames_of_a_removed_window_never_reach_the_webview() {
        let pool = ConnectionPool::new();
        pool.frames().push("a", sample_frame(1));
        pool.frames().push("b", sample_frame(2));

        pool.remove_window("a").await;
        let delivered = tokio::time::timeout(HANG_GUARD, pool.frames().take())
            .await
            .expect("the remaining frame is delivered");

        assert_eq!(delivered, vec![("b".to_owned(), sample_frame(2))]);
    }

    #[tokio::test]
    async fn only_windows_the_daemon_still_reports_alive_keep_their_connection() {
        let pool = pool_with_windows(&["running", "exited", "gone"]).await;
        let reported = vec![
            window_info("running", WindowStatus::Running),
            window_info("exited", WindowStatus::Exited),
        ];

        let live = live_window_ids(&reported);
        pool.retire_windows_except(&live).await;

        assert_eq!(live, vec!["running"]);
        assert_eq!(pool.window_ids().await, vec!["running".to_owned()]);
    }

    /// Only keeps a broken mailbox from hanging the suite.
    const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(10);

    fn window_info(window_id: &str, status: WindowStatus) -> WindowInfo {
        WindowInfo {
            window_id: window_id.to_owned(),
            name: window_id.to_owned(),
            vendor: None,
            cwd: "/work".to_owned(),
            status,
            exit_code: None,
            layout_json: None,
            room: None,
            unknown_reason: None,
            detection_warning: None,
            status_rev: None,
            status_boot: None,
            mcp_connected: None,
            status_reports_missing: None,
            queued_count: None,
            task_report: None,
            mark: None,
            status_at_ms: None,
            status_detail: None,
            transcript_known: None,
            transcript_expected: None,
            continues: None,
        }
    }

    fn sample_frame(seq: u64) -> yagura_protocol::Frame {
        yagura_protocol::Frame {
            seq,
            cols: 2,
            rows: 1,
            reset: false,
            last: true,
            attrs: Vec::new(),
            lines: Vec::new(),
            cursor: yagura_protocol::CursorState {
                row: 0,
                col: 0,
                visible: true,
                shape: yagura_protocol::CursorShape::Block,
            },
            view: yagura_protocol::ViewState {
                display_offset: 0,
                history_rows: 0,
                mouse_reporting: false,
                alt_screen: false,
            },
            overrides: Vec::new(),
        }
    }
}
