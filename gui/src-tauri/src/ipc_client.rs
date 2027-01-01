//! IPC client: the GUI side of the length-prefixed JSON framing (LPJF)
//! protocol defined by `yagura-protocol`.
//!
//! One `IpcClient` holds one connection to the daemon at a time, and that
//! connection is attached to at most one window, so watching N windows takes
//! N clients plus one attach-less client for the window-scoped requests; the
//! [`crate::connection_pool`] module owns that fan-out. When the connection
//! opens, is lost and is replaced is decided by the client's owner task
//! ([`lifecycle`]) alone: callers ask it for a connection and use the
//! generation it opened.
//!
//! The GUI never owns a PTY or a child process: this module only connects to
//! the daemon's endpoint and forwards validated commands. Turning daemon
//! messages into the canonical Tauri events is [`crate::message_dispatch`]'s
//! job; starting the daemon when none is running is
//! [`crate::daemon_launch`]'s.
//!
//! Every operating-system operation goes through [`yagura_os`], so
//! this module names no platform type and is not conditionally compiled.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use yagura_os::{IpcTransport, OsError, PeerAuth, PlatformIpc, default_endpoint};
use yagura_protocol::{
    ApprovalRequest, ClientMessage, DefaultPalettes, LaunchOptionAlias, McpRegistrationAction,
    OnNameTaken, PlanInfo, PlanSummary, PromptCarry, RoleEntry, StatusBoot, TaskAssignment,
    TerminalSize, TranscriptPlace, WindowInfo,
};

use crate::commands::{
    ApprovalSettingsReply, AttachmentReadReply, ChatMessagesReply, ChatPostedReply,
    ChatRoomListReply, DaemonHealthReply, DetectionListReply, McpRegistrationRequestedReply,
    McpRegistrationsListedReply, ModelAliasesSavedReply, ModelChoicesRequestedReply,
    OpenWindowReply, ProfileCommandSetReply, ProfileDetailReply, ProfileEnabledSetReply,
    ProfileListReply, RestoreCandidateListReply, RoleDetailReply, RoleListReply,
    TaskWindowOpenedReply, TranscriptPlaceReply, UpdateWindowLayoutReply,
};
use crate::events::{
    ApprovalRegistrationRefusedPayload, ApprovalRequestedPayload, ApprovalResetPayload,
    AttachResponse, DaemonCompatibilityPayload, DaemonConnectedPayload,
    EVENT_APPROVAL_REGISTRATION_REFUSED, EVENT_APPROVAL_REQUESTED, EVENT_APPROVAL_RESET,
    EVENT_EXIT, ExitPayload, LinkLostReason,
};
use crate::host::GuiHost;
use crate::instance::InstanceResolution;
use crate::window_record::{LinkState, RecordState, SentSize};

mod lifecycle;

pub(crate) use lifecycle::{
    BoxedRead, EndKind, Generation, Interrupt, ReaderLink, Settled, StepReply,
};
use lifecycle::{ClientKind, Registration, Shared, Take, TakenAnswer, Until};

/// A client-side connection to the daemon's endpoint.
pub(crate) type Connection = <PlatformIpc as IpcTransport>::ClientConnection;

/// `error.code` telling this client that another GUI took the session over.
pub(crate) const ERROR_CODE_SUPERSEDED: &str =
    yagura_protocol::ConnectionErrorCode::Superseded.as_str();

/// `error.code` for internal daemon failures.
#[cfg(test)]
pub(crate) const ERROR_CODE_INTERNAL: &str = "internal";

/// `error.code` a daemon built before a message type existed answers it
/// with. Settles a generation's revision probe the same as a genuine answer
/// would: the refusal itself says the peer speaks another wire.
const ERROR_CODE_UNKNOWN_TYPE: &str = "unknown_type";

/// The revision a probe settles on for a daemon that does not know the probe
/// or answers it in a shape this build cannot read. No daemon names it, so it
/// is never this build's.
const UNNAMED_REVISION: u32 = 0;

/// Whether a connection that settled `revision` -- `None` before it did --
/// speaks this build's wire: the one judgement of which daemon this GUI talks
/// to. Any other is written nothing but the revision probe.
pub(crate) fn speaks_this_wire(revision: Option<u32>) -> bool {
    revision == Some(yagura_protocol::PROTOCOL_REVISION)
}

/// The rendered tail of a rejection: the daemon's reason behind a separator,
/// or nothing at all when the error frame carried no reason.
fn reason_suffix(message: &str) -> String {
    if message.is_empty() {
        String::new()
    } else {
        format!(": {message}")
    }
}

/// Failures surfaced to the WebView through a command result.
#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    /// The current user's identifier (and therefore the endpoint name) is
    /// unavailable.
    #[error("failed to resolve the daemon endpoint name: {0}")]
    EndpointName(#[from] OsError),
    /// No connection to the daemon is currently established.
    #[error("not connected to the yagura daemon")]
    NotConnected,
    /// The request was written, and the connection ended before the daemon
    /// answered it: the daemon may have carried it out.
    #[error("the connection to the yagura daemon ended before it answered")]
    ConnectionLost,
    /// The daemon did not accept a connection within the retry budget.
    #[error("timed out waiting for the yagura daemon to accept a connection")]
    ConnectTimeout,
    /// The daemon answered the outstanding request with an error frame.
    ///
    /// The rendered form carries the daemon's reason as well as the code:
    /// this text reaches the WebView through every command that reports an
    /// [`IpcError`] as a string, and the code alone tells the user nothing
    /// they can act on.
    #[error("the daemon rejected the request: {code}{}", reason_suffix(.message))]
    Rejected {
        /// The `error.code` reported by the daemon.
        code: String,
        /// The daemon's human-readable English reason, empty when the frame
        /// carried none.
        message: String,
        /// The name of the request argument the rejection points at, when it
        /// points at one the caller itself sent. A name, never a value.
        rejected_argument: Option<String>,
    },
    /// The daemon answered with a message that does not belong to the
    /// outstanding request.
    #[error("the daemon sent an unexpected reply")]
    UnexpectedReply,
    /// Writing to the daemon connection failed.
    #[error("failed to write to the daemon connection")]
    Write,
    /// The daemon executable was not found next to the GUI executable.
    #[error("could not locate the daemon executable next to the GUI executable")]
    DaemonNotFound,
    /// The daemon process could not be started.
    #[error("failed to start the yagura daemon")]
    DaemonSpawn,
    /// A command argument failed Rust-side validation.
    #[error("invalid argument: {0}")]
    InvalidArgument(&'static str),
    /// No connection of the pool is attached to the requested window, so
    /// there is nothing to route input or a resize to.
    #[error("no connection is attached to window {window_id}")]
    WindowNotAttached {
        /// The window that was addressed.
        window_id: String,
    },
    /// This connection has not registered as an approver yet, so a
    /// GUI-originated destructive operation (which bypasses the daemon's
    /// human approval gate once registered) is refused
    /// here rather than sent unchecked.
    #[error("not yet registered as an approver with the daemon")]
    ApproverNotRegistered,
    /// The connected daemon speaks another wire revision than this build, or
    /// has not told which yet, so the request was not sent: no byte of it was
    /// written.
    #[error("not sent, as the connected daemon speaks another wire revision: {request_type}")]
    Unsupported {
        /// The wire tag of the request that was refused, one of
        /// [`yagura_protocol::client_message_wire_tags`].
        request_type: String,
    },
}

impl IpcError {
    /// The same failure again, for when one failed connect attempt answers
    /// several callers. An endpoint name failure keeps its text.
    fn duplicate(&self) -> Self {
        match self {
            Self::EndpointName(error) => Self::EndpointName(duplicate_os_error(error)),
            Self::NotConnected => Self::NotConnected,
            Self::ConnectionLost => Self::ConnectionLost,
            Self::ConnectTimeout => Self::ConnectTimeout,
            Self::Rejected {
                code,
                message,
                rejected_argument,
            } => Self::Rejected {
                code: code.clone(),
                message: message.clone(),
                rejected_argument: rejected_argument.clone(),
            },
            Self::UnexpectedReply => Self::UnexpectedReply,
            Self::Write => Self::Write,
            Self::DaemonNotFound => Self::DaemonNotFound,
            Self::DaemonSpawn => Self::DaemonSpawn,
            Self::InvalidArgument(argument) => Self::InvalidArgument(argument),
            Self::WindowNotAttached { window_id } => Self::WindowNotAttached {
                window_id: window_id.clone(),
            },
            Self::ApproverNotRegistered => Self::ApproverNotRegistered,
            Self::Unsupported { request_type } => Self::Unsupported {
                request_type: request_type.clone(),
            },
        }
    }
}

/// An [`OsError`] with the same text, which an [`std::io::Error`] does not
/// let be cloned.
fn duplicate_os_error(error: &OsError) -> OsError {
    match error {
        OsError::Unsupported { feature } => OsError::Unsupported { feature },
        OsError::Io(error) => OsError::Io(std::io::Error::new(error.kind(), error.to_string())),
        OsError::Security(message) => OsError::Security(message.clone()),
        OsError::EndpointHeld(message) => OsError::EndpointHeld(message.clone()),
    }
}

/// Which request a generation's waiting slot holds. An answer is matched by
/// its key and checked against this; one under no key is matched by this
/// only to the revision probe, while the revision is probed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingKind {
    Attach,
    ListWindows,
    ListDetections,
    ListProfiles,
    OpenWindow,
    GetTranscriptPlace,
    RenameWindow,
    CloseWindow,
    InterruptWindow,
    ListRestoreCandidates,
    UpdateWindowLayout,
    RegisterApprover,
    DecideApproval,
    /// Both chat posts wait under one tag: the daemon answers `send_chat` and
    /// `broadcast_chat` with the same `chat_posted` frame.
    SendChat,
    ReadChat,
    ListChatRooms,
    ClearChatRoom,
    DeleteChatRoom,
    GetProtocolRevision,
    GetDaemonHealth,
    /// Every request answered with a whole plan waits under one tag: the
    /// daemon answers reads, overrides and owner changes with the same
    /// `plan_detail` frame.
    PlanDetail,
    PlanList,
    PlanDeleted,
    AttachmentRead,
    /// Both role requests wait under one tag: the daemon answers reading and
    /// saving the table with the same `role_list` frame.
    RoleList,
    /// Reading a role and writing its prompt wait under one tag: the daemon
    /// answers both with the same `role_detail` frame.
    RoleDetail,
    TaskWindowOpened,
    ListModelChoices,
    SaveModelAliases,
    SetProfileEnabled,
    GetProfileDetail,
    SetProfileCommand,
    GetApprovalSettings,
    SetAutoApprove,
    SetPlanApprovalRequired,
    ListMcpRegistrations,
    RunMcpRegistration,
    CopySelection,
}

/// How hard a connect attempt tries to reach the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectMode {
    /// A single attempt. The caller retries on its own schedule.
    Once,
    /// Retry a refused endpoint, first attempt before any wait:
    /// the daemon offers one pending endpoint instance at a time, so a connect can be refused simply because another client took
    /// it. Never starts a daemon: a window connection presupposes one.
    Retry,
    /// Retry, and start the daemon when none answers at all.
    Spawn,
}

/// The value a daemon reply carries back to the caller that is waiting for it.
#[derive(Debug)]
pub(crate) enum Reply {
    Attached(AttachResponse),
    WindowList(Vec<WindowInfo>),
    DetectionList(DetectionListReply),
    ProfileList(ProfileListReply),
    WindowOpened(OpenWindowReply),
    TranscriptPlace(TranscriptPlaceReply),
    WindowRenamed(String),
    RestoreCandidateList(RestoreCandidateListReply),
    WindowLayoutUpdated(UpdateWindowLayoutReply),
    /// Every request pending at the moment this connection's approver
    /// registration completed.
    ApproverRegistered(Vec<ApprovalRequest>),
    ChatPosted(ChatPostedReply),
    ChatMessages(ChatMessagesReply),
    ChatRoomList(ChatRoomListReply),
    /// The id of the room whose history the daemon cleared.
    ChatRoomCleared(String),
    /// The id of the room the daemon deleted.
    ChatRoomDeleted(String),
    /// The wire revision the answering daemon implements and the boot it runs
    /// in, from [`ClientMessage::GetProtocolRevision`]'s reply.
    ProtocolRevision {
        revision: u32,
        boot: Option<StatusBoot>,
    },
    /// The problems the daemon lists, from [`ClientMessage::GetDaemonHealth`]'s
    /// reply.
    DaemonHealth(DaemonHealthReply),
    PlanDetail(PlanInfo),
    PlanList(Vec<PlanSummary>),
    /// The id of the plan the daemon deleted.
    PlanDeleted(String),
    AttachmentRead(AttachmentReadReply),
    RoleList(RoleListReply),
    RoleDetail(RoleDetailReply),
    // This client never sends `open_task_window`, so no request method reads
    // the value; the variant keeps the frame classified like every other reply.
    #[allow(dead_code)]
    TaskWindowOpened(TaskWindowOpenedReply),
    ModelChoicesRequested(ModelChoicesRequestedReply),
    ModelAliasesSaved(ModelAliasesSavedReply),
    ProfileEnabledSet(ProfileEnabledSetReply),
    ProfileDetail(ProfileDetailReply),
    ProfileCommandSet(ProfileCommandSetReply),
    /// The daemon's approval settings, from
    /// [`ClientMessage::GetApprovalSettings`]'s reply.
    ApprovalSettings(ApprovalSettingsReply),
    /// The approval settings after [`ClientMessage::SetAutoApprove`]'s
    /// change.
    AutoApproveSet(ApprovalSettingsReply),
    /// The approval settings after
    /// [`ClientMessage::SetPlanApprovalRequired`]'s change.
    PlanApprovalRequiredSet(ApprovalSettingsReply),
    McpRegistrationsListed(McpRegistrationsListedReply),
    McpRegistrationRequested(McpRegistrationRequestedReply),
    /// The selected text of the attached window; `None` when nothing is
    /// selected.
    SelectionText(Option<String>),
    /// The request succeeded and carries no value beyond that.
    Done,
}

/// One client of the daemon, attached to at most one window.
///
/// `IpcClient::default()` -- and so `IpcClient::new()` -- is the control
/// client, which registers as the approver of destructive operations;
/// `IpcClient::new_window(record)` is the one way to get a window client, so
/// a per-window connection always states its role rather than inheriting one.
#[derive(Debug)]
pub struct IpcClient {
    shared: Arc<Shared>,
}

/// The serial of the next client built. Starts above `0`, which no record
/// names as its owner.
static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

/// What this client knows of the daemon start it reached: the start it made
/// and what it last announced.
#[derive(Debug, Clone, Default)]
struct DaemonStart {
    /// The start this client made last, until a settle shows it reached
    /// another one; the next start it makes replaces it.
    made: Option<MadeStart>,
    /// Kept after it is sent: a WebView that starts listening later reads it.
    last: Option<DaemonConnectedPayload>,
}

/// A daemon start this client made, and the warning it was made with.
#[derive(Debug, Clone)]
struct MadeStart {
    warning: Option<String>,
    reached: MadeStartReached,
}

/// Which settled start a made start is taken to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MadeStartReached {
    /// No generation has settled since it was made, whichever connection
    /// that settle comes on.
    NotYet,
    /// The start a settle answered with this boot.
    Boot(Option<StatusBoot>),
}

impl DaemonStart {
    /// The value after a generation settles on `boot`, with the control
    /// connection's announcement unless that boot was already announced.
    fn first_settled(
        &self,
        boot: Option<StatusBoot>,
        kind: ClientKind,
        compatible: bool,
    ) -> (Self, Option<DaemonConnectedPayload>) {
        let mut next = self.clone();
        if kind != ClientKind::Control {
            return (next, None);
        }
        let told = boot.is_some()
            && self
                .last
                .as_ref()
                .is_some_and(|last| last.status_boot == boot);
        let (spawn_warning, made) = match &self.made {
            None => (None, None),
            // A boot told before this start was made: the start reached is
            // not the one made.
            Some(made) if made.reached == MadeStartReached::NotYet && told => (None, None),
            Some(made) if made.reached == MadeStartReached::NotYet => (
                made.warning.clone(),
                Some(MadeStart {
                    warning: made.warning.clone(),
                    reached: MadeStartReached::Boot(boot),
                }),
            ),
            // Two starts that name no boot cannot be told apart, so the
            // warning stays, the safe side for a warning.
            Some(made) if made.reached == MadeStartReached::Boot(boot) => {
                (made.warning.clone(), Some(made.clone()))
            }
            Some(_) => (None, None),
        };
        next.made = made;
        if told {
            return (next, None);
        }
        let payload = DaemonConnectedPayload {
            status_boot: boot,
            spawn_warning,
            compatible,
        };
        next.last = Some(payload.clone());
        (next, Some(payload))
    }
}

/// [`IpcClient::set_default_palettes`]'s memory: the palettes, and the
/// generation they were last sent on.
#[derive(Debug, Default)]
struct SentDefaultPalettes {
    latest: Option<DefaultPalettes>,
    sent_on: Option<u64>,
}

impl Default for IpcClient {
    fn default() -> Self {
        Self::with(ClientKind::Control, None)
    }
}

impl Drop for IpcClient {
    // The owner task holds what it shares with the client, not the client:
    // letting the client go is what closes the owner's inbox.
    fn drop(&mut self) {
        self.shared.release();
    }
}

impl IpcClient {
    fn with(kind: ClientKind, record: Option<Arc<crate::window_record::WindowRecord>>) -> Self {
        let serial = NEXT_SERIAL.fetch_add(1, Ordering::SeqCst);
        if let Some(record) = &record {
            record.set_owner(serial);
        }
        Self {
            shared: Arc::new(Shared::new(kind, record, serial)),
        }
    }

    /// Creates a client with no connection established yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a per-window client with no connection established yet, which
    /// becomes the owner of `record`. Never the control client: only the
    /// connection pool's single control connection may register as an approver.
    pub(crate) fn new_window(record: Arc<crate::window_record::WindowRecord>) -> Self {
        Self::with(ClientKind::Window, Some(record))
    }

    /// A control client open on `generation`, which nothing owns.
    #[cfg(test)]
    pub(crate) fn wired(generation: Arc<Generation>) -> Self {
        Self {
            shared: Arc::new(Shared::wired(
                generation,
                NEXT_SERIAL.fetch_add(1, Ordering::SeqCst),
            )),
        }
    }

    /// Waits until a connection to the daemon is open, starting a daemon
    /// when none answers. Returns at once when one is open.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon can neither be reached nor
    /// started, or reached and not opened.
    pub async fn connect(&self, app: &impl GuiHost) -> Result<(), IpcError> {
        self.shared.want(app, ConnectMode::Spawn, Until::Open).await
    }

    /// Makes a single attempt to reach a daemon that is already running. The
    /// window-list poll uses this: it has its own interval to retry on, and a
    /// daemon that fails to start must not be spawned again on every tick.
    ///
    /// # Errors
    /// Returns [`IpcError::NotConnected`] when no daemon answers.
    pub async fn connect_existing(&self, app: &impl GuiHost) -> Result<(), IpcError> {
        self.shared.want(app, ConnectMode::Once, Until::Open).await
    }

    /// Waits until the daemon accepts a connection, starting one when none
    /// answers; it does not wait for the connection to open. What the
    /// recovery supervisor needs to know is only whether a daemon answers.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon can neither be reached nor started.
    pub(crate) async fn reach_daemon(&self, app: &impl GuiHost) -> Result<(), IpcError> {
        self.shared
            .want(app, ConnectMode::Spawn, Until::Reached)
            .await
    }

    /// Attaches this connection to `window_id`, connecting first if needed,
    /// and restores what the window's record asks for. A failure leaves the
    /// window's link lost.
    ///
    /// The connect retries a refused endpoint but never starts a
    /// daemon: a window can only exist if one is already running.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or the window
    /// does not exist, and [`IpcError::WindowNotAttached`] on a control
    /// connection.
    pub async fn attach_window(
        &self,
        app: &impl GuiHost,
        window_id: &str,
        size: Option<TerminalSize>,
    ) -> Result<AttachResponse, IpcError> {
        let attached = match self
            .shared
            .want(app, ConnectMode::Retry, Until::Open)
            .await
            .and_then(|()| self.shared.open())
        {
            Ok(generation) => {
                attach_restoring(app, &self.shared, &generation, window_id, size, None)
                    .await
                    .into_result()
            }
            Err(error) => Err(error),
        };
        if attached.is_err() {
            self.lose_link(app, window_id, LinkLostReason::AttachFailed)
                .await;
        }
        attached
    }

    /// Lists all windows the daemon currently manages.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn list_windows(&self) -> Result<Vec<WindowInfo>, IpcError> {
        match self
            .request(&ClientMessage::ListWindows, PendingKind::ListWindows)
            .await?
        {
            Reply::WindowList(windows) => Ok(windows),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Lists the detection definition names the daemon can resolve, together
    /// with the reason it could not enumerate them, if any.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request. A directory it could not read is not an error here: it comes
    /// back as the reply's `warning`.
    pub async fn list_detections(&self) -> Result<DetectionListReply, IpcError> {
        match self
            .request(&ClientMessage::ListDetections, PendingKind::ListDetections)
            .await?
        {
            Reply::DetectionList(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Opens a new window with the given command and returns the window id
    /// the daemon assigned to it, plus the detection definition's load
    /// warning when there is one (the window is open either way).
    ///
    /// `vendor` is the badge to record for the window; it is what a restored
    /// window carries over from the configuration it was saved in.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or refuses to
    /// open the window.
    pub async fn open_window(
        &self,
        command: Vec<String>,
        cwd: Option<String>,
        name: Option<String>,
        on_name_taken: OnNameTaken,
        detection: Option<String>,
        vendor: Option<String>,
    ) -> Result<OpenWindowReply, IpcError> {
        let message = ClientMessage::OpenWindow {
            command,
            cwd,
            name,
            vendor,
            detection,
            on_name_taken,
        };
        match self.request(&message, PendingKind::OpenWindow).await? {
            Reply::WindowOpened(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Lists the launch profiles the daemon's resolved profiles directory
    /// currently holds, together with one warning line per file it had to
    /// exclude.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request. A directory it could not enumerate is not an error here: it
    /// comes back as a `warnings` entry with an empty list.
    pub async fn list_profiles(&self) -> Result<ProfileListReply, IpcError> {
        match self
            .request(&ClientMessage::ListProfiles, PendingKind::ListProfiles)
            .await?
        {
            Reply::ProfileList(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Opens a new window from a launch profile, which supplies the command,
    /// the detection definition and the vendor badge. `cwd` and `name`
    /// override the profile's own defaults when present. A `role` without a
    /// `profile` takes the profile from the role's row.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, does not know
    /// the profile or role, or refuses to open the window.
    // One parameter per `open_window_from_profile` wire argument.
    #[allow(clippy::too_many_arguments)]
    pub async fn open_window_from_profile(
        &self,
        profile: Option<String>,
        role: Option<String>,
        cwd: Option<String>,
        name: Option<String>,
        on_name_taken: OnNameTaken,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<OpenWindowReply, IpcError> {
        let message = ClientMessage::OpenWindowFromProfile {
            profile,
            role,
            cwd,
            name,
            model,
            effort,
            on_name_taken,
        };
        // The daemon answers both open paths with `window_opened`, so this
        // waits on the same pending kind as `open_window`.
        match self.request(&message, PendingKind::OpenWindow).await? {
            Reply::WindowOpened(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Asks where a window's transcript is, and whether it can be handed to
    /// the CLI of `profile`.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, knows no place,
    /// or rejects the request.
    pub async fn get_transcript_place(
        &self,
        window_id: String,
        profile: Option<String>,
    ) -> Result<TranscriptPlaceReply, IpcError> {
        let message = ClientMessage::GetTranscriptPlace { window_id, profile };
        match self
            .request(&message, PendingKind::GetTranscriptPlace)
            .await?
        {
            Reply::TranscriptPlace(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Opens a window of `profile` that is handed the place of `window_id`'s
    /// transcript, when that still is `seen`, and the user's `request`.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, the place is no
    /// longer the one seen, or the daemon refuses to open the window.
    pub async fn continue_window(
        &self,
        window_id: String,
        profile: String,
        cwd: Option<String>,
        request: String,
        seen: TranscriptPlace,
    ) -> Result<OpenWindowReply, IpcError> {
        let message = ClientMessage::ContinueWindow {
            window_id,
            profile,
            cwd,
            request,
            seen,
        };
        match self.request(&message, PendingKind::OpenWindow).await? {
            Reply::WindowOpened(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Writes a destructive request and waits for the daemon to be done.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, the window
    /// does not exist, or the daemon otherwise rejects the request. This
    /// method always sends: it is the caller's job to gate the send on
    /// approver registration ([`crate::connection_pool::ConnectionPool`]'s
    /// `close_window` and `interrupt_window` do that, weighing this very request).
    pub(crate) async fn send_destructive(
        &self,
        request: &DestructiveRequest,
    ) -> Result<(), IpcError> {
        match self.request(&request.message, request.kind).await? {
            Reply::Done => Ok(()),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Settles one pending approval request. Only a connection registered as
    /// an approver may call this meaningfully; an unregistered connection
    /// gets `invalid_state` back from the daemon.
    ///
    /// Returns what the daemon answered, or why it gave no answer. With no
    /// answer the daemon may or may not have applied the decision, so the
    /// caller must not treat it as a failure.
    pub(crate) async fn decide_approval(
        &self,
        request_id: &str,
        approved: bool,
    ) -> StepReply<Result<(), IpcError>> {
        let generation = self.shared.open().ok();
        request_decide_approval(generation.as_deref(), request_id, approved).await
    }

    /// Renames a window and returns the name as the daemon stored it, which
    /// is what concurrent renames converge on.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, the window
    /// does not exist, or the name is invalid.
    pub async fn rename_window(&self, window_id: &str, name: &str) -> Result<String, IpcError> {
        let message = ClientMessage::RenameWindow {
            window_id: window_id.to_owned(),
            name: name.to_owned(),
        };
        match self.request(&message, PendingKind::RenameWindow).await? {
            Reply::WindowRenamed(stored) => Ok(stored),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Lists the windows whose holder ended without the window being closed,
    /// for the restore UI. The daemon marks what it returns and removes it at
    /// its next start.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn list_restore_candidates(&self) -> Result<RestoreCandidateListReply, IpcError> {
        match self
            .request(
                &ClientMessage::ListRestoreCandidates,
                PendingKind::ListRestoreCandidates,
            )
            .await?
        {
            Reply::RestoreCandidateList(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Asks the daemon what keeps it from opening windows.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision ([`IpcError::Unsupported`]) or rejects the request.
    pub async fn get_daemon_health(
        &self,
        _app: &impl GuiHost,
    ) -> Result<DaemonHealthReply, IpcError> {
        match self
            .request(
                &ClientMessage::GetDaemonHealth,
                PendingKind::GetDaemonHealth,
            )
            .await?
        {
            Reply::DaemonHealth(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Reports a window's presentation layout to the daemon, verbatim: the
    /// daemon stores it unparsed and never interprets it.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, the window
    /// does not exist, or the layout exceeds the size the daemon accepts.
    pub async fn update_window_layout(
        &self,
        window_id: &str,
        layout_json: String,
    ) -> Result<UpdateWindowLayoutReply, IpcError> {
        let message = ClientMessage::UpdateWindowLayout {
            window_id: window_id.to_owned(),
            layout_json,
        };
        match self
            .request(&message, PendingKind::UpdateWindowLayout)
            .await?
        {
            Reply::WindowLayoutUpdated(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Posts an already validated body to the chat room, addressed to the
    /// windows its `@` mentions resolve to.
    ///
    /// The daemon may hold the post behind a human approval; the reply then
    /// arrives once that decision is made.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, chat is not
    /// available, or the post is rejected.
    pub async fn send_chat(
        &self,
        room_id: Option<String>,
        body: String,
    ) -> Result<ChatPostedReply, IpcError> {
        let message = ClientMessage::SendChat { room_id, body };
        match self.request(&message, PendingKind::SendChat).await? {
            Reply::ChatPosted(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Posts an already validated body to every participant in the chat room
    /// but the poster.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, chat is not
    /// available, or the post is rejected.
    pub async fn broadcast_chat(
        &self,
        room_id: Option<String>,
        body: String,
    ) -> Result<ChatPostedReply, IpcError> {
        let message = ClientMessage::BroadcastChat { room_id, body };
        match self.request(&message, PendingKind::SendChat).await? {
            Reply::ChatPosted(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Reads a page of the chat room's history, plus the room state that goes
    /// with it.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, chat is not
    /// available, or the arguments are rejected.
    pub async fn read_chat(
        &self,
        room_id: Option<String>,
        after_seq: Option<u64>,
        limit: Option<u32>,
    ) -> Result<ChatMessagesReply, IpcError> {
        let message = ClientMessage::ReadChat {
            room_id,
            after_seq,
            limit,
        };
        match self.request(&message, PendingKind::ReadChat).await? {
            Reply::ChatMessages(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Lists every chat room the daemon knows of. Approver-only on the
    /// daemon side.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn list_chat_rooms(&self) -> Result<ChatRoomListReply, IpcError> {
        match self
            .request(&ClientMessage::ListChatRooms, PendingKind::ListChatRooms)
            .await?
        {
            Reply::ChatRoomList(reply) => Ok(reply),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Clears one chat room's history and returns the room the daemon
    /// cleared. Approver-only on the daemon side.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects it (an unknown room included).
    pub async fn clear_chat_room(&self, room_id: String) -> Result<String, IpcError> {
        match self
            .request(
                &ClientMessage::ClearChatRoom { room_id },
                PendingKind::ClearChatRoom,
            )
            .await?
        {
            Reply::ChatRoomCleared(cleared) => Ok(cleared),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Deletes one chat room and returns the room the daemon deleted.
    /// Approver-only on the daemon side.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects it (`room_in_use` when a window is open in the
    /// room).
    pub async fn delete_chat_room(&self, room_id: String) -> Result<String, IpcError> {
        match self
            .request(
                &ClientMessage::DeleteChatRoom { room_id },
                PendingKind::DeleteChatRoom,
            )
            .await?
        {
            Reply::ChatRoomDeleted(deleted) => Ok(deleted),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Lists the plans the daemon lets this connection see.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn list_plans(&self) -> Result<Vec<PlanSummary>, IpcError> {
        match self
            .request(&ClientMessage::ListPlans, PendingKind::PlanList)
            .await?
        {
            Reply::PlanList(plans) => Ok(plans),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Reads one plan in full.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn get_plan(&self, plan_id: String) -> Result<PlanInfo, IpcError> {
        self.request_plan_detail(&ClientMessage::GetPlan { plan_id })
            .await
    }

    /// Reads part of an attachment. The daemon answers an unknown or removed
    /// one with `attachment_not_found`.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn read_attachment(
        &self,
        attachment_id: String,
        offset: Option<u64>,
        length: Option<u64>,
    ) -> Result<AttachmentReadReply, IpcError> {
        match self
            .request(
                &ClientMessage::ReadAttachment {
                    attachment_id,
                    offset,
                    length,
                },
                PendingKind::AttachmentRead,
            )
            .await?
        {
            Reply::AttachmentRead(part) => Ok(part),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Deletes one plan and returns the id the daemon deleted.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn delete_plan(&self, plan_id: String) -> Result<String, IpcError> {
        match self
            .request(
                &ClientMessage::DeletePlan { plan_id },
                PendingKind::PlanDeleted,
            )
            .await?
        {
            Reply::PlanDeleted(deleted) => Ok(deleted),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Sets the user's assignment override for one task.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn set_task_assignment(
        &self,
        plan_id: String,
        task_id: String,
        assignment: TaskAssignment,
    ) -> Result<PlanInfo, IpcError> {
        self.request_plan_detail(&ClientMessage::SetTaskAssignment {
            plan_id,
            task_id,
            assignment,
        })
        .await
    }

    /// Removes the user's assignment override from one task.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn clear_task_assignment(
        &self,
        plan_id: String,
        task_id: String,
    ) -> Result<PlanInfo, IpcError> {
        self.request_plan_detail(&ClientMessage::ClearTaskAssignment { plan_id, task_id })
            .await
    }

    /// Names a window as a plan's owner.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached or rejects the
    /// request.
    pub async fn set_plan_owner(
        &self,
        plan_id: String,
        window_id: String,
    ) -> Result<PlanInfo, IpcError> {
        self.request_plan_detail(&ClientMessage::SetPlanOwner { plan_id, window_id })
            .await
    }

    /// Approves a plan awaiting review, provided `version` is still the
    /// plan's current version.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request (a stale `version` included).
    pub async fn approve_plan(&self, plan_id: String, version: u64) -> Result<PlanInfo, IpcError> {
        self.request_plan_detail(&ClientMessage::ApprovePlan { plan_id, version })
            .await
    }

    /// Clears the review marks of a plan, provided `version` is still the
    /// plan's current version.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request (a stale `version` included).
    pub async fn mark_plan_seen(
        &self,
        plan_id: String,
        version: u64,
    ) -> Result<PlanInfo, IpcError> {
        self.request_plan_detail(&ClientMessage::MarkPlanSeen { plan_id, version })
            .await
    }

    /// Reads the role-to-assignment table.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn list_roles(&self) -> Result<RoleListReply, IpcError> {
        self.request_role_list(&ClientMessage::ListRoles).await
    }

    /// Replaces the whole role-to-assignment table, default role included,
    /// and returns it as stored. `carry_prompts` names the prompt files that
    /// follow a renamed row.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the table.
    pub async fn save_roles(
        &self,
        roles: Vec<RoleEntry>,
        default_role: Option<String>,
        carry_prompts: Vec<PromptCarry>,
    ) -> Result<RoleListReply, IpcError> {
        self.request_role_list(&ClientMessage::SaveRoles {
            roles,
            default_role,
            carry_prompts,
        })
        .await
    }

    /// Reads one role's row and prompt; `None` names the calling window's own
    /// role.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn get_role(&self, name: Option<String>) -> Result<RoleDetailReply, IpcError> {
        self.request_role_detail(&ClientMessage::GetRole { name })
            .await
    }

    /// Writes (`text` present) or deletes (`text` absent) one role's prompt
    /// file and returns the role as it stands afterwards.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the write.
    pub async fn save_role_prompt(
        &self,
        name: String,
        text: Option<String>,
        seen_text: Option<String>,
    ) -> Result<RoleDetailReply, IpcError> {
        self.request_role_detail(&ClientMessage::SaveRolePrompt {
            name,
            text,
            seen_text,
        })
        .await
    }

    /// Asks for the models `profile`'s `model` launch option can take. The
    /// reply only acknowledges the request; the list arrives later as a push
    /// carrying the same `request_id`.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn list_model_choices(
        &self,
        profile: String,
        request_id: u64,
    ) -> Result<ModelChoicesRequestedReply, IpcError> {
        match self
            .request(
                &ClientMessage::ListModelChoices {
                    profile,
                    request_id,
                },
                PendingKind::ListModelChoices,
            )
            .await?
        {
            Reply::ModelChoicesRequested(accepted) => Ok(accepted),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Replaces the values of `profile`'s model aliases and returns them as
    /// stored.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the aliases.
    pub async fn save_model_aliases(
        &self,
        profile: String,
        aliases: Vec<LaunchOptionAlias>,
    ) -> Result<ModelAliasesSavedReply, IpcError> {
        match self
            .request(
                &ClientMessage::SaveModelAliases { profile, aliases },
                PendingKind::SaveModelAliases,
            )
            .await?
        {
            Reply::ModelAliasesSaved(saved) => Ok(saved),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Asks which profiles describe how to register the MCP bridge with their
    /// CLI. Each row's state arrives later as a push carrying the same
    /// `request_id`.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn list_mcp_registrations(
        &self,
        request_id: u64,
    ) -> Result<McpRegistrationsListedReply, IpcError> {
        match self
            .request(
                &ClientMessage::ListMcpRegistrations { request_id },
                PendingKind::ListMcpRegistrations,
            )
            .await?
        {
            Reply::McpRegistrationsListed(listed) => Ok(listed),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Asks the daemon to run `action` on `profile`'s MCP registration. The
    /// reply only acknowledges the request; the outcome arrives later as a
    /// push carrying the same `request_id`.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn run_mcp_registration(
        &self,
        profile: String,
        action: McpRegistrationAction,
        request_id: u64,
    ) -> Result<McpRegistrationRequestedReply, IpcError> {
        match self
            .request(
                &ClientMessage::RunMcpRegistration {
                    profile,
                    action,
                    request_id,
                },
                PendingKind::RunMcpRegistration,
            )
            .await?
        {
            Reply::McpRegistrationRequested(accepted) => Ok(accepted),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Turns `profile`'s launching on or off and returns the setting as the
    /// daemon stored it.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn set_profile_enabled(
        &self,
        profile: String,
        enabled: bool,
    ) -> Result<ProfileEnabledSetReply, IpcError> {
        match self
            .request(
                &ClientMessage::SetProfileEnabled { profile, enabled },
                PendingKind::SetProfileEnabled,
            )
            .await?
        {
            Reply::ProfileEnabledSet(stored) => Ok(stored),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Reads every value a profile uses, with the layer each comes from.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn get_profile_detail(
        &self,
        profile: String,
    ) -> Result<ProfileDetailReply, IpcError> {
        match self
            .request(
                &ClientMessage::GetProfileDetail { profile },
                PendingKind::GetProfileDetail,
            )
            .await?
        {
            Reply::ProfileDetail(detail) => Ok(detail),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Sets or puts back a profile's argv on the daemon's host.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn set_profile_command(
        &self,
        profile: String,
        argv: Option<Vec<String>>,
    ) -> Result<ProfileCommandSetReply, IpcError> {
        match self
            .request(
                &ClientMessage::SetProfileCommand { profile, argv },
                PendingKind::SetProfileCommand,
            )
            .await?
        {
            Reply::ProfileCommandSet(set) => Ok(set),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Reads the daemon's current approval settings.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or this connection is not a registered approver.
    pub async fn get_approval_settings(&self) -> Result<ApprovalSettingsReply, IpcError> {
        match self
            .request(
                &ClientMessage::GetApprovalSettings {},
                PendingKind::GetApprovalSettings,
            )
            .await?
        {
            Reply::ApprovalSettings(settings) => Ok(settings),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Turns automatic approval of one destructive tool on or off and returns
    /// the settings after the change.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request (an unrecognized tool name
    /// included).
    pub async fn set_auto_approve(
        &self,
        tool: String,
        auto_approve: bool,
    ) -> Result<ApprovalSettingsReply, IpcError> {
        match self
            .request(
                &ClientMessage::SetAutoApprove { tool, auto_approve },
                PendingKind::SetAutoApprove,
            )
            .await?
        {
            Reply::AutoApproveSet(settings) => Ok(settings),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Turns the plan review gate on or off and returns the settings after
    /// the change.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the daemon cannot be reached, speaks another
    /// wire revision, or rejects the request.
    pub async fn set_plan_approval_required(
        &self,
        required: bool,
    ) -> Result<ApprovalSettingsReply, IpcError> {
        match self
            .request(
                &ClientMessage::SetPlanApprovalRequired { required },
                PendingKind::SetPlanApprovalRequired,
            )
            .await?
        {
            Reply::PlanApprovalRequiredSet(settings) => Ok(settings),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// One round trip for a request the daemon answers with `plan_detail`.
    async fn request_plan_detail(&self, message: &ClientMessage) -> Result<PlanInfo, IpcError> {
        match self.request(message, PendingKind::PlanDetail).await? {
            Reply::PlanDetail(plan) => Ok(plan),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// One round trip for a request the daemon answers with `role_list`.
    async fn request_role_list(&self, message: &ClientMessage) -> Result<RoleListReply, IpcError> {
        match self.request(message, PendingKind::RoleList).await? {
            Reply::RoleList(table) => Ok(table),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// One round trip for a request the daemon answers with `role_detail`.
    async fn request_role_detail(
        &self,
        message: &ClientMessage,
    ) -> Result<RoleDetailReply, IpcError> {
        match self.request(message, PendingKind::RoleDetail).await? {
            Reply::RoleDetail(detail) => Ok(detail),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Gives the daemon the palettes a window it opens from now on answers
    /// color queries with, unless the open connection already has the same
    /// ones. They are remembered and sent again whenever a connection opens,
    /// so a daemon that is not reachable now, or not yet, still gets them.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the open connection could not be written to.
    /// A daemon of another wire revision is not sent them, which is not an
    /// error: the next connection that opens to one of this build's is.
    pub async fn set_default_palettes(
        &self,
        _app: &impl GuiHost,
        palettes: DefaultPalettes,
    ) -> Result<(), IpcError> {
        // The owner publishes a generation open under this lock, so the
        // value is sent by the opening or here, never by neither.
        let mut sent = self.shared.palettes().lock().await;
        let open = self.shared.open().ok();
        let open_number = open.as_ref().map(|generation| generation.number());
        if sent.latest.as_ref() == Some(&palettes)
            && open_number.is_some()
            && sent.sent_on == open_number
        {
            return Ok(());
        }
        sent.latest = Some(palettes.clone());
        let Some(generation) = open else {
            return Ok(());
        };
        match generation
            .write(&ClientMessage::SetDefaultPalettes(palettes))
            .await
        {
            Ok(()) => {
                sent.sent_on = Some(generation.number());
                Ok(())
            }
            Err(IpcError::NotConnected | IpcError::Unsupported { .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Reads the text selected in the window this connection is attached to.
    ///
    /// # Errors
    /// Returns [`IpcError`] when the round trip fails.
    pub async fn copy_selection(&self) -> Result<Option<String>, IpcError> {
        match self
            .request(&ClientMessage::CopySelection, PendingKind::CopySelection)
            .await?
        {
            Reply::SelectionText(text) => Ok(text),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// Sends an already validated resize request for the window this
    /// connection is attached to. Remembers nothing: the size a window asked
    /// for is its record's.
    ///
    /// # Errors
    /// Returns [`IpcError`] when no connection is open or the write fails.
    pub async fn resize(&self, cols: u16, rows: u16) -> Result<(), IpcError> {
        self.send(&ClientMessage::Resize { cols, rows }).await
    }

    /// Lets the client go for good: once this returns, nothing of it is
    /// open and nothing opens again, every request in flight has ended, and a
    /// window client changes its record no more.
    pub async fn disconnect(&self) {
        self.shared.retire().await;
    }

    /// Whether the daemon is reached right now, as far as the recovery
    /// supervisor is concerned.
    ///
    /// A predicate, not a step: unlike [`IpcClient::connect`] it neither
    /// establishes a connection nor starts a daemon, so a supervisor can
    /// observe an outage without changing it.
    pub(crate) async fn is_connected(&self) -> bool {
        self.shared.published().public().is_connected()
    }

    /// The window the open connection is attached to, `None` when none is
    /// open or it attached none.
    #[cfg(test)]
    pub(crate) async fn window_id(&self) -> Option<String> {
        self.shared
            .open()
            .ok()
            .and_then(|generation| generation.window_id())
    }

    /// This client's current connection: its serial, and the number of the
    /// generation open now, `u64::MAX` -- a number no generation gets -- when
    /// none is.
    pub(crate) fn connection_id(&self) -> (u64, u64) {
        let open = self
            .shared
            .open()
            .map_or(u64::MAX, |generation| generation.number());
        (self.shared.serial(), open)
    }

    /// Moves the window's link to lost, when this client still holds the
    /// record.
    async fn lose_link(&self, app: &impl GuiHost, window_id: &str, reason: LinkLostReason) {
        let Some(record) = self.shared.record() else {
            return;
        };
        let mut state = record.lock().await;
        if self.shared.holds(record) {
            state.move_to(app, window_id, LinkState::Lost(reason));
        }
    }

    /// Whether the open connection registered as the approver. A generation
    /// whose registration was refused opens too, so destructive operations
    /// gate on this rather than on being connected.
    pub(crate) fn is_approver_registered(&self) -> bool {
        self.shared.published().public().is_approver_registered()
    }

    /// Pulls the requests pending for this approver, on the WebView's own
    /// initiative: the same idempotent registration on the open connection,
    /// which answers with the current pending list.
    ///
    /// This emits nothing: the caller applies the returned list itself, so
    /// an event here would deliver it twice. What opening the connection
    /// settled about the registration is not changed by it.
    ///
    /// Only the control connection registers as an approver, so this is never
    /// reached on a window client; an empty list means "nothing is
    /// pending", never "wrong role".
    ///
    /// # Errors
    /// Returns [`IpcError::NotConnected`] when no connection is open, and
    /// the daemon's refusal unchanged: the caller maps the `auth_failed`
    /// refusal onto its own outcome type.
    pub(crate) async fn sync_approvals(
        &self,
        _app: &impl GuiHost,
    ) -> Result<Vec<ApprovalRequest>, IpcError> {
        debug_assert!(self.shared.kind() == ClientKind::Control);
        match self
            .request(
                &ClientMessage::RegisterApprover,
                PendingKind::RegisterApprover,
            )
            .await?
        {
            Reply::ApproverRegistered(pending) => Ok(pending),
            _ => Err(IpcError::UnexpectedReply),
        }
    }

    /// The wire revision the open connection settled on, `None` when none
    /// is open. Never a gate: the open generation's write is the only body
    /// that weighs [`speaks_this_wire`].
    #[cfg(test)]
    pub(crate) fn protocol_revision(&self) -> Option<u32> {
        self.shared.published().public().protocol_revision()
    }

    /// Refuses `message` as the open connection's write would, before anything
    /// else is weighed: a daemon of another wire revision is written nothing.
    /// With none open there is nothing to weigh against.
    ///
    /// # Errors
    /// [`IpcError::Unsupported`] when the open connection's daemon speaks
    /// another wire revision.
    pub(crate) fn weigh(&self, message: &ClientMessage) -> Result<(), IpcError> {
        match self.shared.open() {
            Ok(generation) => wire::gate(message, generation.revision()).map_err(IpcError::from),
            Err(_) => Ok(()),
        }
    }

    /// The daemon start this client last announced, `None` before the first.
    pub(crate) fn daemon_connection(&self) -> Option<DaemonConnectedPayload> {
        self.shared.daemon_connection()
    }

    /// The last change this client told of whether it is open to a daemon of
    /// another wire revision.
    pub(crate) fn daemon_compatibility(&self) -> DaemonCompatibilityPayload {
        self.shared.daemon_compatibility()
    }

    /// Sends `message` on the open connection and waits for its answer. Never
    /// waits for a connection to open: none open is [`IpcError::NotConnected`].
    async fn request(&self, message: &ClientMessage, kind: PendingKind) -> Result<Reply, IpcError> {
        self.shared.open()?.request(message, kind).await
    }

    /// Attaches the open connection at `size` (`None` keeps the window's own size).
    #[cfg(test)]
    async fn request_attach(
        &self,
        _app: &impl GuiHost,
        window_id: &str,
        size: Option<TerminalSize>,
    ) -> Result<AttachResponse, IpcError> {
        let generation = self.shared.open()?;
        request_attach(&generation, window_id, size, None)
            .await
            .into_result()
    }

    /// Writes `message` on the open connection.
    ///
    /// # Errors
    /// Returns [`IpcError`] when no connection is open, its daemon speaks
    /// another wire revision, or the write fails.
    pub(crate) async fn send(&self, message: &ClientMessage) -> Result<(), IpcError> {
        self.shared.open()?.write(message).await
    }
}

/// A request the approver gate weighs before [`IpcClient::send_destructive`]
/// writes it. Built once, so the gate weighs the very message that goes out;
/// only the constructors pair a message with the pending kind its answer settles.
#[derive(Debug)]
pub(crate) struct DestructiveRequest {
    message: ClientMessage,
    kind: PendingKind,
}

impl DestructiveRequest {
    /// Closes a window, terminating its process tree.
    pub(crate) fn close_window(window_id: &str, force: Option<bool>) -> Self {
        Self {
            message: ClientMessage::CloseWindow {
                window_id: window_id.to_owned(),
                force,
            },
            kind: PendingKind::CloseWindow,
        }
    }

    /// Sends an interrupt signal to a window's child process.
    pub(crate) fn interrupt_window(window_id: &str) -> Self {
        Self {
            message: ClientMessage::InterruptWindow {
                window_id: window_id.to_owned(),
            },
            kind: PendingKind::InterruptWindow,
        }
    }

    /// The message the request writes.
    pub(crate) fn message(&self) -> &ClientMessage {
        &self.message
    }
}

/// Registers a generation that is opening as the approver, and tells the
/// WebView what the registration reported, before the opening announces the
/// daemon start. An answer read as `None` opens nothing and tells nothing.
async fn register_approver(
    app: &impl GuiHost,
    generation: &Generation,
) -> StepReply<Option<Registration>> {
    let reply = generation
        .request_step(
            &ClientMessage::RegisterApprover,
            PendingKind::RegisterApprover,
            Some(registration_taken),
        )
        .await;
    reply.map(|answer| {
        let registration = registration_answer(&answer);
        if let Some(registration) = registration {
            let pending = match answer {
                Ok(Reply::ApproverRegistered(pending)) => pending,
                _ => Vec::new(),
            };
            tell_registration(app, registration, pending);
        }
        registration
    })
}

/// The approval list a generation that opened as `registration` shows the
/// WebView: the pending requests as a reset followed by one event each. A
/// generation that is not the approver has none pending for it, so its list
/// is reset to empty, ahead of a refusal's own news.
fn tell_registration(
    app: &impl GuiHost,
    registration: Registration,
    pending: Vec<ApprovalRequest>,
) {
    app.emit_event(
        EVENT_APPROVAL_RESET,
        ApprovalResetPayload {
            requests: pending.clone(),
        },
    );
    for request in pending {
        app.emit_event(
            EVENT_APPROVAL_REQUESTED,
            ApprovalRequestedPayload { request },
        );
    }
    if registration == Registration::Refused {
        app.emit_event(
            EVENT_APPROVAL_REGISTRATION_REFUSED,
            ApprovalRegistrationRefusedPayload {},
        );
    }
}

/// The registration the daemon's answer to `RegisterApprover` settles on;
/// `None` is an answer that opens nothing. A daemon of another wire revision
/// is not let register, and opens unregistered.
fn registration_answer(answer: &Result<Reply, IpcError>) -> Option<Registration> {
    match answer {
        Ok(Reply::ApproverRegistered(_)) => Some(Registration::Accepted),
        Err(IpcError::Rejected { code, .. }) if code == "auth_failed" => {
            Some(Registration::Refused)
        }
        Err(IpcError::Unsupported { .. }) => Some(Registration::Unregistered),
        _ => None,
    }
}

/// The revision and boot a generation's probe settles on: the daemon's
/// answer, or [`UNNAMED_REVISION`] for a daemon that does not know the probe
/// or answers it in a shape this build cannot read -- either speaks another
/// wire. `None` is any other outcome, which leaves the generation unopened.
fn revision_probe_outcome(result: &Result<Reply, IpcError>) -> Option<(u32, Option<StatusBoot>)> {
    match result {
        Ok(Reply::ProtocolRevision { revision, boot }) => Some((*revision, *boot)),
        Err(IpcError::Rejected { code, .. }) if code == ERROR_CODE_UNKNOWN_TYPE => {
            Some((UNNAMED_REVISION, None))
        }
        Err(IpcError::UnexpectedReply) => Some((UNNAMED_REVISION, None)),
        _ => None,
    }
}

/// The response an answer to `AttachView` attaches with; `None` is an answer
/// that attaches nothing.
fn attached(answer: &Result<Reply, IpcError>) -> Option<AttachResponse> {
    match answer {
        Ok(Reply::Attached(response)) => Some(response.clone()),
        _ => None,
    }
}

// What each opening step's answer counts as once its generation ends: read by
// the same function the step's own outcome is read by.

fn revision_taken(answer: &Result<Reply, IpcError>) -> TakenAnswer {
    revision_probe_outcome(answer).map_or(TakenAnswer::Refused, |(revision, _)| {
        TakenAnswer::Revision(revision)
    })
}

fn registration_taken(answer: &Result<Reply, IpcError>) -> TakenAnswer {
    registration_answer(answer).map_or(TakenAnswer::Refused, TakenAnswer::Registration)
}

fn restore_taken(answer: &Result<Reply, IpcError>) -> TakenAnswer {
    attached(answer).map_or(TakenAnswer::Refused, |_| TakenAnswer::Restore)
}

/// Attaches `generation` at `size`, or at the size the window's record holds
/// when `size` is `None`, and then brings the daemon to what the record asks
/// for: the one place a window's state is restored, whether the attach is
/// the WebView's, the window-list poll's or a reconnect's.
///
/// Restoring happens under the record's lock taken again after the reply,
/// in this order: the visibility, palette and size, then the input held
/// meanwhile in the order it was typed, then the link becomes attached,
/// only if all of it was written on `generation` and it is still the open one.
/// The state goes first because it is what the screen was when the input
/// was typed. A child that has exited is restored nothing: its held input
/// is dropped and the exit is reported.
///
/// `take` makes the attach a step of the generation's opening: its answer,
/// a refusal before the request included, is what the generation took.
async fn attach_restoring(
    app: &impl GuiHost,
    shared: &Shared,
    generation: &Arc<Generation>,
    window_id: &str,
    size: Option<TerminalSize>,
    take: Option<Take>,
) -> StepReply<Result<AttachResponse, IpcError>> {
    // A control connection has no record, and attaches no window.
    let Some(record) = shared.record() else {
        let refusal = IpcError::WindowNotAttached {
            window_id: window_id.to_owned(),
        };
        return generation.refuse(take, refusal).map(Err);
    };
    let size = {
        let mut state = record.lock().await;
        if size.is_some() {
            state.size = size;
        }
        state.size
    };
    let response = match request_attach(generation, window_id, size, take).await {
        StepReply::Answered(Ok(response)) => response,
        other => return other,
    };
    let mut state = record.lock().await;
    if !shared.holds(record) || state.link == LinkState::Superseded {
        return StepReply::Answered(Ok(response));
    }
    if response.child_exited {
        state.move_to(app, window_id, LinkState::Exited);
        app.emit_event(
            EVENT_EXIT,
            ExitPayload {
                window_id: window_id.to_owned(),
                exit_code: response.exit_code,
            },
        );
        return StepReply::Answered(Ok(response));
    }
    if state.link == LinkState::Exited {
        return StepReply::Answered(Ok(response));
    }
    let restored = match restore_state(generation, &state, size).await {
        Ok(()) => send_held(generation, &mut state).await,
        Err(error) => Err(error),
    };
    let still_open = shared
        .open()
        .is_ok_and(|open| open.number() == generation.number());
    if restored.is_err() || !still_open {
        // The answering connection is gone or going; its end or its
        // replacement attaches again. Every attach still reports its outcome.
        state.report(app, window_id);
        return StepReply::Answered(Ok(response));
    }
    state.sent = Some(SentSize {
        size: state.size,
        connection: (shared.serial(), generation.number()),
    });
    state.move_to(app, window_id, LinkState::Attached);
    StepReply::Answered(Ok(response))
}

/// Sends what the record asks for that the daemon forgot with the old
/// connection, on `generation`, stopping at the first write that fails.
async fn restore_state(
    generation: &Generation,
    state: &RecordState,
    attached_at: Option<TerminalSize>,
) -> Result<(), IpcError> {
    let resize = state
        .size
        .filter(|size| Some(*size) != attached_at)
        .map(|size| ClientMessage::Resize {
            cols: size.cols,
            rows: size.rows,
        });
    let restoring = [
        visibility_restore(state.visible),
        state.palette.clone().map(ClientMessage::SetPalette),
        resize,
    ];
    for message in restoring.into_iter().flatten() {
        generation.write(&message).await?;
    }
    Ok(())
}

/// Writes the held input, oldest first, on `generation`. Each input is let
/// go of only once it is written; a write that fails, or a generation that
/// ended, leaves the rest held for the next attach.
async fn send_held(generation: &Generation, state: &mut RecordState) -> Result<(), IpcError> {
    while let Some(input) = state.first_pending() {
        generation.write(input).await?;
        state.sent_first();
    }
    state.release_bound_if_drained();
    Ok(())
}

/// Attaches `generation` at `size` (`None` keeps the window's own size), as
/// a step of its opening when `take` is given. Waits for an attach before on
/// `generation` to be answered, as the generation routes frames to one window.
async fn request_attach(
    generation: &Generation,
    window_id: &str,
    size: Option<TerminalSize>,
    take: Option<Take>,
) -> StepReply<Result<AttachResponse, IpcError>> {
    let _turn = generation.attach_turn().await;
    // Recorded before the request goes out: the daemon may stream output
    // for the window between its `attached` reply and this task waking up,
    // and the reader needs the window id to route it.
    generation.set_window_id(Some(window_id.to_owned()));
    let message = ClientMessage::AttachView {
        window_id: window_id.to_owned(),
        size,
    };
    let reply = generation
        .request_step(&message, PendingKind::Attach, take)
        .await;
    // Only an answer that attached nothing takes the window back: with no
    // answer the generation is ending, and its end reports the window.
    reply.map(|answer| match attached(&answer) {
        Some(response) => Ok(response),
        None => {
            generation.set_window_id(None);
            Err(answer.err().unwrap_or(IpcError::UnexpectedReply))
        }
    })
}

/// Settles one pending approval request on `generation`, the open one if
/// there is one. With none, nothing is written and the answer is
/// [`IpcError::NotConnected`] as no answer, which the caller treats like any
/// other unanswered decision.
async fn request_decide_approval(
    generation: Option<&Generation>,
    request_id: &str,
    approved: bool,
) -> StepReply<Result<(), IpcError>> {
    let Some(generation) = generation else {
        return StepReply::Unanswered(IpcError::NotConnected);
    };
    let message = ClientMessage::ApprovalDecision {
        request_id: request_id.to_owned(),
        approved,
    };
    generation
        .request_step(&message, PendingKind::DecideApproval, None)
        .await
        .map(|answer| match answer {
            Ok(Reply::Done) => Ok(()),
            Ok(_) => Err(IpcError::UnexpectedReply),
            Err(error) => Err(error),
        })
}

/// How a frame reaches a connection: weighed against the connection's
/// settled revision first, so a daemon of another wire is never written
/// anything but the revision probe.
mod wire {
    use tokio::io::{AsyncWrite, AsyncWriteExt};
    use yagura_protocol::{ClientMessage, encode_correlated_client_message, frame_encode};

    use super::{IpcError, client_message_wire_tag, speaks_this_wire};

    /// Why a frame was not written whole.
    #[derive(Debug)]
    pub(super) enum WriteError {
        /// The connection's daemon speaks another wire revision, or has not
        /// told which yet: no byte was written.
        Refused { request_type: String },
        /// The write failed. Only the generation reads the error itself.
        Io(std::io::Error),
    }

    impl From<WriteError> for IpcError {
        fn from(error: WriteError) -> Self {
            match error {
                WriteError::Refused { request_type } => Self::Unsupported { request_type },
                WriteError::Io(_) => Self::Write,
            }
        }
    }

    /// Refuses `message` unless `revision` -- the one the connection settled,
    /// `None` before it did -- is this build's wire. The revision probe is
    /// what settles it, so the probe alone is never refused.
    pub(super) fn gate(message: &ClientMessage, revision: Option<u32>) -> Result<(), WriteError> {
        if matches!(message, ClientMessage::GetProtocolRevision) || speaks_this_wire(revision) {
            return Ok(());
        }
        Err(WriteError::Refused {
            request_type: client_message_wire_tag(&encode_correlated_client_message(message, None)),
        })
    }

    /// Writes `message` as one frame carrying `correlation_id`, unless
    /// [`gate`] refuses it, in which case no byte is written.
    pub(super) async fn write_frame<W: AsyncWrite + Unpin + ?Sized>(
        writer: &mut W,
        message: &ClientMessage,
        correlation_id: Option<u64>,
        revision: Option<u32>,
    ) -> Result<(), WriteError> {
        gate(message, revision)?;
        let body = encode_correlated_client_message(message, correlation_id);
        writer
            .write_all(&frame_encode(&body))
            .await
            .map_err(WriteError::Io)
    }
}

/// The message that puts a re-attached window back to the visibility it last
/// asked for, or `None` when it never asked and the daemon's default stands.
fn visibility_restore(last_visible: Option<bool>) -> Option<ClientMessage> {
    last_visible.map(|visible| ClientMessage::SetVisible { visible })
}

/// The wire `type` tag of an already-encoded client message body, read back
/// from the JSON the encoder already produced rather than a
/// second `ClientMessage`-to-tag mapping kept in step with it by hand.
///
/// Never panics: a body this crate did not itself produce (which the encoder
/// never yields) reads back as the empty string rather than a tag invented here.
fn client_message_wire_tag(body: &[u8]) -> String {
    yagura_protocol::read_frame_label(body)
        .tag
        .unwrap_or_default()
}

/// Locks a blocking slot, recovering from poisoning: a holder writes a slot in one store of
/// a value computed before anything that can fail, so a panic leaves the old value or the new.
fn lock_blocking<T>(slot: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Non-owning: the gui is a client, so it never creates the Unix stage-3
/// runtime directory; only the daemon's `main.rs` does.
///
/// `resolution` never falls back to the default instance on failure: an
/// endpoint built from `Err` would connect to whichever daemon holds the
/// default instance's endpoint, silently ignoring the reason start-up
/// failed.
///
/// # Errors
/// Returns [`IpcError::NotConnected`] when `resolution` is `Err`, and
/// [`IpcError::EndpointName`] when the current user's identifier cannot be
/// resolved.
pub fn current_endpoint_with(resolution: &InstanceResolution) -> Result<String, IpcError> {
    let namespace = resolution.as_ref().map_err(|_| IpcError::NotConnected)?;
    Ok(default_endpoint(
        &PlatformIpc::default().current_user_id()?,
        namespace,
    ))
}

#[cfg(test)]
mod host_tests;

#[cfg(test)]
mod tests;
