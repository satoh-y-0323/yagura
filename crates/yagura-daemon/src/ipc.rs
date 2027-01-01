//! IPC server: the local transport implementing the length-prefixed JSON
//! framing (LPJF) protocol on top of the daemon's [`WindowRegistry`].
//!
//! Every request that names a target carries a `window_id`, while a
//! connection is attached to at most one window at a time, so the streaming
//! messages (`frame`) stay connection-scoped. Per-window
//! resources -- PTY session, detection engine, status fan-out and the attach
//! slot -- live in [`WindowEntry`]; this module owns none of them.
//!
//! The transport, the endpoint protection and the peer check are reached
//! through the [`yagura_os`] boundary, so this module names no platform type
//! of its own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, WriteHalf};
use tokio::sync::{Notify, Semaphore, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use yagura_os::{IpcTransport, OsError, PeerAuth, PlatformIpc, ProcessStart};

use yagura_protocol::{
    ApprovalRequester, ApprovalRequesterKind, ClientMessage, ConnectionErrorCode, DaemonMessage,
    DaemonPush, DeliveryState, Frame, FrameError, HANDOFF_NOTE_MAX_BYTES,
    HANDOFF_REFERENCE_MAX_BYTES, InstructionNoticeState, InterruptOutcome, MessageError,
    OnNameTaken, OpenWindowExclusivityError, PROTOCOL_REVISION, PointerButton, PointerInput,
    PointerKind, ProfileInfo, RestoreCandidate, TerminalSize, WindowInfo, WindowStatus,
    check_input_bounds, decode_correlated_client_message, encode_correlated_daemon_message,
    encode_daemon_message, frame_decode, frame_encode, is_valid_source, read_frame_label,
    settle_window_name, validate_attachment_id, validate_handoff_target, validate_handoff_text,
    validate_launch_option_value, validate_message_text, window_mark,
};

mod approval_settings;
pub mod attachment;
pub mod chat;
mod child_watch;
mod continue_window;
mod hook;
mod inbox;
mod listing_turn;
mod mcp_change;
pub(crate) mod mcp_registration;
mod model;
mod notice_queue;
mod permit;
mod place_check;
pub mod plan;
mod profile_detail;
mod profile_enabled;
mod profile_job;
pub mod report;
mod role_files;
mod store_gate;
mod window_role;

use crate::approval::{
    ApprovalBroker, ApprovalLimits, ApproverSink, DecideError, Ticket, WithdrawReason,
};
use crate::attachment_store::{GrantOutcome, ReaderGrant, ReaderSource};
use crate::config::DaemonConfig;
use crate::control::{
    self, ControlError, DenyReason, DestructiveTool, GateVerdict, RateBucket, RequestOrigin,
};
use crate::detector::layers::DetectionLayers;
use crate::detector::reading;
use crate::handoff::{
    self, EnvelopeFrom, WaitingFacts, WaitingWake, check_envelope_len, compose_identified_envelope,
    compose_message_envelope, compose_task_notice,
};
use crate::health;
use crate::inbox::{Parcel, ParcelEnd, Sender};
use crate::input_encode::{self, ClientWrite, PointerOutcome, ViewPage, WheelOutcome};
use crate::live_policy::{self, PolicyCell};
use crate::palette_store::{self, PaletteStore};
use crate::plan_permit::{self, ChangeKind, PermitError};
use crate::profile_delivery::{
    ProfileDelivery, WakeMode, launch_context_injection, launch_prompt_injection,
};
use crate::profile_interrupt::Marked;
use crate::pty::{AttachGeneration, FrameSend, FrameSink, InputState, SendKey, ViewNote};
use crate::role_prompt::{BodyRoom, RoleLead, StartupText};
use crate::store::{self, LostWindow, LostWindows, StoreError};
use crate::token::StatusToken;
use crate::waiter::{self, WaitOutcome};
use crate::window::{
    CliInjection, HooksRoute, InputOrigin, LaunchIdentity, McpConnectionClaim, NameRefusal,
    OpenWindowRequest, OpenedWindow, RejectedArgument, RequestedCwd, TaskOrigin, WakeCommand,
    WindowEntry, WindowFacts, WindowLiveness, WindowOpenError, WindowProvenance, WindowRegistry,
    WindowRenameError, resolve_existing_dir, settled_saved_name,
};
use crate::window::{Said, StatusReport};
use yagura_protocol::holder::HolderViewOp;

use permit::{
    ApprovedOutcome, GateOutcome, OpenDescription, OpenPurpose, OpenVerdict, OpenWindow, Permit,
    PermittedAction, Verdict, await_verdict, gate_approved, gate_destructive, gate_open,
};

/// A connection accepted from the platform transport, named through the OS
/// boundary.
type Connection = <PlatformIpc as PeerAuth>::Connection;

/// A bound endpoint owning its name, named through the OS boundary.
type Listener = <PlatformIpc as IpcTransport>::Listener;

/// Proof that a connection came through [`IpcServer::verify_peer`], with the
/// process at its other end as captured once it was accepted: only
/// [`IpcServer::handle_connection`] makes one, and a relay session needs it to
/// open a connection of its own into the connection body, which so speaks
/// for the same process.
pub(crate) struct VerifiedPeer {
    /// `None` when the operating system could not name the process for
    /// certain.
    process: Option<PeerProcess>,
}

/// A connection's peer process, named for good by its id and start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeerProcess {
    pid: u32,
    start: ProcessStart,
    /// The executable it ran when it was captured, as the operating system
    /// reported it: what a refusal of it logs.
    executable: PathBuf,
}

/// The buffer of one internal connection, each way: it only paces the bytes
/// of a frame, which is never bounded by it.
const INTERNAL_CONNECTION_BUFFER: usize = 64 * 1024;

/// Upper bound on a single `send_text` payload. Independent of the frame size
/// limit: a payload that fits in a frame can still be more text than any
/// window is meant to receive in one go.
const SEND_TEXT_MAX_BYTES: usize = 1024 * 1024;

/// How many failed `identify` authentications one connection may accumulate
/// before it is closed. Bounds the number of guesses a caller that does not
/// hold a window's token can make on a single connection.
const IDENTIFY_FAILURE_LIMIT: u8 = 3;

/// The single client-facing text for an `identify` that did not authenticate.
/// Fixed and generic: it says nothing about which part of the credential was
/// wrong.
const IDENTIFY_AUTH_FAILED_MESSAGE: &str = "identify token is malformed or does not match";

/// Number of characters of the text the window's screen shows that
/// `get_window_status` returns as its `last_output_summary` field.
const LAST_OUTPUT_SUMMARY_MAX_CHARS: usize = 500;

/// The last `max_chars` characters of `text`.
fn last_chars(text: &str, max_chars: usize) -> String {
    let skip = text.chars().count().saturating_sub(max_chars);
    text.chars().skip(skip).collect()
}

/// Number of trailing lines `read_output` returns when the request omits
/// `lines`.
const READ_OUTPUT_DEFAULT_LINES: usize = 100;

/// Upper bound on the candidate payload one `list_restore_candidates`
/// response carries, measured as the summed JSON byte length of the candidates
/// themselves.
///
/// The store bounds a read to 256 rows, but not the byte size of a row's
/// text columns, so a tampered store could otherwise turn one request into a
/// multi-hundred-megabyte frame. Candidates are dropped from the row that
/// crosses this bound onward (in `position` order), which keeps the answer a
/// usable prefix instead of an error. 2 MiB sits far below the 16 MiB frame
/// limit, leaving room for the rest of the message.
pub const RESTORE_REPLY_BUDGET_BYTES: usize = 2_097_152;

/// The single client-facing text for a restore-candidate read that failed.
/// Fixed and generic: the underlying error names a path and an
/// SQLite failure, neither of which may cross the protocol boundary.
const RESTORE_READ_FAILED_MESSAGE: &str = "failed to read the previous session's windows";

/// How many daemon -> client frames may sit in a connection's outbound queue
/// before back pressure applies. The queue is what decouples this connection's
/// reader from a client that has stopped draining the connection; the bound
/// is what keeps that decoupling from turning into unbounded memory growth.
const OUTBOUND_QUEUE_CAPACITY: usize = 64;

/// How often the server looks whether its endpoint's files are still there: a few
/// times within the wait of a GUI that started a daemon it could not reach.
#[cfg(unix)]
const ENDPOINT_LOOK_INTERVAL: Duration = Duration::from_secs(1);

/// Errors returned by [`IpcServer::run`].
#[derive(Debug, Error)]
pub enum IpcError {
    /// The endpoint could not be claimed, or no further connection could be
    /// accepted on it.
    #[error("failed to serve the ipc endpoint: {0}")]
    EndpointBindFailed(#[source] OsError),
    /// Failed to build the protection applied to the endpoint.
    #[error("failed to build the ipc endpoint security: {0}")]
    SecurityInitFailed(#[source] OsError),
}

/// Outcome of processing a single decoded client frame.
enum FrameOutcome {
    /// Keep the connection open and keep reading further frames.
    Continue,
    /// Close this connection (malformed frame).
    Disconnect,
    /// A `shutdown` message was received; the whole server must stop.
    Shutdown,
}

/// The window a connection is currently attached to, together with the
/// generation it holds in that window's attach slot.
struct Attachment {
    entry: Arc<WindowEntry>,
    generation: AttachGeneration,
}

/// Everything one connection owns for the duration of its session: the
/// attachment (at most one window) and the subscriptions that feed the
/// connection's `select!` branches. None of them is live until the
/// connection attaches, which is what keeps frames and status changes away
/// from unattached connections. The view itself lives in the attached
/// window's holder, whose frames the window's link hands on.
struct ConnectionState {
    /// Names this connection as an approver in the approval ledger: a
    /// request is decided only by a connection that registered as one.
    conn_id: u64,
    attachment: Option<Attachment>,
    /// Woken by the attached window when a frame could not be queued, so
    /// the loop sees the connection broken.
    frames_failed: Arc<Notify>,
    status_rx: Option<broadcast::Receiver<StatusReport>>,
    kick_rx: Option<oneshot::Receiver<()>>,
    /// Handles of this connection's outstanding `wait_for_status` tasks. Owned
    /// here so that the concurrency limit is per connection and every task is
    /// aborted when the connection ends -- a waiter that outlived its
    /// connection would write into a dead queue.
    waiters: Vec<JoinHandle<()>>,
    /// Whether this connection registered as an approver. Who it acts as
    /// otherwise is its caller's record alone: see [`ConnectionState::origin`].
    approver: bool,
    /// Held from the moment this connection identifies as a window until it
    /// ends, however it ends, so that window's `mcp_connected` stays exact.
    mcp_claim: Option<McpConnectionClaim>,
    /// How many `identify` attempts this connection has failed to
    /// authenticate. Only credential failures count, so that a caller naming a
    /// window that does not exist cannot be disconnected by its own typo.
    identify_failures: u8,
    /// The peer's executable, canonicalized, as captured once when the
    /// connection was accepted. `None` when it could not be determined,
    /// which `register_approver` treats as a mismatch (fail-closed).
    peer_executable: Option<PathBuf>,
    /// The peer process its [`VerifiedPeer`] carries: a request in a
    /// window's name is judged against the window's tree from it.
    peer: Option<PeerProcess>,
    /// Whether this connection's first refused `register_approver` has
    /// already been logged, so a client retrying in a loop cannot flood the
    /// log with its own failures.
    approver_refusal_logged: bool,
    /// Flipped to `true` once, when this connection ends. The detached
    /// approval, handoff and `send_message` tasks this connection spawned have
    /// no other way to learn that their requester is gone, since they are
    /// deliberately not tracked in `waiters` and never aborted.
    closed: ConnectionClosed,
    /// Who this connection's requests are counted as across connections: the
    /// sender of what it puts in an inbox and the per-caller budgets.
    caller: Caller,
    /// The read this connection was answered with, until its door says it
    /// printed it with `deliver_printed`; dropped with the connection, it puts
    /// the parcels back.
    held_read: inbox::HeldSlot,
    /// On a relay session's connection for `wait_for_report`: where the
    /// reports it takes go, uncommitted, for the relay's receipt to commit.
    report_receipt: Option<report::ReportReceipt>,
    /// This connection's listings in flight, one per target: dropped with the
    /// connection, it cancels every one of them.
    listings: listing_turn::ListingTurns<listing_turn::ListingTarget>,
    /// This connection's checks of where a transcript is: dropped with the
    /// connection, it ends every one of them.
    place_checks: place_check::PlaceChecks,
}

/// A caller that stays one across calls: one direct IPC connection, or one
/// relay session, whose every call runs on a connection of its own.
#[derive(Debug, Clone)]
pub(crate) struct Caller {
    /// Drawn from the same counter as connection numbers, so it never names
    /// another caller.
    id: u64,
    /// How many windows this caller has opened for a handoff that has
    /// neither been delivered nor torn down yet. Reference-counted because a
    /// slot outlives the connection: the detached task holding it still has
    /// to give it back once it has closed the window it opened.
    open_handoffs: Arc<AtomicUsize>,
    /// The window this caller identified as, written once when an `identify`
    /// of its own is accepted: the one record every connection of the
    /// caller acts on.
    window: Arc<OnceLock<RequestOrigin>>,
}

/// The origin of a caller that has not identified.
static EXTERNAL: RequestOrigin = RequestOrigin::External;
/// The origin of a connection registered as an approver.
static APPROVER: RequestOrigin = RequestOrigin::Approver;

impl Caller {
    fn new(id: u64) -> Self {
        Self {
            id,
            open_handoffs: Arc::new(AtomicUsize::new(0)),
            window: Arc::new(OnceLock::new()),
        }
    }

    /// The window this caller identified as.
    pub(crate) fn window(&self) -> Option<&str> {
        match self.window.get() {
            Some(RequestOrigin::Window(window_id)) => Some(window_id),
            _ => None,
        }
    }

    /// Who a connection of this caller acts as: the window it identified
    /// as, or no one proven.
    fn origin(&self) -> &RequestOrigin {
        self.window.get().unwrap_or(&EXTERNAL)
    }

    /// Records that this caller identified as `window_id`; `false` when it
    /// already identified as another window.
    fn settle_window(&self, window_id: &str) -> bool {
        matches!(
            self.window
                .get_or_init(|| RequestOrigin::Window(window_id.to_owned())),
            RequestOrigin::Window(settled) if settled == window_id
        )
    }
}

impl ConnectionState {
    /// The state of a direct IPC connection, which is a caller of its own.
    fn new(conn_id: u64, peer: &VerifiedPeer, peer_executable: Option<PathBuf>) -> Self {
        Self::of_caller(conn_id, Caller::new(conn_id), peer, peer_executable)
    }

    fn of_caller(
        conn_id: u64,
        caller: Caller,
        peer: &VerifiedPeer,
        peer_executable: Option<PathBuf>,
    ) -> Self {
        Self {
            conn_id,
            approver: false,
            caller,
            attachment: None,
            frames_failed: Arc::new(Notify::new()),
            status_rx: None,
            kick_rx: None,
            waiters: Vec::new(),
            mcp_claim: None,
            identify_failures: 0,
            peer_executable,
            peer: peer.process.clone(),
            approver_refusal_logged: false,
            closed: ConnectionClosed::new(),
            held_read: inbox::HeldSlot::default(),
            report_receipt: None,
            listings: listing_turn::ListingTurns::new(),
            place_checks: place_check::PlaceChecks::new(),
        }
    }

    /// Who this connection acts as, which is what the destructive gate
    /// judges a request against: an approver once it registered as one, and
    /// otherwise whatever its caller's record says. Starts out unproven and
    /// only ever widens.
    fn origin(&self) -> &RequestOrigin {
        if self.approver {
            &APPROVER
        } else {
            self.caller.origin()
        }
    }

    /// The state of a relay session's own connection for the session's
    /// `caller`, acting as the window the caller identified as, with no window
    /// claim of its own and no peer executable, so it never becomes an
    /// approver. Its peer is the relay connection's.
    fn internal(
        conn_id: u64,
        caller: Caller,
        peer: &VerifiedPeer,
        report_receipt: Option<report::ReportReceipt>,
    ) -> Self {
        Self {
            report_receipt,
            ..Self::of_caller(conn_id, caller, peer, None)
        }
    }

    /// Tells the attached window's view what changed; nothing without an
    /// attachment.
    fn note_view(&self, note: ViewNote) {
        if let Some(attachment) = &self.attachment {
            attachment
                .entry
                .session()
                .note_view(attachment.generation, note);
        }
    }

    /// The window this connection is attached to, if any.
    fn attached_entry(&self) -> Option<Arc<WindowEntry>> {
        self.attachment
            .as_ref()
            .map(|attachment| attachment.entry.clone())
    }

    /// Number of waiters still running, after forgetting the finished ones.
    /// Completed tasks must not count against the limit, or a long-lived
    /// connection would exhaust its budget permanently.
    fn live_waiter_count(&mut self) -> usize {
        self.waiters.retain(|handle| !handle.is_finished());
        self.waiters.len()
    }

    fn abort_waiters(&mut self) {
        for handle in self.waiters.drain(..) {
            handle.abort();
        }
    }
}

/// Result of queueing a droppable streaming message (`status_changed`) on the
/// outbound queue.
enum StreamSend {
    /// The frame is queued and will be written in order.
    Queued,
    /// The queue was full, so the frame was dropped (back pressure).
    Dropped,
    /// The writer is gone: nothing can be sent on this connection any more.
    Closed,
}

/// What one `close_window` asks for, and who asks.
struct CloseRequest {
    force: bool,
    /// The requesting window, which is not told of the end it asked for.
    closer: Option<String>,
}

/// What a request queued for approval runs once it is approved, carrying the
/// arguments its handler already validated.
enum PendingAction {
    /// A message envelope and who sends it.
    SendText(String, Sender),
    Interrupt(InterruptMeans),
    Close(CloseRequest),
    /// A handoff envelope and who sends it, plus the requesting window's id
    /// for the audit line (the envelope's own bytes are never logged), the
    /// budget slot of this handoff, given back when the action is dropped, and
    /// the attachment the envelope points at.
    SendHandoff {
        text: String,
        sender: Sender,
        requester: Option<String>,
        slot: Option<HandoffSlot>,
        attachment: Option<HandoffAttachment>,
    },
}

impl PendingAction {
    /// The gated tool this action performs.
    fn tool(&self) -> DestructiveTool {
        match self {
            Self::SendText(..) => DestructiveTool::SendMessage,
            Self::Interrupt(_) => DestructiveTool::InterruptWindow,
            Self::Close(_) => DestructiveTool::CloseWindow,
            Self::SendHandoff { .. } => DestructiveTool::SendHandoff,
        }
    }
}

/// How a pending approval request ended, once the ledger entry has been
/// settled.
// Built once per request and consumed at once; boxing the answer would put an
// indirection in every caller's pattern and buy nothing.
#[allow(clippy::large_enum_variant)]
enum ApprovalEnd {
    /// An approver approved it.
    Approved,
    /// It was denied, or nobody decided before the deadline (or the ledger
    /// entry vanished without an answer, which leaves the requester the same
    /// fail-closed outcome). Carries the answer the requester must get.
    Refused(DaemonMessage),
    /// The requester left it first, for this reason: its connection may be
    /// gone, with nobody left to answer.
    RequesterGone(Left),
}

/// One `send_handoff` request's caller-supplied arguments, kept together so
/// the handler reads them as the single message they arrived in.
struct HandoffRequest {
    window_id: Option<String>,
    profile: Option<String>,
    cwd: Option<String>,
    name: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    reference: String,
    note: String,
    attachment_id: Option<String>,
}

/// The attachment a handoff points at, with the grant its delivery makes.
struct HandoffAttachment {
    runtime: Arc<attachment::AttachmentRuntime>,
    grant: ReaderGrant,
}

/// A launch profile resolved into everything the registry needs, with
/// nothing spawned yet: deciding what to launch and launching it are separate
/// steps, so a request that will be refused never starts a child.
struct PlannedOpen {
    request: OpenWindowRequest,
    extra_env: Vec<(String, String)>,
    /// The profile's `[mcp]` and `[hooks]` tables prepared for this launch,
    /// in the order they are appended to the argv, rendered right before
    /// spawn once the paths they name are as the CLI sees them. A table that
    /// is absent, or cannot be prepared, contributes nothing.
    profile_injections: Vec<crate::profile::UnrenderedInjection>,
    /// How the paths `profile_injections` name are converted for the CLI;
    /// `None` when the profile hands them over unchanged.
    host_paths: Option<mcp_registration::PathConversion>,
    /// What tells, right before spawn, whether the CLI's own settings already
    /// name the `[mcp]` injection's server; `None` when the profile has no
    /// `absent` guard or no `[mcp]` injection was planned.
    mcp_absent: Option<mcp_registration::AbsentRead>,
    /// The injections that follow the profile's own (a launch prompt), in
    /// argv order.
    injections: Vec<CliInjection>,
    /// What the `[hooks]` injection depends on, checked right before spawn:
    /// `None` when it depends on nothing.
    hooks_gate: Option<HooksGate>,
    /// How the profile arranges hooks for its CLI, before the gate is read
    /// and the argv is spawned.
    hooks: HooksRoute,
    /// How the window's credentials reach its CLI.
    credentials: crate::profile::CredentialsMode,
    /// The profile's `[credentials] launch_args`, for the spawn's argv only.
    launch_args: Vec<String>,
    /// The profile's `[command] launch_only`, for the spawn's argv only.
    launch_only: Vec<String>,
    /// Recorded on the window, so a restore can launch it through the same
    /// profile again.
    launch: LaunchIdentity,
    /// The profile's `[delivery]` table: how the window's doors answer.
    delivery: Option<ProfileDelivery>,
    /// What a wake by command runs, when the profile wakes that way.
    wake_command: Option<WakeCommand>,
    /// The profile's `[launch_overlay]` table.
    launch_overlay: Option<crate::launch_overlay::LaunchOverlaySpec>,
    /// The profile's `[hook_timeout]` table, read with the `[hooks]` texts
    /// it fills, which the window keeps as a fact.
    hook_timeouts: crate::profile::HookTimeouts,
    /// How the launch turns the other instances' bridge registrations off,
    /// read right before spawn; `None` when the profile cannot say.
    bridge_scan: Option<mcp_registration::BridgeScan>,
    /// How the launch names, in its `[hooks]` or its arguments, the other
    /// instances' bridges its CLI must not start, read right before spawn;
    /// `None` when it names none.
    bridge_deny: Option<mcp_registration::DenyScan>,
    /// What the profile cannot do on this host
    /// ([`crate::profile::shim_limits`]).
    limits: Vec<yagura_protocol::ProfileLimit>,
    /// Whether the profile declares a way to hand its CLI the bridge
    /// ([`crate::profile::takes_role`]).
    takes_role: bool,
    /// Whether the profile's hooks tell where the CLI's transcript is.
    names_transcript: bool,
    /// The environment the launch is handed a transcript's place for: in any
    /// other it would name another file, so the window is not opened. `None`
    /// for a launch that is handed none, or on the daemon's own host.
    handed_in: Option<crate::transcript_place::LaunchEnvironment>,
    /// Decides, right before spawn, whether the window is handed the room's
    /// introduction.
    chat: Arc<chat::ChatRuntime>,
    /// The role the window is opened with, as a lead that holds the pointer
    /// only: a command line never carries a role's text. `None` for a window
    /// with no role.
    startup_role: Option<RoleLead>,
}

impl PlannedOpen {
    /// The limit on `capability`, when the profile has one on this host.
    fn limit(
        &self,
        capability: yagura_protocol::ProfileCapability,
    ) -> Option<&yagura_protocol::ProfileLimit> {
        self.limits
            .iter()
            .find(|limit| limit.capability == capability)
    }
}

/// A registration whose settings-file entries must hold for a launch to keep
/// its `[hooks]` injection, with the profile environment its file tools run
/// under.
struct HooksGate {
    /// The profile id, named when the gate takes the hooks away.
    profile: String,
    registration: crate::mcp_registration::McpRegistrationSpec,
    env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    /// The slot an out-of-date registration is rewritten under.
    writes: Arc<Semaphore>,
}

/// Why a launch's `[hooks]` are left out by its [`HooksGate`].
enum HooksLeftOut {
    /// No entry of this instance is in the CLI's settings.
    NotRegistered,
    /// The entries are there but out of date, and could not be rewritten
    /// (or read): the fixed reason.
    NotRewritten(&'static str),
}

/// What [`IpcServer::handle_open_task_window`] learns while it still holds
/// the plan's lock: the change permit itself (so the lock stays held across
/// the async spawn that follows), the plan's cwd, and the task's three
/// unresolved assignment sources.
struct OpenTaskPrelude {
    permit: plan_permit::ChangePermit,
    cwd: String,
    title: String,
    parent: Option<crate::plan::Assignment>,
    user: Option<crate::plan::Assignment>,
    role: Option<String>,
    /// Whether the task has a request, in its text or in an attachment. When
    /// it has one, a `[yagura task]` notice is queued on the window this
    /// handler opens.
    needs_notice: bool,
    /// The attachment holding the task's request, which the window is to be
    /// let read.
    instruction_attachment_id: Option<String>,
}

/// Why [`IpcServer::handle_open_task_window`]'s locked prelude refused,
/// beyond a permit refusal.
enum OpenTaskOutcome {
    Permit(PermitError),
    Store(StoreError),
    /// Unreachable in practice: the store's own mutex is held for the whole
    /// closure this is returned from, so nothing else could have deleted the
    /// plan in between the existence check and this read.
    Vanished,
    /// `task_id` names no task of this plan.
    TaskNotFound,
    /// The task's currently bound window can still take a request; opening a
    /// second one before that window is closed or its child exits is refused
    /// rather than binding a second window to the same task, so two writers
    /// never work on one task's files at once.
    AlreadyBound,
}

/// The daemon-wide collaborators one destructive request is judged against.
///
/// Borrowed rather than owned so that a connection's own task and a detached
/// one can each build it out of what they already hold, and so the gate stays
/// a single function both of them call.
struct GateContext<'a> {
    config: &'a DaemonConfig,
    broker: &'a ApprovalBroker,
    registry: &'a WindowRegistry,
    origin: &'a RequestOrigin,
    /// The caller an approval it asks for is counted against.
    caller_id: u64,
    policy: &'a PolicyCell,
}

/// Everything a profile-addressed handoff needs to start its window once
/// both gates allow it.
///
/// Owned throughout: while an approver is asked, the handoff waits on a task
/// of its own, holding the slot it reserved. Nothing has started yet.
struct ProfileHandoffOpen {
    planned: PlannedOpen,
    provenance: WindowProvenance,
    outbound: Arc<Outbound>,
    registry: Arc<WindowRegistry>,
    broker: Arc<ApprovalBroker>,
    config: DaemonConfig,
    origin: RequestOrigin,
    caller_id: u64,
    /// Raised when the requester leaves: its connection closes, or its
    /// window is interrupted.
    closed: LeftWatch,
    envelope: String,
    /// What the approver of the envelope reads: the lines naming what would
    /// be started, then the envelope.
    approval_text: String,
    slot: HandoffSlot,
    policy: Arc<PolicyCell>,
}

impl ProfileHandoffOpen {
    /// Ends the handoff before any window exists: the slot is given back,
    /// then `message` answers the requester.
    fn abandon(self, message: &DaemonMessage) {
        abandon_handoff(&self.outbound, self.slot, message);
    }
}

/// Everything [`deliver_handoff`] needs to put an envelope in a window's
/// inbox and answer what became of it: no gate is consulted here, so this
/// carries none of the daemon-wide collaborators a gate call needs.
struct DeliveryJob {
    outbound: Arc<Outbound>,
    registry: Arc<WindowRegistry>,
    entry: Arc<WindowEntry>,
    envelope: String,
    /// Who sends the envelope: what it counts against, and who may withdraw
    /// it.
    sender: Sender,
    requester: Option<String>,
    slot: Option<HandoffSlot>,
    /// Raised when the requester left: its connection closed, its CLI ended
    /// the turn the request was made in, or its window was interrupted. Read
    /// only before the envelope is put in.
    closed: LeftWatch,
    /// The licence this delivery runs under, taken by value so a job cannot
    /// be assembled for a handoff no gate allowed.
    permit: Permit<permit::SendHandoff>,
    /// What the target is let read once the envelope is put in.
    attachment: Option<HandoffAttachment>,
}

/// One outstanding-handoff slot: a handoff this caller has accepted and
/// not yet answered -- the approval wait and the wait for an attempt to hand
/// the envelope over included. A window opened from a profile always belongs
/// to such a handoff, so at most N profile-opened windows await their start.
///
/// Held from acquisition until the answer is sent -- the approval wait
/// included, so a handoff awaiting a decision still counts against its
/// budgets. They are given back when this is dropped.
struct HandoffSlot {
    _per_caller: CounterGuard,
    /// Held from acceptance for a handoff that opens a window: the budget
    /// also bounds the windows (child processes) waiting to start.
    _daemon: Option<CounterGuard>,
}

/// Which of the two budgets refused a slot.
enum SlotExhausted {
    PerCaller,
    Daemon,
}

/// One unit taken from a bounded counter, given back when dropped.
struct CounterGuard {
    counter: Arc<AtomicUsize>,
}

impl HandoffSlot {
    /// Takes one slot from the per-caller budget and then one from the
    /// daemon-wide budget.
    ///
    /// # Errors
    ///
    /// Returns the [`SlotExhausted`] naming the budget that was already at
    /// its limit. Each step is a compare-and-swap that increments only
    /// while the counter is below its limit, so two callers racing for the
    /// last slot can never both take it. The first step is held as a
    /// guard, so a refusal from the second gives it back by dropping that
    /// guard: a slot exists only when both budgets granted one.
    fn try_acquire(
        per_caller: &Arc<AtomicUsize>,
        per_caller_max: usize,
        daemon: &Arc<AtomicUsize>,
        daemon_max: usize,
    ) -> Result<Self, SlotExhausted> {
        let per_caller =
            CounterGuard::try_take(per_caller, per_caller_max).ok_or(SlotExhausted::PerCaller)?;
        let daemon = CounterGuard::try_take(daemon, daemon_max).ok_or(SlotExhausted::Daemon)?;
        Ok(Self {
            _per_caller: per_caller,
            _daemon: Some(daemon),
        })
    }

    /// Takes the per-caller slot only: a handoff to an existing window
    /// starts no process.
    ///
    /// # Errors
    ///
    /// [`SlotExhausted::PerCaller`] when this caller is at its limit.
    fn try_acquire_per_caller(
        per_caller: &Arc<AtomicUsize>,
        per_caller_max: usize,
    ) -> Result<Self, SlotExhausted> {
        let per_caller =
            CounterGuard::try_take(per_caller, per_caller_max).ok_or(SlotExhausted::PerCaller)?;
        Ok(Self {
            _per_caller: per_caller,
            _daemon: None,
        })
    }
}

impl SlotExhausted {
    /// The refusal the caller is answered with, naming the budget that ran
    /// out so an operator can tell one busy caller apart from a busy
    /// daemon.
    fn to_message(&self) -> DaemonMessage {
        let limit = match self {
            Self::PerCaller => "per-caller",
            Self::Daemon => "daemon-wide",
        };
        error_msg(
            "resource_exhausted",
            &format!("too many handoffs are in flight ({limit} limit)"),
        )
    }
}

impl CounterGuard {
    /// Takes one unit if the counter is below `max`, or `None` if it is not.
    fn try_take(counter: &Arc<AtomicUsize>, max: usize) -> Option<Self> {
        crate::window::take_one_below(counter, max).then(|| Self {
            counter: Arc::clone(counter),
        })
    }
}

impl Drop for CounterGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The refusal for an envelope past what one sender may leave in a window's
/// inbox ([`DaemonConfig::max_queued_per_sender`]).
fn sender_bound_msg() -> DaemonMessage {
    error_msg(
        "resource_exhausted",
        "the window's inbox already holds as many of this sender's envelopes as one sender may \
         leave there; withdraw one with withdraw_message, or wait until one is handed over",
    )
}

/// The refusal for an envelope the window's inbox has no room for.
fn inbox_full_msg() -> DaemonMessage {
    error_msg(
        "resource_exhausted",
        "the window's inbox already holds as many messages as it takes",
    )
}

/// The refusal for a request past this connection's `max_waiters_per_conn`.
fn pending_waits_exhausted_msg() -> DaemonMessage {
    error_msg(
        "resource_exhausted",
        "this connection already holds the maximum number of pending waits",
    )
}

/// The refusal for a size outside the window limits.
fn size_out_of_range_msg() -> DaemonMessage {
    error_msg(
        "invalid_argument",
        &format!(
            "cols must be within {}..={max} and rows within {}..={max}",
            yagura_protocol::MIN_WINDOW_COLS,
            yagura_protocol::MIN_WINDOW_ROWS,
            max = yagura_protocol::MAX_WINDOW_DIMENSION
        ),
    )
}

/// The write side of one connection: daemon -> client frames are queued here
/// and written to the connection by a dedicated task ([`write_loop`]).
///
/// # Why a queue
///
/// Reading and writing the same connection from a single `select!` loop
/// deadlocks against a client that stops draining its end: the daemon's
/// `write_all` blocks on the full connection buffer, which stops the loop
/// from polling its read branch, which stops the client's own writes from
/// ever being consumed.
/// Queueing makes every send non-blocking, so the reader keeps draining the
/// client's frames no matter how far behind the client's reads are.
///
/// # Back pressure
///
/// The queue holds at most [`OUTBOUND_QUEUE_CAPACITY`] frames, and the two
/// classes of frames handle exhaustion differently:
///
/// * `status_changed` pushes are *droppable*: the next change republishes the
///   current status.
/// * Replies to client requests, and the parts of a view's `frame`, are *not*
///   droppable: silently discarding one would leave the client waiting for an
///   answer -- or a frame to acknowledge -- that never comes. A view sends at
///   most one frame before it is acknowledged, so frames never pile up here.
///   A message that cannot be queued therefore marks the connection broken
///   and it is closed at the next checkpoint (fail-closed) -- a client that
///   stops reading while it keeps issuing requests cannot be served
///   correctly. A frame is queued by the window's link ([`ViewFrames`]),
///   which wakes the connection when it could not.
///
/// A closed queue (the writer task exited after a write error) is likewise
/// terminal and closes the connection.
///
/// # Pushes and answers
///
/// This is the connection's side for what no request asked for: pushes,
/// view frames, and errors about the connection itself. It knows no
/// request, so nothing sent through it can carry a `correlation_id`. A
/// request is answered through an [`Outbound`] made for it.
struct ConnectionOutbound {
    tx: mpsc::Sender<Vec<u8>>,
    /// Shared with the view's frame sink, so a frame that cannot be queued
    /// marks the connection itself broken.
    broken: Arc<AtomicBool>,
    /// Turns `true` once the peer has closed its side.
    gone: watch::Sender<bool>,
    /// Woken once the daemon has decided to end this connection.
    closing: Arc<Notify>,
}

impl ConnectionOutbound {
    fn new(tx: mpsc::Sender<Vec<u8>>) -> Self {
        Self {
            tx,
            broken: Arc::new(AtomicBool::new(false)),
            gone: watch::channel(false).0,
            closing: Arc::new(Notify::new()),
        }
    }

    /// The daemon has decided to end this connection: the writer writes out
    /// what is queued, including frames queued before it notices this, and
    /// then releases the write half. Frames queued after it notices are
    /// refused.
    fn close(&self) {
        // A stored permit, so the writer sees it even if it is not waiting yet.
        self.closing.notify_one();
    }

    /// The receiving end of [`Self::close`], for the writer task.
    fn closing(&self) -> Arc<Notify> {
        Arc::clone(&self.closing)
    }

    /// The side one request is answered through; `correlation_id` is the one
    /// that request carried, returned on every answer without being read.
    fn answer_for(self: &Arc<Self>, correlation_id: Option<u64>) -> Arc<Outbound> {
        Arc::new(Outbound {
            connection: Arc::clone(self),
            correlation_id,
            answered: None,
        })
    }

    /// Records that the peer has closed its side of the connection.
    fn mark_gone(&self) {
        self.gone.send_replace(true);
    }

    /// Resolves once the peer has closed its side of the connection, so a
    /// request waiting without a bound has no one left to answer.
    async fn gone(&self) {
        let mut gone = self.gone.subscribe();
        // The sender lives as long as `self`, so this only ends on `true`.
        let _ = gone.wait_for(|gone| *gone).await;
    }

    /// Queues a frame no request asked for, through the same non-droppable
    /// path as an answer.
    fn push(&self, msg: DaemonPush) {
        self.queue(encode_push(msg));
    }

    /// Queues an encoded frame. Failure to queue is terminal for the
    /// connection (see the back-pressure rules above).
    fn queue(&self, frame: Vec<u8>) {
        if self.tx.try_send(frame).is_err() {
            self.broken.store(true, Ordering::Relaxed);
        }
    }

    /// Queues a streaming frame, reporting back-pressure to the caller
    /// instead of closing the connection.
    fn stream(&self, msg: DaemonPush) -> StreamSend {
        match self.tx.try_send(encode_push(msg)) {
            Ok(()) => StreamSend::Queued,
            Err(mpsc::error::TrySendError::Full(_)) => StreamSend::Dropped,
            Err(mpsc::error::TrySendError::Closed(_)) => {
                self.broken.store(true, Ordering::Relaxed);
                StreamSend::Closed
            }
        }
    }

    fn is_broken(&self) -> bool {
        self.broken.load(Ordering::Relaxed)
    }

    /// Where the attached window sends this connection's frames; `failed`
    /// is woken when one could not be queued.
    fn view_frames(&self, failed: Arc<Notify>) -> Arc<dyn FrameSink> {
        Arc::new(ViewFrames {
            tx: self.tx.clone(),
            broken: Arc::clone(&self.broken),
            failed,
        })
    }
}

/// A connection's frames, handed on by its window's link: the one place a
/// view's frame is encoded and queued.
struct ViewFrames {
    tx: mpsc::Sender<Vec<u8>>,
    broken: Arc<AtomicBool>,
    failed: Arc<Notify>,
}

impl FrameSink for ViewFrames {
    fn try_send(&self, frame: Frame, _key: &SendKey) -> FrameSend {
        let failed = match self.tx.try_send(encode_push(DaemonPush::Frame(frame))) {
            Ok(()) => return FrameSend::Sent,
            Err(mpsc::error::TrySendError::Full(_)) => FrameSend::Full,
            Err(mpsc::error::TrySendError::Closed(_)) => FrameSend::Closed,
        };
        self.broken.store(true, Ordering::Relaxed);
        failed
    }

    fn wake(&self) {
        self.failed.notify_one();
    }
}

/// The side one request is answered through: every frame it sends carries
/// the `correlation_id` the request carried, and a request that carried none
/// is answered with none.
///
/// It sends answers only. A frame that follows the answer unasked goes
/// through [`Outbound::connection`], which knows no `correlation_id`.
struct Outbound {
    connection: Arc<ConnectionOutbound>,
    correlation_id: Option<u64>,
    /// `Some` on a handle made for one request that two parties race to
    /// answer ([`Outbound::for_one_answer`]): set by its first reply, after
    /// which its replies are dropped.
    answered: Option<AtomicBool>,
}

impl Outbound {
    /// The answering side of a request carrying no `correlation_id`, on a
    /// connection of its own.
    #[cfg(test)]
    fn new(tx: mpsc::Sender<Vec<u8>>) -> Self {
        Self {
            connection: Arc::new(ConnectionOutbound::new(tx)),
            correlation_id: None,
            answered: None,
        }
    }

    /// The connection this request came in on, for what follows its answer
    /// unasked.
    fn connection(&self) -> &Arc<ConnectionOutbound> {
        &self.connection
    }

    /// A handle for the same request that two parties may race to answer:
    /// whichever replies first is the request's answer.
    fn for_one_answer(&self) -> Arc<Self> {
        Arc::new(Self {
            connection: Arc::clone(&self.connection),
            correlation_id: self.correlation_id,
            answered: Some(AtomicBool::new(false)),
        })
    }

    /// Queues an answer to the request. Failure to queue is terminal for the
    /// connection (see the back-pressure rules on [`ConnectionOutbound`]).
    ///
    /// A kind no request asks for ([`DaemonMessage::is_push_kind`]) is not
    /// the request's answer: it goes out as a push, with no `correlation_id`,
    /// and leaves the request's answer to come.
    fn reply(&self, msg: &DaemonMessage) {
        if msg.is_push_kind() {
            self.connection.queue(encode_frame(msg));
            return;
        }
        if let Some(answered) = &self.answered
            && answered.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let body = encode_correlated_daemon_message(msg, self.correlation_id);
        self.connection.queue(frame_encode(&body));
    }

    fn is_broken(&self) -> bool {
        self.connection.is_broken()
    }

    /// See [`ConnectionOutbound::gone`].
    async fn gone(&self) {
        self.connection.gone().await;
    }
}

impl ApproverSink for ConnectionOutbound {
    /// An unsolicited approval frame is queued through the same non-droppable
    /// path as a reply: a human who never learns that a request exists is the
    /// worst failure this feature has. A queue that cannot take it therefore
    /// marks the connection broken, and reporting that back evicts this
    /// approver from the ledger.
    fn push(&self, msg: &DaemonPush) -> bool {
        ConnectionOutbound::push(self, msg.clone());
        !self.is_broken()
    }
}

/// The IPC server: serves the protocol against a [`WindowRegistry`] over the
/// platform's local transport, governed by the [`DaemonConfig`] the registry
/// was built with.
/// Constructed once and driven to completion by [`IpcServer::run`].
pub struct IpcServer {
    registry: Arc<WindowRegistry>,
    endpoint: String,
    config: DaemonConfig,
    /// Daemon-wide `StatusEvent` rate bucket. Shared by every
    /// connection: a per-connection bucket would be reset by
    /// simply reconnecting.
    rate_bucket: Arc<Mutex<RateBucket>>,
    /// Mints one identifier per accepted connection, so that the approval
    /// ledger can name a connection without holding a reference to it.
    next_conn_id: AtomicU64,
    /// The pending-approval ledger every connection shares: a request
    /// submitted on one connection is decided on another.
    ///
    /// Reference-counted because the detached task that finishes a
    /// profile-addressed handoff reaches the same ledger from outside any
    /// connection's own task.
    broker: Arc<ApprovalBroker>,
    /// The live approval policy every destructive decision reads, seeded
    /// from `config`'s startup fields and mutated only through the approval
    /// settings IPC handlers.
    policy: Arc<PolicyCell>,
    /// How many windows this daemon has opened for a handoff that has
    /// neither been delivered nor torn down yet, across every connection.
    open_handoffs: Arc<AtomicUsize>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
    /// Turned `true` once, right before the first connection is accepted;
    /// see [`IpcServer::with_accepting`].
    accepting: Option<watch::Sender<bool>>,
    /// The chat room's runtime state. [`IpcServer::new`] builds this with no
    /// chat at all (`ChatRuntime::unwired`, no store touched); the
    /// chat-serving entry point is [`IpcServer::new_with_chat`].
    chat: Arc<chat::ChatRuntime>,
    /// The plan ledger's runtime state. [`IpcServer::new`] and
    /// [`IpcServer::new_with_chat`] build this disabled the same way `chat`
    /// is; the ledger-serving entry point is [`IpcServer::new_with_ledger`].
    ledger: Arc<plan::PlanRuntime>,
    /// The attachment store, disabled until [`IpcServer::with_attachments`].
    attachments: Arc<attachment::AttachmentRuntime>,
    /// Admits every access to the role files (`role_files::with_role_files`)
    /// so none runs on a request's own async task, sized the same way
    /// `WindowRegistry`'s own `workspace_walks` is.
    role_and_profile_reads: Semaphore,
    /// Held from its first read to its answer by every request that writes the
    /// role files (`save_roles`, `save_role_prompt`) and by every read that
    /// settles a save that stopped part way (`list_roles`, `get_role`, a
    /// window's role), so no two of them move the same prompt places at once.
    /// A write waits for it; a read that cannot take it answers without
    /// settling and without waiting.
    role_files_write: tokio::sync::Mutex<()>,
    /// Admits reads of a window's terminal model (`read_output` and the
    /// status summary), each on a blocking thread, sized like
    /// `role_and_profile_reads`.
    window_text_reads: Semaphore,
    /// Admits `list_model_choices`' listing commands, sized by
    /// [`DaemonConfig::model_choices_max_concurrent`] and taken in the order
    /// the listings asked. `Arc`-wrapped so a listing's detached task can
    /// hold an owned permit for as long as its own run takes, independent of
    /// the connection that asked for it.
    model_choices_listing: Arc<Semaphore>,
    /// Admits the row reads of every `list_mcp_registrations` listing across
    /// the daemon, sized by
    /// [`DaemonConfig::mcp_registration_status_max_concurrent`] and taken in
    /// the order the rows asked (see
    /// [`mcp_registration::handle_list_mcp_registrations`]).
    mcp_registration_row_reads: Arc<Semaphore>,
    /// Admits the window launches reading their CLI's registrations, sized by
    /// [`DaemonConfig::mcp_registration_status_max_concurrent`]; apart from
    /// `mcp_registration_row_reads` so a slow status read never holds a launch.
    mcp_launch_listings: Arc<Semaphore>,
    /// Admits at most one `run_mcp_registration` operation (register /
    /// update / remove) across the whole daemon at a time, held for as long
    /// as that operation's own steps and status re-read take (see
    /// [`mcp_registration::handle_run_mcp_registration`]).
    mcp_registration_changes: Arc<Semaphore>,
    /// The change running now, or the last one that finished, for the
    /// listing's `running` and the copy sent to an approver that registers.
    mcp_change_ledger: Arc<mcp_change::McpChangeLedger>,
    /// Serializes every write of the registrations' settings files: a user's
    /// operation waits for it, a rewrite at launch or listing gives up after
    /// [`DaemonConfig::mcp_listing_timeout`].
    mcp_registration_writes: Arc<Semaphore>,
    /// Admits the profile reads of `run_hook`, each on a blocking thread, sized
    /// like `role_and_profile_reads`.
    hook_profile_reads: Semaphore,
    /// Judges whether a request in a window's name comes from the window's
    /// tree.
    lineage: credentialed::LineageGate,
    /// Every window's inbox of reports from the windows it opened or owns
    /// tasks for. Memory only, and always enabled.
    reports: Arc<report::ReportInboxes>,
    /// Admits one `get_daemon_health` pseudoconsole check at a time: the check
    /// reads and hashes files on a blocking thread, and any connection may ask.
    health_checks: Semaphore,
    /// Where `set_default_palettes` is saved, so a daemon started again
    /// answers with it. Disabled until [`IpcServer::with_palette_store`]:
    /// the palettes then live in the registry's memory only.
    palette_store: store_gate::StoreGate<PaletteStore>,
    /// Held only so the registry's notice launcher, which refers to it
    /// weakly, stays live for as long as this server does.
    _notice_agents: Arc<notice_queue::NoticeAgents>,
    /// How many relay sessions are open, per window and without one.
    relay_sessions: Arc<crate::mcp::relay_session::SessionCounts>,
}

impl IpcServer {
    /// Builds a server around an already-constructed [`WindowRegistry`].
    ///
    /// Window lifecycle is the registry's responsibility: in production every
    /// window is opened through this server once the endpoint is secured
    /// (`main.rs`), while tests open `echo_child`-backed windows directly.
    pub fn new(
        registry: Arc<WindowRegistry>,
        endpoint: impl Into<String>,
        config: DaemonConfig,
    ) -> Self {
        let chat = Arc::new(chat::ChatRuntime::unwired(&config));
        Self::new_with_chat(registry, endpoint, config, chat)
    }

    /// Builds a server the same way [`IpcServer::new`] does, but serving
    /// `send_chat` / `broadcast_chat` / `read_chat` through `chat` instead of
    /// `unsupported`. `chat` is built by the caller
    /// (`main.rs` / `Harness::start_with_chat`) so opening its store -- a
    /// blocking operation -- never happens on this constructor's own,
    /// synchronous path. The plan ledger starts out disabled the same way
    /// `chat` does in [`IpcServer::new`]; [`IpcServer::with_ledger`] wires
    /// one in.
    pub fn new_with_chat(
        registry: Arc<WindowRegistry>,
        endpoint: impl Into<String>,
        config: DaemonConfig,
        chat: Arc<chat::ChatRuntime>,
    ) -> Self {
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let rate_bucket = Arc::new(Mutex::new(RateBucket::new(
            config.status_event_burst,
            config.status_event_per_sec,
        )));
        // The registry's nonce is the only per-boot suffix, so a window id
        // and a request id from one daemon instance cannot disagree on it.
        let broker = Arc::new(ApprovalBroker::new(registry.boot_nonce()));
        let policy = Arc::new(PolicyCell::from_config(&config));
        let role_and_profile_reads = Semaphore::new(config.max_windows);
        let window_text_reads = Semaphore::new(config.max_windows);
        let hook_profile_reads = Semaphore::new(config.max_windows);
        let lineage = credentialed::LineageGate::new(config.max_windows);
        let model_choices_listing = Arc::new(Semaphore::new(config.model_choices_max_concurrent));
        let mcp_registration_row_reads = Arc::new(Semaphore::new(
            config.mcp_registration_status_max_concurrent,
        ));
        let mcp_launch_listings = Arc::new(Semaphore::new(
            config.mcp_registration_status_max_concurrent,
        ));
        let mcp_registration_changes = Arc::new(Semaphore::new(1));
        let mcp_change_ledger = Arc::new(mcp_change::McpChangeLedger::new());
        let mcp_registration_writes = Arc::new(Semaphore::new(1));
        let reports = Arc::new(report::ReportInboxes::new(Arc::clone(&registry)));
        let ledger = Arc::new(plan::PlanRuntime::disabled());
        let notice_agents = notice_queue::NoticeAgents::install(&registry, Arc::clone(&reports));

        Self {
            registry,
            endpoint: endpoint.into(),
            config,
            rate_bucket,
            next_conn_id: AtomicU64::new(1),
            broker,
            policy,
            open_handoffs: Arc::new(AtomicUsize::new(0)),
            shutdown_tx,
            shutdown_rx,
            accepting: None,
            chat,
            ledger,
            attachments: Arc::new(attachment::AttachmentRuntime::disabled()),
            role_and_profile_reads,
            role_files_write: tokio::sync::Mutex::new(()),
            window_text_reads,
            model_choices_listing,
            mcp_registration_row_reads,
            mcp_launch_listings,
            mcp_registration_changes,
            mcp_change_ledger,
            mcp_registration_writes,
            hook_profile_reads,
            lineage,
            reports,
            health_checks: Semaphore::new(1),
            palette_store: store_gate::StoreGate::disabled(),
            _notice_agents: notice_agents,
            relay_sessions: Arc::default(),
        }
    }

    /// [`IpcServer::new`]'s counterpart for the plan ledger: serves the plan
    /// tools through `ledger` instead of `unsupported`, with chat left
    /// disabled the way `new` leaves it. `Harness::start_with_ledger` is
    /// this entry point's test-side counterpart.
    pub fn new_with_ledger(
        registry: Arc<WindowRegistry>,
        endpoint: impl Into<String>,
        config: DaemonConfig,
        ledger: Arc<plan::PlanRuntime>,
    ) -> Self {
        Self::new(registry, endpoint, config).with_ledger(ledger)
    }

    /// Swaps in an already-built plan ledger runtime, replacing the disabled
    /// one every constructor above starts with. `ledger` is built by the
    /// caller (`main.rs`) the same way `chat` is built by
    /// [`IpcServer::new_with_chat`]'s caller, so opening its store -- a
    /// blocking operation -- never happens on this method's own path. The
    /// production entry point chains this onto [`IpcServer::new_with_chat`]
    /// so a daemon boot serves both chat and the plan ledger together.
    #[must_use]
    pub fn with_ledger(mut self, ledger: Arc<plan::PlanRuntime>) -> Self {
        self.ledger = ledger;
        self
    }

    /// Serves the attachment tools through `attachments`, built by the caller
    /// the way a plan ledger is, instead of `unsupported`.
    #[must_use]
    pub fn with_attachments(mut self, attachments: Arc<attachment::AttachmentRuntime>) -> Self {
        self.attachments = attachments;
        self
    }

    /// Turns `accepting` `true` once the server is about to accept its first
    /// connection: what the windows a previous daemon left wait for, since
    /// their holders let in only a daemon they can reach.
    #[must_use]
    pub fn with_accepting(mut self, accepting: watch::Sender<bool>) -> Self {
        self.accepting = Some(accepting);
        self
    }

    /// Answers for what the store kept for the windows taken back as the
    /// daemon starts: each window's report inbox queues its reports, and the
    /// chat posts in each window's inbox have their deliveries settled once
    /// taken, as each entry of the window is built (a placeholder made whole
    /// later included). Called once, before the server accepts connections.
    pub async fn restore_kept_parcels(&self) {
        self.reports
            .keep_unbound(crate::recovery::kept_reports(&self.registry).await);
        let reports = Arc::clone(&self.reports);
        self.registry
            .add_kept_parcels_hook(Arc::new(move |entry| reports.bind_taken_back(entry)));
        chat::settle_kept_deliveries(&self.registry, &self.chat, &self.broker);
    }

    /// Saves every `set_default_palettes` to `store` from now on. `store` is
    /// opened by the caller (`main.rs`) on a blocking thread, which also
    /// hands what it held to [`WindowRegistry::set_default_palettes`].
    #[must_use]
    pub fn with_palette_store(mut self, store: PaletteStore) -> Self {
        self.palette_store = store_gate::StoreGate::opened(store);
        self
    }

    /// Claims the endpoint and runs the accept loop on it. Each accepted
    /// connection is handled on its own spawned task. Returns `Ok(())` once a
    /// `shutdown` message has been processed on any connection.
    ///
    /// The endpoint is protected for the current user, so the current user
    /// is also the owner every peer must match.
    ///
    /// The production entry point is [`IpcServer::run_with_listener`]: it
    /// serves an endpoint the caller already claimed, which is what keeps a
    /// losing multi-instance race from orphaning a child process.
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::SecurityInitFailed`] when the current user's
    /// identifier or the endpoint protection cannot be resolved (the daemon
    /// never serves an unprotected endpoint) and
    /// [`IpcError::EndpointBindFailed`] when the endpoint name is already taken.
    pub async fn run(self: Arc<Self>) -> Result<(), IpcError> {
        let ipc = PlatformIpc::default();
        let owner = ipc
            .current_user_id()
            .map_err(IpcError::SecurityInitFailed)?;
        // The protection is built before the endpoint exists and consumed by
        // `bind`, so the endpoint is never reachable unprotected.
        let security = ipc
            .endpoint_security()
            .map_err(IpcError::SecurityInitFailed)?;
        let listener = ipc
            .bind(&self.endpoint, security)
            .await
            .map_err(IpcError::EndpointBindFailed)?;
        self.run_with_listener(listener, owner).await
    }

    /// Runs the accept loop on an endpoint the caller already claimed.
    ///
    /// This is the main entry point for the daemon: the endpoint is claimed
    /// before any window can be opened, ensuring that a losing
    /// multi-instance race never orphans a child process.
    ///
    /// # Arguments
    ///
    /// * `listener` - The bound endpoint, obtained from `IpcTransport::bind`
    /// * `owner` - The user identifier the endpoint belongs to; a peer whose
    ///   identifier differs, or cannot be determined, is disconnected before
    ///   any frame is read
    ///
    /// # Errors
    ///
    /// Returns [`IpcError::EndpointBindFailed`] when the listener can no longer
    /// produce connections.
    pub async fn run_with_listener(
        self: Arc<Self>,
        mut listener: Listener,
        owner: String,
    ) -> Result<(), IpcError> {
        let ipc = PlatformIpc::default();
        let mut shutdown_rx = self.shutdown_rx.clone();
        let owner: Arc<str> = owner.into();
        // Started here, where a runtime exists and no approver can have
        // connected yet.
        chat::spawn_participation_watch(
            Arc::clone(&self.chat),
            Arc::clone(&self.registry),
            Arc::clone(&self.broker),
            self.shutdown_rx.clone(),
        );
        // Held until the server stops serving, which ends the watch.
        let _child_watch = child_watch::ChildWatch::install(
            &self.registry,
            Arc::clone(&self.reports),
            Arc::clone(&self.ledger),
        );
        if let Some(accepting) = &self.accepting {
            accepting.send_replace(true);
        }

        #[cfg(unix)]
        let mut look = tokio::time::interval(ENDPOINT_LOOK_INTERVAL);
        #[cfg(unix)]
        let mut is_loss_logged = false;
        #[cfg(unix)]
        let mut is_return_logged = false;

        loop {
            if *shutdown_rx.borrow() {
                return Ok(());
            }

            #[cfg(unix)]
            let look_due = async { look.tick().await };
            #[cfg(not(unix))]
            let look_due = std::future::pending::<()>();

            tokio::select! {
                // Cancel-safe: losing this branch to the shutdown one leaves
                // the pending instance on the listener.
                accepted = ipc.accept(&mut listener) => {
                    match accepted {
                        Ok(connection) => {
                            #[cfg(feature = "fault-injection")]
                            if self.config().faults.accept_fails() {
                                drop(connection);
                                return Err(IpcError::EndpointBindFailed(OsError::Io(
                                    std::io::Error::other("simulated accept failure"),
                                )));
                            }
                            let server = self.clone();
                            let owner = Arc::clone(&owner);
                            tokio::spawn(async move {
                                server.handle_connection(connection, &owner).await;
                            });
                        }
                        // `IpcTransport::accept` only returns `Err` for a
                        // fatal instance-*creation* failure; a listener
                        // that cannot serve must fail loud, not spin.
                        Err(err) => return Err(IpcError::EndpointBindFailed(err)),
                    }
                }
                _ = look_due => {
                    #[cfg(unix)]
                    match listener.put_back().await {
                        Ok(false) => is_loss_logged = false,
                        Ok(true) => {
                            is_loss_logged = false;
                            // Once: a program that keeps removing them would fill the log.
                            if !std::mem::replace(&mut is_return_logged, true) {
                                tracing::warn!(
                                    "the endpoint's files were removed by another program and \
                                     were put back"
                                );
                            }
                        }
                        Err(error) if !is_loss_logged => {
                            is_loss_logged = true;
                            tracing::warn!(
                                "the endpoint's files were removed or replaced and cannot be put \
                                 back yet, so clients may not reach this daemon: {error}"
                            );
                        }
                        Err(_) => {}
                    }
                }
                _ = shutdown_rx.changed() => {
                    return Ok(());
                }
            }
        }
    }

    /// Peer verification: the peer's user identifier must match `owner`.
    /// Fails closed, including for a peer whose identifier cannot be
    /// determined.
    fn verify_peer(connection: &Connection, owner: &str) -> bool {
        let peer = PlatformIpc::default().peer_id(connection);
        yagura_os::is_authorized_peer(peer.as_deref(), owner)
    }

    /// Drives a single accepted connection: verifies its peer, then serves it
    /// as a relay session when its first frame is a `relay_hello`, and as an
    /// IPC connection otherwise.
    async fn handle_connection(self: Arc<Self>, connection: Connection, owner: &str) {
        if !Self::verify_peer(&connection, owner) {
            tracing::warn!("rejecting ipc connection: peer verification failed");
            return;
        }
        // Captured once, before the stream is handed on, and canonicalized here
        // so no later frame has to: a few reads that do not wait, on the task
        // that already ran `verify_peer`'s synchronous OS calls, are too short
        // to be worth a `spawn_blocking` hop.
        let captured = PlatformIpc::default().capture_peer(&connection);
        let verified = VerifiedPeer {
            process: captured.as_ref().map(|peer| PeerProcess {
                pid: peer.pid,
                start: peer.start.clone(),
                executable: peer.executable.clone(),
            }),
        };
        let peer_executable = captured.and_then(|peer| peer.executable.canonicalize().ok());

        let mut connection = connection;
        let mut read_buf: Vec<u8> = Vec::new();
        let mut recv_chunk = [0u8; 8192];
        loop {
            match frame_decode(&read_buf) {
                Ok(Some((body, _))) => {
                    if crate::mcp::relay_session::is_relay_hello(body) {
                        crate::mcp::relay_session::serve(self, verified, connection, read_buf)
                            .await;
                        return;
                    }
                    break;
                }
                // The connection body answers an oversized frame itself.
                Err(FrameError::TooLarge) => break,
                Ok(None) => match connection.read(&mut recv_chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => read_buf.extend_from_slice(&recv_chunk[..n]),
                },
            }
        }

        let state = ConnectionState::new(
            self.next_conn_id.fetch_add(1, Ordering::Relaxed),
            &verified,
            peer_executable,
        );
        self.serve_connection(connection, state, read_buf).await;
    }

    /// A new caller for a relay session, numbered apart from every connection
    /// and every other caller.
    pub(crate) fn new_caller(&self) -> Caller {
        Caller::new(self.next_conn_id.fetch_add(1, Ordering::Relaxed))
    }

    /// Opens a connection of a relay session's own into the connection body
    /// for the session's `caller`, acting as the window the caller identified
    /// as, and returns its client end. Dropping that end is the connection's
    /// end, as a client closing its IPC connection is. A `report_receipt` is
    /// where its `wait_for_report` hands what it takes. `verified` is the
    /// relay connection's, whose peer the connection speaks for.
    pub(crate) fn open_internal_connection(
        self: &Arc<Self>,
        caller: &Caller,
        verified: &VerifiedPeer,
        report_receipt: Option<report::ReportReceipt>,
    ) -> DuplexStream {
        let (client, body) = tokio::io::duplex(INTERNAL_CONNECTION_BUFFER);
        let state = ConnectionState::internal(
            self.next_conn_id.fetch_add(1, Ordering::Relaxed),
            caller.clone(),
            verified,
            report_receipt,
        );
        let server = Arc::clone(self);
        tokio::spawn(async move {
            server.serve_connection(body, state, Vec::new()).await;
        });
        client
    }

    /// The relay sessions open on this server.
    pub(crate) fn relay_sessions(&self) -> &Arc<crate::mcp::relay_session::SessionCounts> {
        &self.relay_sessions
    }

    /// The configuration this server runs with.
    pub(crate) fn config(&self) -> &DaemonConfig {
        &self.config
    }

    /// The connection body: serves one connection whose peer is already
    /// verified until it disconnects, is superseded, sends `shutdown`, or sends
    /// a frame that mandates disconnection per the malformed-frame rules.
    /// `read_buf` holds what was read from it before.
    async fn serve_connection<S>(
        self: Arc<Self>,
        stream: S,
        mut state: ConnectionState,
        mut read_buf: Vec<u8>,
    ) where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        // Splitting the connection lets the write side block independently of
        // the read side: everything sent goes through the queue `write_loop`
        // drains, so a client that stops reading cannot stall the reader.
        let (mut reader, writer) = tokio::io::split(stream);
        let (tx, rx) = mpsc::channel::<Vec<u8>>(OUTBOUND_QUEUE_CAPACITY);
        // Shared with every request's answering side and with the approval
        // ledger, which is why it is reference-counted.
        let connection = Arc::new(ConnectionOutbound::new(tx));
        // Detached: once this function closes the connection, the writer task
        // flushes what is still queued (e.g. the `superseded` error) and
        // releases the connection, even while a clone of `connection` lives on.
        tokio::spawn(write_loop(writer, rx, connection.closing()));

        let mut recv_chunk = [0u8; 8192];

        'conn: loop {
            if connection.is_broken() {
                break 'conn;
            }

            // The frames read so far, before reading on: the first may have
            // been read before this body ran.
            loop {
                match frame_decode(&read_buf) {
                    Ok(Some((body, consumed))) => {
                        let body_owned = body.to_vec();
                        read_buf.drain(..consumed);
                        let outcome = handle_while_reading(
                            self.handle_frame(&connection, &body_owned, &mut state),
                            &mut reader,
                            &mut read_buf,
                            &mut recv_chunk,
                            &connection,
                        )
                        .await;
                        match outcome {
                            FrameOutcome::Continue => {}
                            FrameOutcome::Disconnect => break 'conn,
                            FrameOutcome::Shutdown => {
                                // Every window's child process tree must be
                                // terminated before exiting.
                                self.registry.terminate_all().await;
                                let _ = self.shutdown_tx.send(true);
                                break 'conn;
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(FrameError::TooLarge) => {
                        connection.push(DaemonPush::ConnectionError {
                            code: ConnectionErrorCode::FrameTooLarge,
                            message: "frame body exceeds maximum size".to_owned(),
                        });
                        break 'conn;
                    }
                }
            }

            tokio::select! {
                // Brings the loop round to the broken check above.
                () = state.frames_failed.notified() => {}

                status = recv_status(&mut state.status_rx) => {
                    match status {
                        Ok(report) => {
                            // The attachment defines which window a status change belongs to; a
                            // change delivered after it moved on is dropped, not mislabelled.
                            let Some(entry) = state.attached_entry() else {
                                continue;
                            };
                            let msg = entry.status_changed(report);
                            // A status change dropped by back pressure is
                            // handled like a skipped one below: the next change
                            // republishes the current status.
                            if let StreamSend::Closed = connection.stream(msg) {
                                break 'conn;
                            }
                        }
                        // A skipped intermediate status is not worth a
                        // recovery protocol: the next change (or the attach of
                        // a fresh connection) republishes the current one.
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => {
                            state.status_rx = None;
                        }
                    }
                }

                () = recv_kick(&mut state.kick_rx) => {
                    connection.push(DaemonPush::ConnectionError {
                        code: ConnectionErrorCode::Superseded,
                        message: "another connection has attached to this window".to_owned(),
                    });
                    break 'conn;
                }

                read_result = reader.read(&mut recv_chunk) => {
                    match read_result {
                        Ok(0) | Err(_) => break 'conn,
                        Ok(n) => read_buf.extend_from_slice(&recv_chunk[..n]),
                    }
                }
            }
        }

        connection.close();

        // A waiter whose connection is gone has nowhere to deliver its answer,
        // so no pending wait may outlive this point. An approval task is the
        // opposite: it is never aborted, because the ledger entry it owns has
        // to be withdrawn (which it does itself, once told the connection is
        // gone) rather than leaked into the approvers' queues forever.
        state.closed.close();
        state.abort_waiters();
        self.broker.unregister_approver(state.conn_id);

        // Clear the slot only while this connection still holds it: a superseded
        // connection sees a *newer* generation, which `clear_attach_if` leaves
        // untouched.
        if let Some(attachment) = state.attachment.take() {
            attachment
                .entry
                .clear_attach_if(attachment.generation)
                .await;
        }
    }

    /// Decodes and dispatches one complete frame body, answering it through
    /// a side made for it that returns its `correlation_id`.
    async fn handle_frame(
        self: &Arc<Self>,
        connection: &Arc<ConnectionOutbound>,
        body: &[u8],
        state: &mut ConnectionState,
    ) -> FrameOutcome {
        let decoded = decode_correlated_client_message(body);
        let correlation_id = match &decoded {
            Ok((correlation_id, _)) => *correlation_id,
            // Read apart from the variant, so a frame that does not decode is
            // still answered by name. A value that is no u64 reads as none.
            Err(_) => read_frame_label(body).correlation_id,
        };
        let outbound = &connection.answer_for(correlation_id);
        match decoded.map(|(_, message)| message) {
            Err(MessageError::InvalidJson) => {
                outbound.reply(&error_msg(
                    "invalid_json",
                    "invalid json or missing required field",
                ));
                FrameOutcome::Disconnect
            }
            // Unknown type and direction-violating type are indistinguishable
            // once decoded (both fail `ClientMessage` deserialization) and
            // share the same continue-the-connection handling.
            Err(MessageError::UnknownType) => {
                outbound.reply(&error_msg("unknown_type", "unknown message type"));
                FrameOutcome::Continue
            }
            Ok(ClientMessage::AttachView { window_id, size }) => {
                self.handle_attach_view(outbound, state, &window_id, size)
                    .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::FrameAck { seq }) => {
                state.note_view(ViewNote::Ack(seq));
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetPalette(palette)) => {
                if let Some(entry) = attached_or_refuse(outbound, state) {
                    entry.session().set_palette(palette);
                }
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetDefaultPalettes(palettes)) => {
                self.handle_set_default_palettes(outbound, palettes).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetVisible { visible }) => {
                state.note_view(ViewNote::Visible(visible));
                FrameOutcome::Continue
            }
            Ok(ClientMessage::CopySelection) => {
                if let Some(entry) = attached_or_refuse(outbound, state) {
                    let text = entry.session().selected_text().await;
                    outbound.reply(&DaemonMessage::SelectionText { text });
                }
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ClearSelection) => {
                if let Some(entry) = attached_or_refuse(outbound, state) {
                    entry.session().view_op(HolderViewOp::ClearSelection);
                }
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ScrollView { lines }) => {
                if let Some(entry) = attached_or_refuse(outbound, state) {
                    entry.session().view_op(HolderViewOp::Scroll { lines });
                }
                FrameOutcome::Continue
            }
            Ok(ClientMessage::Ping) => {
                // Awaited here, not spawned, so the Pong keeps its place after
                // the replies before it and after the frames for the output the
                // holder read before it. Unbounded: a holder that withholds
                // its answer withholds the Pong, which is the liveness answer.
                if let Some(entry) = state.attached_entry() {
                    let _ = entry.session().settled().await;
                }
                outbound.reply(&DaemonMessage::Pong);
                FrameOutcome::Continue
            }
            Ok(ClientMessage::Shutdown) => FrameOutcome::Shutdown,
            Ok(
                msg @ (ClientMessage::Key(_)
                | ClientMessage::Text { .. }
                | ClientMessage::Paste { .. }
                | ClientMessage::Pointer(_)
                | ClientMessage::Wheel(_)
                | ClientMessage::Focus { .. }),
            ) => {
                self.handle_structured_input(outbound, state, &msg).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::Resize { cols, rows }) => {
                self.handle_resize(outbound, state, cols, rows).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::StatusEvent {
                source,
                status,
                window_id,
                token,
            }) => {
                self.handle_status_event(
                    outbound,
                    state.peer.as_ref(),
                    &token,
                    &source,
                    status,
                    window_id.as_deref(),
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::OpenWindow {
                command,
                cwd,
                name,
                vendor,
                detection,
                on_name_taken,
            }) => {
                let request = OpenWindowRequest {
                    command,
                    cwd: cwd.map(|cwd| RequestedCwd::from_caller(PathBuf::from(cwd))),
                    name,
                    on_name_taken,
                    vendor,
                    detection,
                };
                self.handle_open_window(outbound, state, request).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListWindows) => {
                outbound.reply(&DaemonMessage::WindowList {
                    windows: self.registry.list(),
                });
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListDetections) => {
                let listing = DetectionLayers::from_config(&self.config).list();
                outbound.reply(&DaemonMessage::DetectionList {
                    names: listing.names,
                    bundled_names: listing.bundled_names,
                    directory_names: listing.directory_names,
                    warning: listing.warning,
                });
                FrameOutcome::Continue
            }
            Ok(ClientMessage::GetWindowStatus { window_id }) => {
                self.handle_get_window_status(outbound, state, &window_id)
                    .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SendText { window_id, text }) => {
                self.handle_send_text(outbound, state, &window_id, &text);
                FrameOutcome::Continue
            }
            Ok(ClientMessage::WithdrawMessage { id }) => {
                // Not gated: it only takes out what the caller itself put in,
                // and writes nothing to any window.
                let asker = sender_of(&self.registry, state);
                outbound.reply(&DaemonMessage::MessageWithdrawn {
                    outcome: self.registry.withdraw_sent(&id, &asker),
                    id,
                });
                FrameOutcome::Continue
            }
            Ok(ClientMessage::InterruptWindow { window_id }) => {
                self.handle_interrupt_window(outbound, state, &window_id)
                    .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::CloseWindow { window_id, force }) => {
                self.handle_close_window(outbound, state, &window_id, force)
                    .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::WaitForStatus {
                window_id,
                target_status,
                timeout_sec,
            }) => {
                self.handle_wait_for_status(
                    outbound,
                    state,
                    &window_id,
                    target_status,
                    timeout_sec,
                );
                FrameOutcome::Continue
            }
            Ok(ClientMessage::RenameWindow { window_id, name }) => {
                self.handle_rename_window(outbound, state, &window_id, &name)
                    .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ReadOutput { window_id, lines }) => {
                self.handle_read_output(outbound, &window_id, lines).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListRestoreCandidates) => {
                self.handle_list_restore_candidates(outbound).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::UpdateWindowLayout {
                window_id,
                layout_json,
            }) => {
                self.handle_update_window_layout(outbound, &window_id, layout_json);
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListProfiles) => {
                self.handle_list_profiles(outbound).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::OpenWindowFromProfile {
                profile,
                role,
                cwd,
                name,
                model,
                effort,
                on_name_taken,
            }) => {
                self.handle_open_window_from_profile(
                    outbound,
                    state,
                    profile,
                    role,
                    cwd,
                    name,
                    on_name_taken,
                    crate::profile::LaunchOptionValues { model, effort },
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::GetTranscriptPlace { window_id, profile }) => {
                self.handle_get_transcript_place(outbound, state, window_id, profile);
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ContinueWindow {
                window_id,
                profile,
                cwd,
                request,
                seen,
            }) => {
                self.handle_continue_window(
                    outbound,
                    state,
                    continue_window::ContinueRequest {
                        window_id,
                        profile,
                        cwd,
                        request,
                        seen,
                    },
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::Identify {
                window_id,
                token,
                declaration,
            }) => {
                self.handle_identify(outbound, state, &window_id, &token, declaration.as_ref())
                    .await
            }
            Ok(ClientMessage::RegisterApprover) => {
                self.handle_register_approver(outbound, state);
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SendHandoff {
                window_id,
                profile,
                cwd,
                name,
                model,
                effort,
                reference,
                note,
                attachment_id,
            }) => {
                self.handle_send_handoff(
                    outbound,
                    state,
                    HandoffRequest {
                        window_id,
                        profile,
                        cwd,
                        name,
                        model,
                        effort,
                        reference,
                        note,
                        attachment_id,
                    },
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ApprovalDecision {
                request_id,
                approved,
            }) => {
                self.handle_approval_decision(outbound, state, &request_id, approved);
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SendChat { room_id, body }) => {
                chat::handle_send_chat(
                    &self.chat,
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.policy,
                    outbound,
                    state,
                    room_id,
                    body,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::BroadcastChat { room_id, body }) => {
                chat::handle_broadcast_chat(
                    &self.chat,
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.policy,
                    outbound,
                    state,
                    room_id,
                    body,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ReadChat {
                room_id,
                after_seq,
                limit,
            }) => {
                chat::handle_read_chat(
                    &self.chat,
                    &self.registry,
                    outbound,
                    state,
                    room_id,
                    after_seq,
                    limit,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListChatRooms) => {
                chat::handle_list_chat_rooms(&self.chat, &self.registry, outbound, state).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ClearChatRoom { room_id }) => {
                chat::handle_clear_chat_room(
                    &self.chat,
                    &self.registry,
                    &self.broker,
                    outbound,
                    state,
                    room_id,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::DeleteChatRoom { room_id }) => {
                chat::handle_delete_chat_room(
                    &self.chat,
                    &self.registry,
                    &self.broker,
                    outbound,
                    state,
                    room_id,
                )
                .await;
                FrameOutcome::Continue
            }
            // Answered on every connection without a permission check: a
            // caller has to learn which wire this daemon speaks before it can
            // know which requests are worth making, so gating the answer
            // would deny it exactly where it is needed most. The revision is
            // a property of the build, not of the caller's rights. The boot
            // names this daemon start only, no window or user data.
            Ok(ClientMessage::GetProtocolRevision) => {
                outbound.reply(&DaemonMessage::ProtocolRevision {
                    revision: PROTOCOL_REVISION,
                    boot: self.config.status_boot,
                });
                FrameOutcome::Continue
            }
            // Answered on every connection without a permission check: the
            // answer names no window, path or user data, and a client has to
            // learn why the daemon cannot open windows before it has any.
            Ok(ClientMessage::GetDaemonHealth) => {
                let conpty_fault = match self.health_checks.acquire().await {
                    Ok(_permit) => tokio::task::spawn_blocking({
                        let holder_exe = self.config.holder_exe.clone();
                        move || health::conpty_fault_now(holder_exe.as_deref())
                    })
                    .await
                    .unwrap_or_else(|err| {
                        Some(format!("the pseudoconsole check did not finish: {err}"))
                    }),
                    Err(_) => None,
                };
                outbound.reply(&DaemonMessage::DaemonHealth {
                    problems: health::daemon_problems(conpty_fault.as_deref()),
                });
                FrameOutcome::Continue
            }
            Ok(ClientMessage::DoorRead {
                window_id,
                token,
                door,
            }) => {
                self.handle_door_read(outbound, state, (&window_id, &token), door)
                    .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::DeliverPrinted) => {
                inbox::handle_printed(&state.held_read).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::BuildLaunchOverlay {
                window_id,
                token,
                env,
                files,
            }) => {
                self.handle_build_launch_overlay(
                    outbound,
                    state.peer.as_ref(),
                    (&window_id, &token),
                    crate::launch_overlay::OverlayFacts { env, files },
                )
                .await;
                FrameOutcome::Continue
            }
            // The reads of a door that predates `door_read` take
            // nothing: it prints after it took, so what it took would be lost.
            Ok(
                ClientMessage::DeliverContext {
                    window_id, token, ..
                }
                | ClientMessage::DeliverTake {
                    window_id, token, ..
                }
                | ClientMessage::DeliverWait {
                    window_id, token, ..
                },
            ) => {
                if self
                    .authenticate_window(
                        outbound,
                        HookDoor::new("deliver"),
                        state.peer.as_ref(),
                        &token,
                        Some(&window_id),
                    )
                    .await
                    .is_some()
                {
                    inbox::handle_older_read(outbound);
                }
                FrameOutcome::Continue
            }
            Ok(ClientMessage::DeliverDone) => {
                inbox::handle_older_done(outbound);
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ReportSession {
                window_id,
                token,
                session,
            }) => {
                if let Some(entry) = self
                    .authenticate_window(
                        outbound,
                        HookDoor::new("report_session"),
                        state.peer.as_ref(),
                        &token,
                        Some(&window_id),
                    )
                    .await
                {
                    inbox::handle_report_session(&entry, outbound, &session);
                }
                FrameOutcome::Continue
            }
            Ok(ClientMessage::RunHook {
                window_id,
                token,
                profile,
                name,
                input,
                ..
            }) => {
                let request = hook::HookRequest {
                    window_id: &window_id,
                    token: &token,
                    profile_id: &profile,
                    name: &name,
                    input,
                    reads_text: false,
                    reads_path: false,
                    peer: state.peer.as_ref(),
                };
                self.handle_run_hook(outbound, request, hook::HookRead::Older)
                    .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::CreatePlan {
                title,
                tasks,
                ticket_ref,
            }) => {
                plan::handle_create_plan(
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.policy,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    title,
                    tasks,
                    ticket_ref,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::UpdatePlan {
                plan_id,
                title,
                tasks,
            }) => {
                plan::handle_update_plan(
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    plan_id,
                    title,
                    tasks,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::GetPlan { plan_id }) => {
                plan::handle_get_plan(
                    &self.ledger,
                    &self.registry,
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    plan_id,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListPlans) => {
                plan::handle_list_plans(&self.ledger, outbound, state).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::DeletePlan { plan_id }) => {
                plan::handle_delete_plan(
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    outbound,
                    state,
                    plan_id,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListRoles) => {
                plan::handle_list_roles(
                    &self.config,
                    &self.role_and_profile_reads,
                    &self.role_files_write,
                    outbound,
                    state,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::GetRole { name }) => {
                self.handle_get_role(outbound, state.origin(), name).await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SaveRolePrompt {
                name,
                text,
                seen_text,
            }) => {
                plan::handle_save_role_prompt(
                    &self.config,
                    &self.role_and_profile_reads,
                    &self.role_files_write,
                    outbound,
                    state,
                    plan::RolePromptWrite {
                        name,
                        text,
                        seen_text,
                    },
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SaveRoles {
                roles,
                default_role,
                carry_prompts,
            }) => {
                plan::handle_save_roles(
                    &self.config,
                    &self.role_and_profile_reads,
                    &self.role_files_write,
                    outbound,
                    state,
                    plan::SaveRolesRequest {
                        roles,
                        default_role,
                        carry_prompts,
                    },
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetTaskAssignment {
                plan_id,
                task_id,
                assignment,
            }) => {
                plan::handle_set_task_assignment(
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    plan_id,
                    task_id,
                    assignment,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ClearTaskAssignment { plan_id, task_id }) => {
                plan::handle_clear_task_assignment(
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    plan_id,
                    task_id,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetPlanOwner { plan_id, window_id }) => {
                plan::handle_set_plan_owner(
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    plan_id,
                    window_id,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::OpenTaskWindow {
                plan_id,
                task_id,
                name,
            }) => {
                self.handle_open_task_window(outbound, state, plan_id, task_id, name)
                    .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ApprovePlan { plan_id, version }) => {
                plan::handle_approve_plan(
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    plan_id,
                    version,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::MarkPlanSeen { plan_id, version }) => {
                plan::handle_mark_plan_seen(
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    plan_id,
                    version,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SendReport {
                outcome,
                summary,
                attachment_id,
            }) => {
                report::handle_send_report(
                    &self.reports,
                    &self.ledger,
                    &self.registry,
                    &self.broker,
                    outbound,
                    state,
                    report::ReportBody {
                        outcome,
                        summary,
                        attachment_id,
                    },
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::WriteAttachment { text, append_to }) => {
                attachment::handle_write_attachment(
                    &self.attachments,
                    outbound,
                    state.origin(),
                    text,
                    append_to,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ReadAttachment {
                attachment_id,
                offset,
                length,
            }) => {
                attachment::handle_read_attachment(
                    &self.attachments,
                    outbound,
                    state.origin(),
                    attachment_id,
                    offset,
                    length,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::DeleteAttachment { attachment_id }) => {
                attachment::handle_delete_attachment(
                    &self.attachments,
                    &self.registry,
                    outbound,
                    state.origin(),
                    attachment_id,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::WaitForReport { timeout_sec }) => {
                report::handle_wait_for_report(
                    &self.reports,
                    &self.ledger,
                    &self.config,
                    outbound,
                    state,
                    timeout_sec,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListModelChoices {
                profile,
                request_id,
            }) => {
                model::handle_list_model_choices(
                    &self.config,
                    &self.model_choices_listing,
                    outbound,
                    state,
                    profile,
                    request_id,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SaveModelAliases { profile, aliases }) => {
                model::handle_save_model_aliases(
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    profile,
                    aliases,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetProfileEnabled { profile, enabled }) => {
                profile_enabled::handle_set_profile_enabled(
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    profile,
                    enabled,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::GetProfileDetail { profile }) => {
                profile_detail::handle_get_profile_detail(
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    profile,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetProfileCommand { profile, argv }) => {
                profile_detail::handle_set_profile_command(
                    &self.config,
                    &self.role_and_profile_reads,
                    outbound,
                    state,
                    profile,
                    argv,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::GetApprovalSettings {}) => {
                approval_settings::handle_get_approval_settings(&self.policy, outbound, state);
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetAutoApprove { tool, auto_approve }) => {
                approval_settings::handle_set_auto_approve(
                    &self.config,
                    &self.policy,
                    outbound,
                    state,
                    tool,
                    auto_approve,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::SetPlanApprovalRequired { required }) => {
                approval_settings::handle_set_plan_approval_required(
                    &self.config,
                    &self.policy,
                    outbound,
                    state,
                    required,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::ListMcpRegistrations { request_id }) => {
                mcp_registration::handle_list_mcp_registrations(
                    &self.config,
                    &self.mcp_registration_gates(),
                    outbound,
                    state,
                    request_id,
                )
                .await;
                FrameOutcome::Continue
            }
            Ok(ClientMessage::RunMcpRegistration {
                profile,
                action,
                request_id,
            }) => {
                mcp_registration::handle_run_mcp_registration(
                    &self.config,
                    &self.mcp_registration_gates(),
                    outbound,
                    state,
                    mcp_registration::RunRequest {
                        profile,
                        action,
                        request_id,
                    },
                )
                .await;
                FrameOutcome::Continue
            }
        }
    }

    /// Answers `list_restore_candidates` from the window table's `lost` rows:
    /// the windows whose holder ended without their being closed. A window
    /// taken back, or open now, has no `lost` row, so it is never one.
    ///
    /// The store is read through a read-only connection; then the rows the
    /// answer carries, and the rows that could not be carried, are marked as
    /// offered, before the answer is sent, so a start after this one removes
    /// them. The rows left out of the answer by the read's bound or the reply
    /// budget are not marked: they were not offered.
    ///
    /// Persistence being disabled (no resolved path, or no window table
    /// because the store could not be opened) is a normal, empty answer rather
    /// than an error: a first run has nothing to restore, there is nothing
    /// for the client to do about it, and a candidate that could not be marked
    /// would be offered for good.
    async fn handle_list_restore_candidates(&self, outbound: &Outbound) {
        let (Some(db_path), Some(table)) = (
            self.config.store_db_path_resolved.clone(),
            self.registry.window_table(),
        ) else {
            outbound.reply(&DaemonMessage::RestoreCandidateList {
                windows: Vec::new(),
                taken_at_epoch_s: None,
            });
            return;
        };

        // SQLite is blocking, and a large store makes this read long enough
        // to matter, so it runs off the async worker; otherwise one restore
        // read would stall every other connection this runtime serves.
        let read = tokio::task::spawn_blocking(move || read_lost_windows(&db_path)).await;

        let message = match read {
            Ok(Ok(LostWindows {
                windows,
                unreturnable,
            })) => {
                let budgeted = within_reply_budget(
                    windows
                        .into_iter()
                        .map(|row| (row.opened_seq, to_restore_candidate(row)))
                        .collect(),
                );
                let marks = budgeted
                    .kept
                    .iter()
                    .map(|(opened_seq, _)| *opened_seq)
                    .chain(budgeted.unreturnable)
                    .chain(unreturnable)
                    .collect();
                table.mark_offered(marks).await;
                DaemonMessage::RestoreCandidateList {
                    windows: budgeted
                        .kept
                        .into_iter()
                        .map(|(_, candidate)| candidate)
                        .collect(),
                    // A lost row records no time.
                    taken_at_epoch_s: None,
                }
            }
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "failed to read the restore candidates");
                error_msg("internal", RESTORE_READ_FAILED_MESSAGE)
            }
            // The blocking task panicked or was cancelled. Nothing was read,
            // so the client is told the same thing as for a read failure.
            Err(err) => {
                tracing::warn!(error = %err, "the restore-candidate read task did not complete");
                error_msg("internal", RESTORE_READ_FAILED_MESSAGE)
            }
        };
        outbound.reply(&message);
    }

    /// Stores a window's presentation layout.
    ///
    /// Decision order matches the other window-scoped handlers: existence
    /// first, then the argument check. The layout is opaque here -- only its
    /// size is checked, since a value the daemon never interprets has no
    /// other property this layer could judge, and its schema belongs to the
    /// client that wrote it.
    ///
    /// No approval or attach gate applies: this changes nothing about the
    /// child process, and requiring an attachment would make the layout of
    /// every non-focused window unsavable.
    fn handle_update_window_layout(
        &self,
        outbound: &Outbound,
        window_id: &str,
        layout_json: String,
    ) {
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        // Rejected rather than truncated: a half-stored layout would restore
        // the window to a position nobody put it in.
        if layout_json.len() > store::MAX_LAYOUT_JSON_BYTES {
            outbound.reply(&error_msg(
                "invalid_argument",
                "layout_json exceeds the maximum allowed size",
            ));
            return;
        }
        self.registry.set_window_layout(&entry, layout_json);
        outbound.reply(&DaemonMessage::WindowLayoutUpdated {
            window_id: entry.window_id().to_string(),
        });
    }

    /// Takes the palettes windows opened from now on answer color queries
    /// with, then saves whatever the registry holds by the time the store is
    /// free: the save that runs last writes the latest palettes, whichever
    /// connection sent them.
    async fn handle_set_default_palettes(
        &self,
        outbound: &Arc<Outbound>,
        palettes: yagura_protocol::DefaultPalettes,
    ) {
        let palettes = match palette_store::accept_default_palettes(palettes) {
            Ok(palettes) => palettes,
            Err(err) => {
                outbound.reply(&error_msg("invalid_argument", &err.to_string()));
                return;
            }
        };
        if !self.registry.set_default_palettes(palettes) || !self.palette_store.is_enabled() {
            return;
        }
        let registry = Arc::clone(&self.registry);
        let saved = self
            .palette_store
            .with_store(move |store| store.save(&registry.default_palettes()))
            .await;
        match saved {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!("failed to save the default palettes: {err}"),
            Err(_) => {
                tracing::warn!("failed to save the default palettes: the store task did not finish")
            }
        }
    }

    /// Registers this connection as the (new) attach holder of `window_id`,
    /// superseding any previous holder, resizes the window to `size` when
    /// one is given and differs, and replies with `Attached`, a frame of every
    /// row (whatever was unacknowledged or held before) and one
    /// `StatusChanged` carrying its current status.
    ///
    /// Everything that can fail (the size check, the resize) happens before
    /// the slot is taken, so a failed attach leaves
    /// this connection and the window's holder as they were. A window whose
    /// child has exited is not resized.
    ///
    /// A connection is attached to at most one window: attaching
    /// to a second window releases the first window's slot *for this
    /// connection only* and re-points both subscriptions, without the
    /// connection ever superseding itself.
    async fn handle_attach_view(
        &self,
        outbound: &Outbound,
        state: &mut ConnectionState,
        window_id: &str,
        size: Option<TerminalSize>,
    ) {
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        if let Some(size) = size
            && !yagura_protocol::window_size_within_limit(size.cols, size.rows)
        {
            outbound.reply(&size_out_of_range_msg());
            return;
        }

        // The window takes the size before the screen is read, so the screen
        // is laid out for the caller. The same size changes nothing.
        if let Some(size) = size
            && !is_exited_for_pty_write(&entry)
            && entry.session().size().await != Some((size.cols, size.rows))
        {
            // Armed before the PTY resize, as in `handle_resize`.
            entry.notify_resize_started();
            match entry.session().resize(size.cols, size.rows).await {
                Ok(()) => entry.propagate_resize(),
                // The child left in the meantime; its screen is still shown.
                Err(crate::pty::PtyError::ChildExited) => {}
                Err(_) => {
                    outbound.reply(&error_msg("internal", "failed to resize the PTY"));
                    return;
                }
            }
        }

        let (generation, kick_rx) = entry.register_attach().await;
        // Order matters: registering first means a re-attach to the *same* window
        // already replaced the slot, so this release is a no-op there instead of
        // dropping the attachment just made and swallows the self-directed kick.
        if let Some(previous) = state.attachment.take() {
            previous.entry.clear_attach_if(previous.generation).await;
        }
        state.kick_rx = Some(kick_rx);
        state.attachment = Some(Attachment {
            entry: entry.clone(),
            generation,
        });
        let session = entry.session();

        // The session's own exit, not the published status: `child_exited`
        // and the code come from the same read.
        let exit = session.exit_status();
        let msg = DaemonMessage::Attached {
            child_exited: exit.is_some(),
            exit_code: exit.and_then(|exit| exit.code),
        };
        outbound.reply(&msg);
        session.show_view(
            generation,
            outbound
                .connection()
                .view_frames(Arc::clone(&state.frames_failed)),
        );
        // The screen the view starts from goes before the status: the holder
        // sends the attach's first frame before it settles, and the link hands
        // it on before the answer.
        let _ = session.settled().await;

        // The current status follows as a separate `StatusChanged`, since
        // `Attached` carries none. Subscribing before reading the current value
        // re-delivers a racing change rather than losing it.
        state.status_rx = Some(entry.subscribe_reports());
        // One read of the published pair, so this snapshot's status, reason and
        // generation all describe the same transition.
        let report = entry.status_report();
        outbound.connection().push(entry.status_changed(report));
    }

    /// Opens a new window through the registry, once the approval gate lets
    /// the request through.
    ///
    /// Validation (command, `cwd`, detection name) and the resource limits
    /// live in the registry; this maps its error enum 1:1 onto the IPC error
    /// codes.
    async fn handle_open_window(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        request: OpenWindowRequest,
    ) {
        let provenance = WindowProvenance {
            opener: opener_of(state.origin()),
            ..WindowProvenance::default()
        };
        let cwd = match self.registry.check_open_request(&request) {
            Ok(cwd) => cwd,
            Err(err) => {
                outbound.reply(&window_open_error_msg(&err));
                return;
            }
        };
        let description = OpenDescription::for_command(&request.command, Some(&cwd));
        let registry = Arc::clone(&self.registry);
        let answer = Arc::clone(outbound);
        self.open_when_permitted(outbound, state, &description, move |verdict| async move {
            match verdict {
                OpenVerdict::Approved(permit) => {
                    let message =
                        match open_command_window(&registry, request, provenance, permit).await {
                            Ok(opened) => opened_message(opened),
                            Err(err) => window_open_error_msg(&err),
                        };
                    answer.reply(&message);
                }
                OpenVerdict::Refused(message) => answer.reply(&message),
            }
        })
        .await;
    }

    /// Runs a request to open a window past the open gate, then hands the
    /// verdict to `then`: straight away when the gate decides at once,
    /// otherwise from a task of its own once an approver has decided, so the
    /// connection keeps serving frames while a human is asked.
    ///
    /// The one place a request to open a window waits for an approver, so
    /// every path that does ends the wait the same way. If the requester
    /// leaves first -- its connection closes, or its CLI drops the call at
    /// the end of a turn -- the approval is withdrawn and `then` is dropped
    /// unrun, releasing whatever it holds (a handoff's slot, a plan's lock).
    /// `then` owns the answer to the requester.
    async fn open_when_permitted<F, Fut>(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        description: &OpenDescription,
        then: F,
    ) where
        F: FnOnce(OpenVerdict) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send,
    {
        let ticket = match gate_open(&self.gate_context(state), description) {
            GateOutcome::Proceed(permit) => return then(OpenVerdict::Approved(permit)).await,
            GateOutcome::Refused(message) => return then(OpenVerdict::Refused(message)).await,
            GateOutcome::Pending(ticket) => ticket,
        };
        let RequestWatch {
            left: mut closed, ..
        } = RequestWatch::new(&self.registry, outbound, state, open_withdrawn_msg);
        tokio::spawn(async move {
            let verdict = await_verdict(ticket, &mut closed).await;
            // A requester that left as the decision came in is still gone.
            let requester_left = closed.now().is_some();
            // Dropped before the open runs: a watch that outlives the wait
            // could still answer the call as withdrawn while the window opens.
            drop(closed);
            match verdict {
                Some(verdict) if !requester_left => then(verdict).await,
                _ => drop(then),
            }
        });
    }

    /// Answers `list_profiles` with every launch profile the resolved
    /// profiles directory currently holds.
    /// Routed through the same bounded, blocking-thread-dispatching read
    /// [`plan::load_role_and_profile_state_blocking`] serves the plan
    /// ledger with: `list_profiles` reads the filesystem too, so
    /// this request path gets the same admission bound `workspace_walks`
    /// gives `resolve_key_blocking`. The role table it reads alongside is
    /// unused here.
    async fn handle_list_profiles(&self, outbound: &Outbound) {
        let (_roles, listing) =
            plan::load_role_and_profile_state_blocking(&self.config, &self.role_and_profile_reads)
                .await;
        outbound.reply(&DaemonMessage::ProfileList {
            profiles: listing.profiles.into_iter().map(to_profile_info).collect(),
            warnings: listing.warnings,
        });
    }

    /// Decides everything a launch profile would open, without opening it.
    ///
    /// Decision order: the supplied launch option values are held to the
    /// launch option value rule first (pure, cheapest, and a caller mistake
    /// whatever the profile is), then `resolve_launch` rejects an unknown
    /// identifier, a path-traversal attempt, a profile with no argv for this
    /// operating system and a value for an axis the profile does not map. It
    /// does not look at the working directory it hands on, so the resolved
    /// `cwd` is held to the same rule the registry applies -- through the
    /// registry's own [`resolve_existing_dir`], never a second copy of it --
    /// before anything is spawned.
    ///
    /// # Errors
    ///
    /// Returns the answer the caller must send: `profile_not_found` when the
    /// named profile is not one `list_profiles` reports, `profile_disabled`
    /// when its `enabled` key switches it off, `profile_unavailable` when
    /// `list_profiles` reports it as not launchable, `unsupported` when a
    /// supplied launch option cannot pass this host's program
    /// ([`crate::profile::shim_limits`]), `invalid_argument` for every other
    /// rejection here, none of which depends on who is asking. A
    /// refused launch option value is reported as `"{axis}: {reason}"` so a
    /// caller supplying two values knows which one, and every refusal of a
    /// launch option names its argument when `options_from` is the caller.
    // The error is the wire message itself, which every other refusal in this
    // module also builds and hands straight to `reply`; boxing it here would
    // buy an allocation on the refusal path and nothing else.
    #[allow(clippy::result_large_err)]
    async fn plan_from_profile(
        &self,
        profile: &str,
        cwd: Option<String>,
        name: Option<String>,
        on_name_taken: OnNameTaken,
        options: crate::profile::LaunchOptionValues,
        options_from: OptionsFrom,
    ) -> Result<PlannedOpen, DaemonMessage> {
        // The profile's display name is a default, never a name the caller
        // chose, so it is numbered rather than refused when taken.
        let on_name_taken = if name.is_some() {
            on_name_taken
        } else {
            OnNameTaken::Number
        };
        for axis in crate::profile::LaunchOptionAxis::ALL {
            if let Some(value) = options.get(axis) {
                validate_launch_option_value(value).map_err(|err| {
                    let reason = format!("{}: {err}", axis.name());
                    options_from.refusal(axis, error_msg("invalid_argument", &reason))
                })?;
            }
        }
        let launch = crate::profile::resolve_launch_to_open(
            &self.config,
            profile,
            cwd.map(PathBuf::from),
            name,
            &options,
        )
        .map_err(|err| {
            let refusal = profile_launch_error_msg(&err);
            match err {
                crate::profile::ProfileLaunchError::UnsupportedLaunchOption(axis) => {
                    options_from.refusal(axis, refusal)
                }
                _ => refusal,
            }
        })?;
        for axis in crate::profile::LaunchOptionAxis::ALL {
            let limited = launch
                .limits
                .iter()
                .find(|limit| limit.capability == axis.capability());
            if let (Some(_), Some(limit)) = (options.get(axis), limited) {
                return Err(options_from.refusal(axis, limit_refusal_msg(limit)));
            }
        }
        if let Some(cwd) = launch.cwd.as_ref() {
            resolve_existing_dir(cwd.path(), cwd.origin())
                .map_err(|err| window_open_error_msg(&err))?;
        }
        // Only rendered here; any settings file it names is written by the
        // registry right before spawn, so a refused request never writes one.
        let config_dir = self.config.mcp_config_dir.as_deref();
        let mut injections = Vec::new();
        // The registered name, so the window's server and the instance's
        // registration are one entry rather than two side by side.
        let target = crate::mcp_registration::RegistrationTarget::for_instance(
            self.config.instance_id.as_deref(),
        );
        let mut mcp_absent = None;
        if let (Some(spec), Some(bridge)) = (launch.mcp.as_ref(), self.config.mcp_bridge.as_deref())
        {
            injections.extend(crate::profile::plan_mcp_injection(
                spec,
                target.server(),
                bridge,
                config_dir,
            ));
            mcp_absent = spec
                .absent
                .as_ref()
                .map(|guard| mcp_registration::AbsentRead {
                    file: guard.file().to_string(),
                    pointer: guard.pointer_for(target.server()),
                    tools: launch
                        .host_paths
                        .as_ref()
                        .and_then(crate::host_paths::HostPaths::file_tools)
                        .cloned(),
                    env: launch
                        .env
                        .iter()
                        .map(|(key, value)| (key.into(), value.into()))
                        .collect(),
                    permits: Arc::clone(&self.mcp_launch_listings),
                });
        }
        // Independent of the bridge: the hooks carry their own credentials
        // (a file or the window's environment, by the profile's mode).
        if let Some(spec) = launch.hooks.as_ref() {
            injections.extend(crate::profile::plan_hooks_injection(spec, config_dir));
        }
        let host_paths =
            launch
                .host_paths
                .clone()
                .map(|host_paths| mcp_registration::PathConversion {
                    host_paths,
                    env: launch
                        .env
                        .iter()
                        .map(|(key, value)| (key.into(), value.into()))
                        .collect(),
                    permits: Arc::clone(&self.mcp_launch_listings),
                });
        let hooks = if launch.hooks.is_some() {
            HooksRoute::Injection
        } else {
            HooksRoute::Unarranged
        };
        let credentials = credentials_mode_for(&self.config, &launch);
        // The program alone, without this launch's options: a wake command
        // runs the profile's own program for a session that already exists.
        let wakes_by_command = matches!(
            launch.delivery.as_ref().map(|delivery| &delivery.wake),
            Some(WakeMode::Command(_))
        );
        // A table that spells its server name out injects one this launch
        // cannot tell from the registrations it would turn off.
        let scanning = match (
            launch.bridge_listing.as_ref(),
            self.config
                .mcp_bridge
                .as_deref()
                .and_then(Path::file_name)
                .and_then(std::ffi::OsStr::to_str),
        ) {
            (Some(list), Some(file_name))
                if launch
                    .mcp
                    .as_ref()
                    .is_none_or(crate::profile::InjectionSpec::names_server) =>
            {
                Some((list.clone(), file_name.to_string()))
            }
            _ => None,
        };
        let base_argv = if wakes_by_command || scanning.is_some() {
            Some(crate::profile::without_door(
                crate::profile::resolve_launch(
                    &self.config,
                    profile,
                    None,
                    None,
                    &crate::profile::LaunchOptionValues::default(),
                )
                .map_err(|err| profile_launch_error_msg(&err))?
                .argv,
            ))
        } else {
            None
        };
        let wake_command = base_argv
            .clone()
            .filter(|_| wakes_by_command)
            .map(|argv| WakeCommand {
                argv,
                env: launch.env.clone().into_iter().collect(),
            });
        let bridge_scan = scanning
            .zip(base_argv)
            .map(
                |((list, bridge_file_name), launch_argv)| mcp_registration::BridgeScan {
                    list,
                    launch_argv,
                    env: launch
                        .env
                        .iter()
                        .map(|(key, value)| (key.into(), value.into()))
                        .collect(),
                    bridge_file_name,
                    keep: target.server().to_string(),
                    permits: Arc::clone(&self.mcp_launch_listings),
                },
            );
        let bridge_deny = launch
            .bridge_deny
            .filter(|deny| {
                !deny.draws_settings()
                    || deny.carries_without_hooks()
                    || launch
                        .hooks
                        .as_ref()
                        .is_some_and(crate::profile::InjectionSpec::spells_denied_bridges)
            })
            .map(|deny| mcp_registration::DenyScan {
                deny,
                keep: target.server().to_string(),
                permits: Arc::clone(&self.mcp_launch_listings),
            });
        let hooks_gate = launch
            .hooks_registration
            .filter(|registration| registration.owns_entries(self.config.host_os))
            .map(|registration| HooksGate {
                profile: profile.to_string(),
                registration,
                env: launch
                    .env
                    .iter()
                    .map(|(key, value)| (key.into(), value.into()))
                    .collect(),
                writes: Arc::clone(&self.mcp_registration_writes),
            });

        let mut planned = PlannedOpen {
            launch: LaunchIdentity {
                profile: launch.vendor.clone(),
                model: options.model,
                effort: options.effort,
            },
            request: OpenWindowRequest {
                command: launch.argv,
                cwd: launch.cwd,
                name: Some(launch.name),
                on_name_taken,
                vendor: Some(launch.vendor),
                detection: launch.detection,
            },
            extra_env: launch.env.into_iter().collect(),
            profile_injections: injections,
            host_paths,
            mcp_absent,
            injections: Vec::new(),
            hooks_gate,
            hooks,
            credentials,
            launch_args: launch.credentials.launch_args.clone(),
            launch_only: launch.launch_only,
            delivery: launch.delivery,
            wake_command,
            launch_overlay: launch.launch_overlay,
            hook_timeouts: launch.hook_timeouts,
            bridge_scan,
            bridge_deny,
            limits: launch.limits,
            takes_role: launch.takes_role,
            names_transcript: launch.names_transcript,
            handed_in: None,
            chat: Arc::clone(&self.chat),
            startup_role: None,
        };
        // Before the open is checked and described to an approver, so the
        // folder approved is the folder the window opens in.
        fill_guest_home(&self.config, &mut planned).await;
        Ok(planned)
    }

    /// Opens a new window from a launch profile, a role, or both.
    ///
    /// Decision order: the role and the launch it settles are decided first
    /// ([`IpcServer::profile_and_options_for_open`]), then the launch content
    /// ([`IpcServer::plan_from_profile`]), then the approval gate, and only
    /// then is the window actually opened ([`open_planned`]), so a refusal
    /// never leaves a child behind.
    // One argument per `OpenWindowFromProfile` field, plus the connection that asked.
    #[allow(clippy::too_many_arguments)]
    async fn handle_open_window_from_profile(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        profile: Option<String>,
        role: Option<String>,
        cwd: Option<String>,
        name: Option<String>,
        on_name_taken: OnNameTaken,
        options: crate::profile::LaunchOptionValues,
    ) {
        let options_from = if profile.is_some() {
            OptionsFrom::Caller
        } else {
            OptionsFrom::Table
        };
        let (profile, options) = match self
            .profile_and_options_for_open(state, profile, role.as_deref(), options)
            .await
        {
            Ok(settled) => settled,
            Err(message) => {
                outbound.reply(&message);
                return;
            }
        };
        let mut planned = match self
            .plan_from_profile(&profile, cwd, name, on_name_taken, options, options_from)
            .await
        {
            Ok(planned) => planned,
            Err(message) => {
                outbound.reply(&message);
                return;
            }
        };
        // Judged on the `Profile` the launch was planned from, before anyone is asked.
        if role.is_some() && !planned.takes_role {
            outbound.reply(&role_unsupported_msg());
            return;
        }
        // `profile_and_options_for_open` already checked `role` against the table.
        planned.startup_role = role.as_deref().map(RoleLead::pointer_to);
        let cwd = match self.registry.check_open_request(&planned.request) {
            Ok(cwd) => cwd,
            Err(err) => {
                outbound.reply(&window_open_error_msg(&err));
                return;
            }
        };
        let description = OpenDescription::for_profile(&profile, role.as_deref(), Some(&cwd), None);
        let provenance = WindowProvenance {
            opener: opener_of(state.origin()),
            role,
            ..WindowProvenance::default()
        };
        let registry = Arc::clone(&self.registry);
        let config = self.config.clone();
        let answer = Arc::clone(outbound);
        self.open_when_permitted(outbound, state, &description, move |verdict| async move {
            match verdict {
                OpenVerdict::Approved(permit) => {
                    let message =
                        match open_planned(&registry, &config, planned, provenance, permit).await {
                            Ok(opened) => opened_message(opened),
                            Err(err) => window_open_error_msg(&err),
                        };
                    answer.reply(&message);
                }
                OpenVerdict::Refused(message) => answer.reply(&message),
            }
        })
        .await;
    }

    /// The profile and launch options an open request settles on.
    ///
    /// Without a `role` they are the request's own. A `role` is checked
    /// before anyone is asked: a caller that cannot read a role's prompt may
    /// not open a window that would receive it, the role must name a row of
    /// `roles.toml` (it never falls to the default role), and a request that
    /// names no profile takes the row's profile, model and effort whole. A
    /// request that names a profile keeps its own profile and options whole
    /// and uses the role for the window's prompt only, the way
    /// [`plan::resolve_assignment`] takes one higher assignment whole.
    // The error is the wire message itself, as in `plan_from_profile`.
    #[allow(clippy::result_large_err)]
    async fn profile_and_options_for_open(
        &self,
        state: &ConnectionState,
        profile: Option<String>,
        role: Option<&str>,
        options: crate::profile::LaunchOptionValues,
    ) -> Result<(String, crate::profile::LaunchOptionValues), DaemonMessage> {
        let Some(role) = role else {
            return profile
                .map(|profile| (profile, options))
                .ok_or_else(|| exclusivity_msg(OpenWindowExclusivityError::NeitherProvided));
        };
        if matches!(state.origin(), RequestOrigin::External) {
            return Err(plan::auth_failed_msg());
        }
        if !crate::roles::is_valid_role_name(role) {
            return Err(window_role::no_such_role_msg(Some(RejectedArgument::Role)));
        }
        let (roles, _profiles) =
            plan::load_role_and_profile_state_blocking(&self.config, &self.role_and_profile_reads)
                .await;
        let table = roles.map_err(|err| error_msg("invalid_state", &err.to_string()))?;
        let row = table
            .select(crate::roles::RoleChoice::Named(role))
            .ok_or_else(|| window_role::no_such_role_msg(Some(RejectedArgument::Role)))?;
        match profile {
            Some(profile) => Ok((profile, options)),
            None if options.model.is_some() || options.effort.is_some() => Err(exclusivity_msg(
                OpenWindowExclusivityError::LaunchOptionWithoutProfile,
            )),
            None => Ok((
                row.profile.clone(),
                crate::profile::LaunchOptionValues {
                    model: row.model.clone(),
                    effort: row.effort.clone(),
                },
            )),
        }
    }

    /// Opens a window for one task of a plan, launched with the task's
    /// resolved assignment, and binds the new window to the task.
    ///
    /// Decision order, all under the plan's lock so no check is judged on
    /// state a concurrent change has already replaced: the change permit
    /// (owner liveness, range) -> whether the task's
    /// currently bound window (if any) is still alive -> the resolved
    /// assignment (an unassigned task is refused) -> the window's launch,
    /// decided by the same [`IpcServer::plan_from_profile`]
    /// [`IpcServer::handle_open_window_from_profile`] uses, so a profile that
    /// has since vanished is the same `profile_not_found` there -> the open
    /// gate, which may wait for an approver while the lock stays held -> the
    /// window itself, opened through [`open_planned`] -> the binding record
    /// ([`open_task_window`]). Nothing is spawned before the open gate.
    async fn handle_open_task_window(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        plan_id: String,
        task_id: String,
        name: Option<String>,
    ) {
        if !self.ledger.is_enabled() {
            outbound.reply(&plan::unsupported_msg());
            return;
        }
        if matches!(state.origin(), RequestOrigin::External) {
            outbound.reply(&plan::auth_failed_msg());
            return;
        }

        match plan::plan_exists(&self.ledger, &plan_id).await {
            Ok(true) => {}
            Ok(false) => {
                outbound.reply(&plan::plan_not_found_msg());
                return;
            }
            Err(message) => {
                outbound.reply(&message);
                return;
            }
        }

        let (roles_result, _profiles) =
            plan::load_role_and_profile_state_blocking(&self.config, &self.role_and_profile_reads)
                .await;
        let roles = roles_result.ok();

        let guard = self.ledger.locks().lock(&plan_id).await;
        let origin = state.origin().clone();
        let registry = Arc::clone(&self.registry);
        let task_id_for_read = task_id.clone();
        let prelude_result = self
            .ledger
            .with_store(move |store| -> Result<OpenTaskPrelude, OpenTaskOutcome> {
                let permit = plan_permit::issue_change(
                    &origin,
                    ChangeKind::OpenTaskWindow,
                    guard,
                    store,
                    &registry,
                )
                .map_err(OpenTaskOutcome::Permit)?;
                let detail = store
                    .get_plan(permit.plan_id())
                    .map_err(OpenTaskOutcome::Store)?
                    .ok_or(OpenTaskOutcome::Vanished)?;
                let Some(task) = detail
                    .tasks
                    .into_iter()
                    .find(|task| task.task_id == task_id_for_read)
                else {
                    return Err(OpenTaskOutcome::TaskNotFound);
                };
                if let Some(bound_window) = task.window_id.as_deref()
                    && matches!(registry.liveness(bound_window), WindowLiveness::Alive(_))
                {
                    return Err(OpenTaskOutcome::AlreadyBound);
                }
                let needs_notice = task.needs_notice();
                Ok(OpenTaskPrelude {
                    permit,
                    cwd: detail.cwd,
                    title: task.title,
                    parent: task.parent,
                    user: task.user,
                    role: task.role,
                    needs_notice,
                    instruction_attachment_id: task.instruction_attachment_id,
                })
            })
            .await;

        let prelude = match prelude_result {
            Ok(Ok(prelude)) => prelude,
            Ok(Err(OpenTaskOutcome::Permit(PermitError::PlanNotFound))) => {
                self.ledger.locks().remove(&plan_id);
                outbound.reply(&plan::plan_not_found_msg());
                return;
            }
            Ok(Err(OpenTaskOutcome::Permit(err))) => {
                outbound.reply(&plan::permit_error_msg(err));
                return;
            }
            Ok(Err(OpenTaskOutcome::Store(store_err))) => {
                tracing::warn!(error = %store_err, "task read before open failed");
                outbound.reply(&plan::internal_msg());
                return;
            }
            Ok(Err(OpenTaskOutcome::Vanished | OpenTaskOutcome::TaskNotFound)) => {
                outbound.reply(&error_msg("invalid_argument", "the task does not exist"));
                return;
            }
            Ok(Err(OpenTaskOutcome::AlreadyBound)) => {
                outbound.reply(&plan::task_window_alive_msg());
                return;
            }
            Err(access_err) => {
                outbound.reply(&plan::map_access_error(access_err));
                return;
            }
        };

        let (role_assignment, default_assignment) = roles
            .as_ref()
            .map(|table| table.role_and_default_for(prelude.role.as_deref()))
            .unwrap_or_default();
        // The row the assignment above comes from names the task's role; the
        // notice names it whether or not the row has a prompt file.
        let role_name = roles
            .as_ref()
            .and_then(|table| table.select(crate::roles::RoleChoice::Task(prelude.role.as_deref())))
            .map(|row| row.name.clone());
        let resolved = crate::plan::resolve_assignment(
            prelude.user.as_ref(),
            prelude.parent.as_ref(),
            role_assignment.as_ref(),
            default_assignment.as_ref(),
        );
        let Some(assignment) = resolved.assignment.clone() else {
            outbound.reply(&plan::task_unassigned_msg());
            return;
        };

        let options = crate::profile::LaunchOptionValues {
            model: assignment.model.clone(),
            effort: assignment.effort.clone(),
        };
        // A name the caller gave is refused when taken; the title is a default.
        // A title stored under an earlier, looser rule is settled first, and
        // one with nothing left leaves the profile's display name to name the
        // window.
        let (name, on_name_taken) = match name {
            Some(name) => (Some(name), OnNameTaken::Refuse),
            None => (settle_window_name(&prelude.title), OnNameTaken::Number),
        };
        let has_instruction = prelude.needs_notice;
        let attachment_grants = prelude
            .instruction_attachment_id
            .into_iter()
            .map(|attachment_id| ReaderGrant {
                attachment_id,
                source: ReaderSource::Ledger,
            })
            .collect();

        let mut planned = match self
            .plan_from_profile(
                &assignment.profile,
                Some(prelude.cwd),
                name,
                on_name_taken,
                options,
                OptionsFrom::Table,
            )
            .await
        {
            Ok(planned) => planned,
            Err(message) => {
                outbound.reply(&message);
                return;
            }
        };
        // A table that could not be read leaves the window a lead that names no
        // role, so it is still told to ask `get_role`.
        planned.startup_role = match roles.as_ref() {
            Some(_) => role_name.as_deref().map(RoleLead::pointer_to),
            None => Some(RoleLead::unresolved()),
        };
        // Only a task with something to tell the window needs one that can
        // be handed it at launch: a window that could not be is refused before
        // it starts, the same way a profile-addressed handoff is.
        if has_instruction {
            if planned
                .delivery
                .as_ref()
                .is_none_or(|delivery| delivery.launch_prompt.is_none())
            {
                outbound.reply(&no_launch_prompt_msg());
                return;
            }
            if let Some(limit) = planned.limit(yagura_protocol::ProfileCapability::LaunchPrompt) {
                outbound.reply(&limit_refusal_msg(limit));
                return;
            }
        }
        // The plan's lock stays held while an approver is asked, so what is
        // approved is what the plan still says when the window opens.
        let cwd = match self.registry.check_open_request(&planned.request) {
            Ok(cwd) => cwd,
            Err(err) => {
                outbound.reply(&window_open_error_msg(&err));
                return;
            }
        };
        let description = OpenDescription::for_profile(
            &assignment.profile,
            None,
            Some(&cwd),
            Some(OpenPurpose::PlanTask(&task_id)),
        );
        let job = TaskWindowOpen {
            ledger: Arc::clone(&self.ledger),
            registry: Arc::clone(&self.registry),
            broker: Arc::clone(&self.broker),
            config: self.config.clone(),
            outbound: Arc::clone(outbound),
            planned,
            change: prelude.permit,
            plan_id,
            task_id,
            has_instruction,
            role_name,
            resolved,
            attachment_grants,
        };
        self.open_when_permitted(outbound, state, &description, move |verdict| async move {
            match verdict {
                OpenVerdict::Approved(permit) => open_task_window(job, permit).await,
                OpenVerdict::Refused(message) => job.outbound.reply(&message),
            }
        })
        .await;
    }

    /// Changes a window's display name. Only the approver may rename.
    ///
    /// Decision order: the approver check, then existence, then the argument
    /// check. The approver check comes first so a caller that is not the
    /// approver learns nothing about the window. The `child_exited` gate
    /// `send_text` applies does not appear here -- a label change never touches
    /// the child, and gating it would leave an exited window stuck with a name
    /// nobody can correct.
    async fn handle_rename_window(
        &self,
        outbound: &Outbound,
        state: &ConnectionState,
        window_id: &str,
        name: &str,
    ) {
        // Only the GUI renames, and a child that renames another window could
        // swap names with a window the user trusts.
        if let Err(refusal) = control::require_approver(state.origin()) {
            outbound.reply(&approver_only_msg(refusal));
            return;
        }
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        // A malformed name is `invalid_argument` whatever is wrong with it;
        // clients that need to tell the reasons apart run the same
        // `validate_window_name` before sending. A taken or reserved name is
        // `name_taken`.
        let message = match self.registry.rename_window(&entry, name).await {
            Ok(stored) => DaemonMessage::WindowRenamed {
                window_id: entry.window_id().to_string(),
                name: stored,
            },
            Err(WindowRenameError::Invalid(err)) => error_msg("invalid_argument", &err.to_string()),
            Err(WindowRenameError::NameTaken(refusal)) => name_taken_msg(&refusal),
        };
        outbound.reply(&message);
    }

    /// Answers `get_window_status` for one window.
    ///
    /// `since_ms` is always present (window creation counts as the first
    /// status change); `last_output_summary` is `None` exactly when the
    /// window's screen shows no text. Everything here is what the daemon
    /// holds itself, so a holder that does not answer never holds it up.
    ///
    /// What waits in the window's inbox is told as a count to every caller;
    /// a caller identified as a window is also shown the ids of the
    /// envelopes it sent that wait there, and no other's.
    async fn handle_get_window_status(
        &self,
        outbound: &Outbound,
        state: &ConnectionState,
        window_id: &str,
    ) {
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };

        let text = entry
            .session()
            .read_screen(reading::screen_text)
            .await
            .unwrap_or_default();
        let last_output_summary =
            (!text.is_empty()).then(|| last_chars(&text, LAST_OUTPUT_SUMMARY_MAX_CHARS));

        // Read as one published pair, so the status answered with and the age
        // answered with are never taken from either side of a change.
        let snapshot = entry.status_snapshot();
        outbound.reply(&DaemonMessage::WindowStatus {
            window_id: entry.window_id().to_string(),
            status: snapshot.status.status(),
            since_ms: snapshot.since_ms(Instant::now()),
            last_output_summary,
            exit_code: entry.published_exit_code(&snapshot),
            unknown_reason: snapshot.status.unknown_reason(),
            detection_warning: entry.detection_warning().map(str::to_string),
            mcp_connected: Some(entry.mcp_connected()),
            queued_count: Some(u64::try_from(entry.inbox().pending_count()).unwrap_or(u64::MAX)),
            queued_ids: Some(
                entry
                    .inbox()
                    .waiting_sent_by(&sender_of(&self.registry, state)),
            ),
        });
    }

    /// Puts text in a window's inbox, in an envelope its CLI takes through
    /// its own doors: nothing is written to the window's PTY.
    ///
    /// Decision order: window resolution -> pre-validation (an exited window,
    /// then the payload size, then its characters) -> a window whose status is
    /// `Unknown` (refused `status_unknown`) -> a window that declares no
    /// delivery (answered `undelivered_no_delivery` before any approval) ->
    /// the envelope's length against one answer of the window -> the status
    /// and approval gates -> the deposit. Pre-validation comes first
    /// so that its refusals do not depend on who is asking.
    ///
    /// The deposit runs on its own task: an attempt to hand the envelope over
    /// that the deposit itself started is waited for, within the daemon's
    /// bound on it, and this connection keeps serving meanwhile.
    fn handle_send_text(
        &self,
        outbound: &Arc<Outbound>,
        state: &mut ConnectionState,
        window_id: &str,
        text: &str,
    ) {
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        if is_confirmed_exited(&entry) {
            outbound.reply(&child_exited_msg());
            return;
        }
        if text.len() > SEND_TEXT_MAX_BYTES {
            outbound.reply(&error_msg(
                "invalid_argument",
                "text exceeds the maximum allowed size",
            ));
            return;
        }
        if let Err(err) = validate_message_text(text) {
            outbound.reply(&error_msg("invalid_argument", &err.to_string()));
            return;
        }
        if let Err(reason) =
            control::status_gate(DestructiveTool::SendMessage, entry.current_detected())
        {
            outbound.reply(&deny_msg(DestructiveTool::SendMessage, reason));
            return;
        }
        let id = handoff::new_envelope_id();
        if !entry.delivers() {
            outbound.reply(&DaemonMessage::TextSent {
                window_id: entry.window_id().to_string(),
                id,
                state: DeliveryState::UndeliveredNoDelivery,
                note: None,
            });
            return;
        }
        let requester = requester_window(&self.registry, state.origin());
        let sender = sender_from(requester.as_ref(), state);
        let envelope = compose_message_envelope(&envelope_from(requester.as_ref()), &id, text);
        if !entry.inbox().fits(&envelope) {
            outbound.reply(&error_msg(
                "invalid_argument",
                "text is longer than one answer of the window's doors carries",
            ));
            return;
        }
        let permit = match gate_destructive(
            &self.gate_context(state),
            &entry,
            permit::SendMessage,
            Some(text),
        ) {
            GateOutcome::Proceed(permit) => permit,
            GateOutcome::Pending(ticket) => {
                spawn_pending(
                    RequestWatch::quiet(&self.registry, outbound, state),
                    Arc::clone(&self.registry),
                    self.config.clone(),
                    entry,
                    PendingAction::SendText(envelope, sender),
                    ticket,
                );
                return;
            }
            GateOutcome::Refused(message) => return reply_refused(outbound, &message),
        };

        let RequestWatch { outbound, .. } = RequestWatch::quiet(&self.registry, outbound, state);
        let registry = Arc::clone(&self.registry);
        tokio::spawn(async move {
            execute_send_text(&outbound, &registry, &entry, envelope, sender, permit).await;
        });
    }

    /// Interrupts a window the way its profile's `[interrupt]` declares for
    /// who asks ([`interrupt_means`]).
    ///
    /// Decision order: window resolution -> pre-validation (an exited window)
    /// -> the status gate -> the means the profile gives the caller (none for
    /// an AI is refused `interrupt_unsupported`) -> the approval gate -> the
    /// operation itself. An exited window is reported to every caller alike,
    /// since its exit is already readable through `get_window_status`; an
    /// `Unknown` window is refused before its profile is read, whatever it
    /// declares.
    async fn handle_interrupt_window(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        window_id: &str,
    ) {
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        if is_confirmed_exited(&entry) {
            outbound.reply(&child_exited_msg());
            return;
        }
        if let Err(reason) =
            control::status_gate(DestructiveTool::InterruptWindow, entry.current_detected())
        {
            outbound.reply(&deny_msg(DestructiveTool::InterruptWindow, reason));
            return;
        }
        let interrupt = self.window_interrupt(&entry).await;
        let Some(means) = interrupt_means(interrupt, state.origin()) else {
            outbound.reply(&interrupt_unsupported_msg());
            return;
        };
        let permit = match gate_destructive(
            &self.gate_context(state),
            &entry,
            permit::InterruptWindow,
            None,
        ) {
            GateOutcome::Proceed(permit) => permit,
            GateOutcome::Pending(ticket) => {
                spawn_pending(
                    RequestWatch::connection_only(&self.registry, outbound, state),
                    Arc::clone(&self.registry),
                    self.config.clone(),
                    entry,
                    PendingAction::Interrupt(means),
                    ticket,
                );
                return;
            }
            GateOutcome::Refused(message) => return reply_refused(outbound, &message),
        };

        execute_interrupt(outbound, &entry, &self.config, means, permit).await;
    }

    /// Closes a window and terminates its whole process tree.
    ///
    /// Decision order: window resolution -> the status and approval gates ->
    /// the operation itself. There is no pre-validation: closing an already
    /// exited window is idempotent, and the `Unknown` status gate does not
    /// apply either, because a window whose state cannot be detected must
    /// still be closable (see [`control::check_destructive`]).
    async fn handle_close_window(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        window_id: &str,
        force: Option<bool>,
    ) {
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        let request = CloseRequest {
            force: force.unwrap_or(false),
            closer: match state.origin() {
                RequestOrigin::Window(window_id) => Some(window_id.clone()),
                _ => None,
            },
        };
        let permit =
            match gate_destructive(&self.gate_context(state), &entry, permit::CloseWindow, None) {
                GateOutcome::Proceed(permit) => permit,
                GateOutcome::Pending(ticket) => {
                    spawn_pending(
                        RequestWatch::connection_only(&self.registry, outbound, state),
                        Arc::clone(&self.registry),
                        self.config.clone(),
                        entry,
                        PendingAction::Close(request),
                        ticket,
                    );
                    return;
                }
                GateOutcome::Refused(message) => return reply_refused(outbound, &message),
            };

        execute_close(outbound, &self.config, &entry, request, permit).await;
    }

    /// Hands work to another window: an existing one (`window_id`) or a new
    /// one opened from a launch profile (`profile`).
    ///
    /// Decision order: the arguments, then the
    /// envelope and its overall size, then the profile's launch content (no
    /// side effect), then -- for a profile-addressed request -- whether the
    /// profile can be handed the envelope at launch, then the policy
    /// pre-judgement, then the unanswered-handoff slot, then the target
    /// itself. Everything that can be refused before a child exists is
    /// refused before one is spawned, and none of those refusals depends on
    /// who is asking.
    ///
    /// The envelope is composed before the target is resolved because it
    /// describes only the requester: refusing an oversized one must not
    /// depend on whether the target could be reached.
    ///
    /// An existing window is handed the envelope through its inbox, and the
    /// request is answered on a task of its own ([`deliver_handoff`]) with
    /// what became of it. A profile-addressed request is
    /// approved before anything starts, and its window is started with the
    /// envelope as its launch prompt.
    async fn handle_send_handoff(
        &self,
        outbound: &Arc<Outbound>,
        state: &ConnectionState,
        request: HandoffRequest,
    ) {
        let HandoffRequest {
            window_id,
            profile,
            cwd,
            name,
            model,
            effort,
            reference,
            note,
            attachment_id,
        } = request;
        let options = crate::profile::LaunchOptionValues { model, effort };

        if let Err(err) = validate_handoff_target(
            window_id.as_deref(),
            profile.as_deref(),
            cwd.as_deref(),
            name.as_deref(),
            !options.is_empty(),
        ) {
            outbound.reply(&error_msg("invalid_argument", &err.to_string()));
            return;
        }
        if let Err(err) = validate_handoff_text(&reference, HANDOFF_REFERENCE_MAX_BYTES) {
            outbound.reply(&error_msg("invalid_argument", &format!("reference: {err}")));
            return;
        }
        if let Err(err) = validate_handoff_text(&note, HANDOFF_NOTE_MAX_BYTES) {
            outbound.reply(&error_msg("invalid_argument", &format!("note: {err}")));
            return;
        }

        if let Some(attachment_id) = &attachment_id
            && let Err(err) = validate_attachment_id(attachment_id)
        {
            outbound.reply(&error_msg("invalid_argument", &err.to_string()));
            return;
        }

        let requester = requester_window(&self.registry, state.origin());
        let id = handoff::new_envelope_id();
        let envelope = compose_identified_envelope(
            &envelope_from(requester.as_ref()),
            &id,
            &reference,
            &note,
            attachment_id.as_deref(),
        );
        if let Err(err) = check_envelope_len(&envelope) {
            outbound.reply(&error_msg("invalid_argument", &err.to_string()));
            return;
        }
        // Judged before any gate, so no approver is shown a handoff that could
        // not go through, and sealed there, so the text does not change while
        // approval is awaited. Delivery judges it again, in the transaction
        // that adds the reader row.
        let grant = match attachment_id {
            Some(attachment_id) => {
                let RequestOrigin::Window(source) = state.origin() else {
                    outbound.reply(&plan::attachment_not_found_msg());
                    return;
                };
                match self
                    .attachments
                    .readable_then_seal(source, &attachment_id)
                    .await
                {
                    Ok(true) => {}
                    Ok(false) => {
                        outbound.reply(&plan::attachment_not_found_msg());
                        return;
                    }
                    Err(message) => {
                        outbound.reply(&message);
                        return;
                    }
                }
                Some(ReaderGrant {
                    attachment_id,
                    source: ReaderSource::Window(source.clone()),
                })
            }
            None => None,
        };
        let requester_id = requester.as_ref().map(|info| info.window_id.clone());
        let sender = sender_from(requester.as_ref(), state);

        match (window_id, profile) {
            (Some(window_id), None) => {
                // The slot is taken for a window_id-addressed handoff too: it
                // is a detached task that stays outstanding until answered.
                let slot = match HandoffSlot::try_acquire_per_caller(
                    &state.caller.open_handoffs,
                    self.config.max_open_handoffs_per_caller,
                ) {
                    Ok(slot) => slot,
                    Err(exhausted) => {
                        outbound.reply(&exhausted.to_message());
                        return;
                    }
                };

                let Some(entry) = self.registry.get(&window_id) else {
                    abandon_handoff(outbound, slot, &window_not_found_msg());
                    return;
                };
                if is_confirmed_exited(&entry) {
                    abandon_handoff(outbound, slot, &child_exited_msg());
                    return;
                }
                // Answered before any gate: nothing could ever reach this
                // window's CLI, so there is nothing to approve.
                if !entry.delivers() {
                    abandon_handoff(
                        outbound,
                        slot,
                        &DaemonMessage::HandoffSent {
                            window_id: entry.window_id().to_string(),
                            opened: false,
                            id,
                            state: DeliveryState::UndeliveredNoDelivery,
                            note: None,
                            name: Some(entry.name()),
                        },
                    );
                    return;
                }
                let attachment = grant.map(|grant| HandoffAttachment {
                    runtime: Arc::clone(&self.attachments),
                    grant,
                });
                let permit = match gate_destructive(
                    &self.gate_context(state),
                    &entry,
                    permit::SendHandoff,
                    Some(&envelope.text),
                ) {
                    GateOutcome::Proceed(permit) => permit,
                    GateOutcome::Pending(ticket) => {
                        spawn_pending(
                            RequestWatch::quiet(&self.registry, outbound, state),
                            Arc::clone(&self.registry),
                            self.config.clone(),
                            entry,
                            PendingAction::SendHandoff {
                                text: envelope.text,
                                sender,
                                requester: requester_id,
                                slot: Some(slot),
                                attachment,
                            },
                            ticket,
                        );
                        return;
                    }
                    GateOutcome::Refused(message) => {
                        abandon_handoff(outbound, slot, &message);
                        return;
                    }
                };

                let RequestWatch { outbound, left } =
                    RequestWatch::quiet(&self.registry, outbound, state);
                // Detached so this connection's frame loop keeps serving
                // other requests while the envelope waits for the window's CLI.
                tokio::spawn(deliver_handoff(DeliveryJob {
                    outbound,
                    registry: Arc::clone(&self.registry),
                    entry,
                    envelope: envelope.text,
                    sender,
                    requester: requester_id,
                    slot: Some(slot),
                    closed: left,
                    permit,
                    attachment,
                }));
            }
            (None, Some(profile)) => {
                // Work handed over starts where it came from, so the
                // requester's own window is the default working directory.
                let cwd = cwd.or_else(|| requester.map(|info| info.cwd));
                let planned = match self
                    .plan_from_profile(
                        &profile,
                        cwd,
                        name,
                        OnNameTaken::Refuse,
                        options,
                        OptionsFrom::Caller,
                    )
                    .await
                {
                    Ok(planned) => planned,
                    Err(message) => {
                        outbound.reply(&message);
                        return;
                    }
                };
                // The envelope is handed over as the launch prompt, so a
                // profile that declares none, or whose program would pass it
                // through the command interpreter, is refused before anything
                // starts.
                if planned
                    .delivery
                    .as_ref()
                    .is_none_or(|delivery| delivery.launch_prompt.is_none())
                {
                    outbound.reply(&no_launch_prompt_msg());
                    return;
                }
                if let Some(limit) = planned.limit(yagura_protocol::ProfileCapability::LaunchPrompt)
                {
                    outbound.reply(&limit_refusal_msg(limit));
                    return;
                }
                let cwd = match self.registry.check_open_request(&planned.request) {
                    Ok(cwd) => cwd,
                    Err(err) => {
                        outbound.reply(&window_open_error_msg(&err));
                        return;
                    }
                };

                // The same policy half of the gate the envelope faces below.
                // Asking it now means a request nobody could ever approve is
                // refused before a slot is reserved for it.
                let policy_snapshot = self.policy.snapshot();
                match control::policy_gate(
                    live_policy::policy_source(&policy_snapshot),
                    DestructiveTool::SendHandoff,
                    state.origin(),
                    None,
                ) {
                    Ok(GateVerdict::Allow) => {}
                    Ok(GateVerdict::NeedsApproval) if !self.broker.has_approvers() => {
                        outbound.reply(&deny_no_approver(DestructiveTool::SendHandoff));
                        return;
                    }
                    Ok(GateVerdict::NeedsApproval) => {}
                    Err(reason) => {
                        outbound.reply(&deny_msg(DestructiveTool::SendHandoff, reason));
                        return;
                    }
                }

                let slot = match HandoffSlot::try_acquire(
                    &state.caller.open_handoffs,
                    self.config.max_open_handoffs_per_caller,
                    &self.open_handoffs,
                    self.config.max_open_handoffs,
                ) {
                    Ok(slot) => slot,
                    Err(exhausted) => {
                        outbound.reply(&exhausted.to_message());
                        return;
                    }
                };

                // One decision, before anything starts, both starts the
                // process and hands it the envelope.
                let description = OpenDescription::for_profile(
                    &profile,
                    None,
                    Some(&cwd),
                    Some(OpenPurpose::Handoff),
                );
                let job = ProfileHandoffOpen {
                    planned,
                    provenance: WindowProvenance {
                        opener: opener_of(state.origin()),
                        attachment_grants: grant.into_iter().collect(),
                        ..WindowProvenance::default()
                    },
                    outbound: Arc::clone(outbound),
                    registry: Arc::clone(&self.registry),
                    broker: Arc::clone(&self.broker),
                    config: self.config.clone(),
                    origin: state.origin().clone(),
                    caller_id: state.caller.id,
                    closed: RequestWatch::connection_only(&self.registry, outbound, state).left,
                    approval_text: format!("{}\n{}", description.text(), envelope.text),
                    envelope: envelope.text,
                    slot,
                    policy: Arc::clone(&self.policy),
                };
                approve_profile_handoff(job).await;
            }
            // `validate_handoff_target` already refused a request naming
            // neither target or both of them; refusing again is the
            // fail-closed answer if that rule ever stops holding.
            _ => outbound.reply(&error_msg(
                "invalid_argument",
                "exactly one of window_id and profile must be given",
            )),
        }
    }

    /// Establishes this connection's origin as the window whose status token
    /// it presents.
    ///
    /// Checked in the same order as `status_event`: token shape -> window
    /// resolution -> that window's own token -> the window's tree, then what
    /// `declaration` states against the window ([`WindowEntry::named_profile`]).
    /// A naming mistake (`window_not_found`), a peer outside the window's tree
    /// (`lineage_refused`) and a declaration the window does not take
    /// (`profile_mismatch`) are kept apart from a credential failure, so only
    /// the latter counts toward [`IDENTIFY_FAILURE_LIMIT`] and every refusal
    /// leaves the origin untouched.
    ///
    /// The one place a claim's declaration is judged: a relay carries its
    /// own into here unread, on a connection whose peer is the relay's. A
    /// window whose launch overlay has not been made is no credential failure
    /// either, so it is not counted.
    async fn handle_identify(
        &self,
        outbound: &Outbound,
        state: &mut ConnectionState,
        window_id: &str,
        token: &str,
        declaration: Option<&yagura_protocol::Declaration>,
    ) -> FrameOutcome {
        let well_formed = StatusToken::is_well_formed(token);
        if !well_formed {
            return reject_identify(outbound, state);
        }
        // A child may identify as soon as it is spawned, before its open has
        // registered it.
        let Some(entry) = self.registry.get_after_open(window_id).await else {
            outbound.reply(&window_not_found_msg());
            return FrameOutcome::Continue;
        };
        let Some(authenticated) = verify_once_settled(&entry, "identify", token, outbound).await
        else {
            return FrameOutcome::Disconnect;
        };
        if !authenticated {
            return reject_identify(outbound, state);
        }
        let Some(entry) = self.registry.get(entry.window_id()) else {
            outbound.reply(&window_not_found_msg());
            return FrameOutcome::Continue;
        };
        let window = match self.lineage.judge(entry, state.peer.as_ref()).await {
            Ok(window) => window,
            Err(refused) => {
                outbound.reply(&refused.message());
                return FrameOutcome::Continue;
            }
        };
        // Only a request that passed authentication may start a placement.
        crate::config::kick(&self.config);
        if let Some(own) = window.named_profile()
            && declaration.is_none_or(|declared| declared.profile != own)
        {
            // A nested CLI's bridge, or one of a registration older than the
            // declaration, claims every time it connects.
            tracing::debug!(
                window_id = %window.window_id(),
                "refusing an identify that does not declare the window's profile"
            );
            outbound.reply(&error_msg(
                "profile_mismatch",
                "the claim does not declare the profile the window was opened from",
            ));
            return FrameOutcome::Continue;
        }
        let entry = match window.past_overlay() {
            Ok(entry) => entry,
            Err(pending) => {
                outbound.reply(&pending.message());
                return FrameOutcome::Continue;
            }
        };

        match state.origin() {
            // Re-claiming the same window is the same statement twice, not a
            // conflict: a client that reconnects its own claim must not have
            // to track whether it already made it.
            RequestOrigin::Window(claimed) if claimed == entry.window_id() => {}
            RequestOrigin::External if state.caller.settle_window(entry.window_id()) => {
                state.mcp_claim = Some(entry.claim_mcp_connection());
            }
            _ => {
                outbound.reply(&error_msg(
                    "invalid_state",
                    "this connection has already claimed a different origin",
                ));
                return FrameOutcome::Continue;
            }
        }
        outbound.reply(&DaemonMessage::Identified {
            window_id: entry.window_id().to_string(),
        });
        FrameOutcome::Continue
    }

    fn mcp_registration_gates(&self) -> mcp_registration::RegistrationGates<'_> {
        mcp_registration::RegistrationGates {
            role_and_profile_reads: &self.role_and_profile_reads,
            row_reads: &self.mcp_registration_row_reads,
            change_permits: &self.mcp_registration_changes,
            writes: &self.mcp_registration_writes,
            changes: &self.mcp_change_ledger,
            broker: &self.broker,
        }
    }

    /// Claims this connection as an approver: a party that decides every
    /// pending request and reaches every window without the gate.
    ///
    /// Only a peer running the executable named by `--approver-exe` may
    /// claim it; anyone else is answered `auth_failed` and stays whatever
    /// origin it already had. A refusal is deliberately not counted the way
    /// `identify`'s are: the GUI's control connection retries registration
    /// on a timer, and disconnecting it would turn a version mismatch into a
    /// reconnect loop.
    ///
    /// Idempotent by construction: re-registering replaces this connection's
    /// own sink and answers with the same pending set, so a client that
    /// cannot tell whether it already registered may simply register again.
    fn handle_register_approver(&self, outbound: &Arc<Outbound>, state: &mut ConnectionState) {
        if !approver_allowed(state, &self.config) {
            if !state.approver_refusal_logged {
                state.approver_refusal_logged = true;
                tracing::warn!(
                    peer_executable = ?state.peer_executable,
                    "refusing register_approver: the peer is not the configured approver executable"
                );
            }
            outbound.reply(&error_msg(
                "auth_failed",
                "this connection may not register as an approver",
            ));
            return;
        }
        if let RequestOrigin::Window(_) = state.origin() {
            outbound.reply(&error_msg(
                "invalid_state",
                "this connection has already claimed a different origin",
            ));
            return;
        }
        state.approver = true;
        // The connection's side, not this request's: what the ledger pushes
        // answers no request.
        let sink: Arc<dyn ApproverSink> = Arc::<ConnectionOutbound>::clone(outbound.connection());
        let registration = self.broker.register_approver(state.conn_id, sink);
        // Read after registering: a change finishing from here on reaches this
        // connection as a live push, and one that finished before is found here.
        let copy = self.mcp_change_ledger.copy_for(&registration);
        outbound.reply(&DaemonMessage::ApproverRegistered {
            pending: registration.into_pending(),
        });
        if let Some(copy) = copy {
            outbound.connection().push(copy.push(true));
        }
    }

    /// Settles one pending request on behalf of this connection.
    ///
    /// A connection that never registered as an approver is answered exactly
    /// like one naming a request that is no longer pending: whether a request
    /// exists is not something an unregistered caller may learn.
    fn handle_approval_decision(
        &self,
        outbound: &Outbound,
        state: &ConnectionState,
        request_id: &str,
        approved: bool,
    ) {
        match self.broker.decide(state.conn_id, request_id, approved) {
            Ok(()) => {
                tracing::info!(request_id, "settled a pending approval request");
                outbound.reply(&DaemonMessage::ApprovalResolved {
                    request_id: request_id.to_string(),
                });
            }
            Err(DecideError::NotPending) => outbound.reply(&error_msg(
                "approval_not_pending",
                "no such request is awaiting a decision from this connection",
            )),
        }
    }

    /// The gate's inputs, as this server and one of its connections hold
    /// them.
    fn gate_context<'a>(&'a self, state: &'a ConnectionState) -> GateContext<'a> {
        GateContext {
            config: &self.config,
            broker: &self.broker,
            registry: &self.registry,
            origin: state.origin(),
            caller_id: state.caller.id,
            policy: &self.policy,
        }
    }

    /// Registers a `wait_for_status` waiter for this connection.
    ///
    /// Nothing is awaited here: the wait runs in its own task so that the
    /// connection keeps serving other messages while it is outstanding. The
    /// answer is delivered by [`send_wait_result`].
    fn handle_wait_for_status(
        &self,
        outbound: &Arc<Outbound>,
        state: &mut ConnectionState,
        window_id: &str,
        target_status: WindowStatus,
        timeout_sec: u64,
    ) {
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        // Waiting for the fail-safe status would turn "we cannot tell" into a
        // completion condition.
        if target_status == WindowStatus::Unknown {
            outbound.reply(&error_msg(
                "invalid_argument",
                "target_status must not be unknown",
            ));
            return;
        }
        if timeout_sec == 0 || timeout_sec > self.config.wait_timeout_max_secs {
            outbound.reply(&error_msg(
                "invalid_argument",
                "timeout_sec must be within 1..=the configured maximum",
            ));
            return;
        }
        if state.live_waiter_count() >= self.config.max_waiters_per_conn {
            outbound.reply(&pending_waits_exhausted_msg());
            return;
        }

        let RequestWatch { outbound, mut left } =
            RequestWatch::quiet(&self.registry, outbound, state);
        let window_id = entry.window_id().to_string();
        let timeout = Duration::from_secs(timeout_sec);
        let wait_rx = entry.watch_status();
        let now = entry.watch_status();
        state.waiters.push(tokio::spawn(async move {
            let outcome = tokio::select! {
                outcome = waiter::wait_for_status(wait_rx, target_status, timeout) => outcome,
                left = left.wait() => {
                    let current = now.borrow().status;
                    // An interrupt of the requester ends its wait as such; a
                    // wait its requester's CLI has dropped ends as if its
                    // time ran out.
                    if left == Left::Interrupted {
                        outbound.reply(&DaemonMessage::WaitResult {
                            window_id,
                            outcome: WAIT_STOP_REQUESTED.to_string(),
                            status: current.status(),
                        });
                        return;
                    }
                    WaitOutcome::Timeout { current }
                }
            };
            send_wait_result(&outbound, &window_id, outcome, target_status);
        }));
    }

    /// Answers `read_output` with the tail of the window's text as it shows it.
    ///
    /// `read_output` is non-destructive and therefore outside the approval
    /// gate, exactly like `get_window_status`.
    async fn handle_read_output(&self, outbound: &Outbound, window_id: &str, lines: Option<u32>) {
        let Some(entry) = self.registry.get(window_id) else {
            outbound.reply(&window_not_found_msg());
            return;
        };
        let lines = match lines {
            Some(lines) => usize::try_from(lines).unwrap_or(usize::MAX),
            None => READ_OUTPUT_DEFAULT_LINES,
        };
        // Rejected rather than clamped, so a caller's mistake is not hidden.
        if lines == 0 || lines > self.config.read_output_max_lines {
            outbound.reply(&error_msg(
                "invalid_argument",
                "lines must be within 1..=the configured maximum",
            ));
            return;
        }

        let Some((text, truncated)) = control::read_output(
            &entry,
            lines,
            self.config.read_output_max_bytes,
            &self.window_text_reads,
        )
        .await
        else {
            outbound.reply(&error_msg("internal", "failed to read the window's text"));
            return;
        };
        outbound.reply(&DaemonMessage::WindowOutput {
            window_id: entry.window_id().to_string(),
            text,
            truncated,
        });
    }

    /// Records a structured-source status event.
    ///
    /// Validation is fail-loud but non-fatal: a rejected event answers an
    /// error and leaves the connection open. No attach is required, since
    /// events arrive from hook processes rather than the GUI. An event that
    /// omits `window_id` is refused: no other window may stand in for the one
    /// it does not name.
    ///
    /// Order: the token's *shape* is checked first, then the target window is
    /// resolved, then the candidate is compared against that window's own
    /// token -- authentication is per-window, so which window is being spoken
    /// for has to be known before the comparison can mean anything. The
    /// daemon-wide rate bucket is charged only once that comparison has
    /// succeeded, so an unauthenticated flood cannot starve the legitimate
    /// hooks' allowance.
    ///
    /// Resolving the window ahead of the comparison lets an unauthenticated
    /// caller tell a live `window_id` from an unknown one. That is acceptable:
    /// a `window_id` is only a matching key, not a secret, and authentication
    /// is carried solely by that window's own token (documented in
    /// `docs/mcp-setup.md`).
    async fn handle_status_event(
        &self,
        outbound: &Outbound,
        peer: Option<&PeerProcess>,
        token: &str,
        source: &str,
        status: WindowStatus,
        window_id: Option<&str>,
    ) {
        let door = HookDoor {
            name: "status_event",
            refused: RefusalAnswer::Error,
            registers_wait: false,
        };
        let Some(entry) = self
            .authenticate_window(outbound, door, peer, token, window_id)
            .await
        else {
            return;
        };
        if let Some(refusal) =
            self.apply_status_event(&entry, Some(source), status, Said::default())
        {
            outbound.reply(&refusal);
        }
    }

    /// Charges the event budget, checks `source` (a request that carries none
    /// passes `None`) and records `status`, with what the hook `said` about
    /// it, on the authenticated `entry`.
    /// Returns the refusal to answer with, or `None` when the status was
    /// recorded. A report over the budget still takes back the words the
    /// window has for its status, since it may name a newer question.
    fn apply_status_event(
        &self,
        entry: &WindowEntry,
        source: Option<&str>,
        status: WindowStatus,
        said: Said,
    ) -> Option<DaemonMessage> {
        if !self.charge_status_event_budget() {
            entry.withdraw_said(status);
            return Some(error_msg(
                "rate_limited",
                "status_event rate limit exceeded; the event was discarded",
            ));
        }
        if source.is_some_and(|source| !is_valid_source(source)) {
            return Some(error_msg(
                "invalid_argument",
                "source must match [a-z0-9_-]{1,64}",
            ));
        }
        if is_confirmed_exited(entry) {
            return Some(child_exited_msg());
        }
        // The detector is torn down on `Exited`, so losing it is the same
        // condition as the state check above, observed one step later.
        (!entry.record_status_event_saying(status, said)).then(child_exited_msg)
    }

    /// Resolves the window a hook's request (`door` names it) speaks for,
    /// answering the refusal itself when it cannot: the token's shape is
    /// checked first, then the window is resolved, then the candidate is
    /// compared against that window's own token. See
    /// [`IpcServer::handle_status_event`] for why this order.
    ///
    /// A child may speak as soon as it is spawned, before its open has
    /// registered it, so the window is resolved the same way `identify` does:
    /// by waiting for an open in progress to finish. Likewise a window being
    /// taken back is listed before its holder returns its token, so the check
    /// waits for the take-back to end. Nothing is answered when the peer
    /// leaves first.
    ///
    /// The one place a door is admitted, last: only a request whose
    /// credentials hold and whose `peer` is in the window's tree is judged
    /// ([`Credentialed::past_overlay`]).
    ///
    /// A door admitted is the window's CLI answering an ask to wait again
    /// ([`crate::inbox::Inbox::ask_due`]), so an ask that stood is taken back
    /// and the window's agent looks again; a door that registers a wait takes
    /// it back as it registers, after this. A window never asked is not
    /// woken: its agent would race the door for what waits.
    async fn authenticate_window(
        &self,
        outbound: &Outbound,
        door: HookDoor,
        peer: Option<&PeerProcess>,
        token: &str,
        window_id: Option<&str>,
    ) -> Option<Arc<WindowEntry>> {
        let window = self
            .verify_credentials(outbound, door, peer, token, window_id)
            .await?;
        match window.past_overlay() {
            Ok(entry) => {
                // An authenticated door request is a moment to place the copy if it
                // is not there.
                crate::config::kick(&self.config);
                if !door.registers_wait && entry.inbox().clear_ask() {
                    entry.wake_notice_agent();
                }
                Some(entry)
            }
            Err(pending) => {
                outbound.reply(&door.refused.answer(pending.message()));
                None
            }
        }
    }

    /// Resolves the window a request (`door` names it) presents the
    /// credentials of, answering the refusal itself when they do not hold:
    /// the token's shape first, then the window, then that window's own
    /// token, then whether `peer` is in the window's tree. See
    /// [`IpcServer::authenticate_window`] for when the window is resolved.
    async fn verify_credentials(
        &self,
        outbound: &Outbound,
        door: HookDoor,
        peer: Option<&PeerProcess>,
        token: &str,
        window_id: Option<&str>,
    ) -> Option<Credentialed> {
        let HookDoor {
            name: door,
            refused,
            ..
        } = door;
        let auth_failed = || {
            error_msg(
                "auth_failed",
                &format!("{door} token is missing or does not match"),
            )
        };
        if !StatusToken::is_well_formed(token) {
            tracing::warn!("rejected a {door} carrying a malformed auth token");
            outbound.reply(&auth_failed());
            return None;
        }
        let Some(target) = window_id else {
            outbound.reply(&error_msg(
                "invalid_argument",
                &format!("{door} requires window_id"),
            ));
            return None;
        };
        let Some(entry) = self.registry.get_after_open(target).await else {
            outbound.reply(&window_not_found_msg());
            return None;
        };
        let verified = verify_once_settled(&entry, door, token, outbound).await?;
        if !verified {
            tracing::warn!(
                window_id = %entry.window_id(),
                "rejected a {door} carrying a token that is not this window's"
            );
            outbound.reply(&auth_failed());
            return None;
        }
        // Served by the window registered now: one taken back without a row
        // is replaced, while its token settles, by the window its values built.
        let Some(current) = self.registry.get(entry.window_id()) else {
            outbound.reply(&window_not_found_msg());
            return None;
        };
        match self.lineage.judge(current, peer).await {
            Ok(window) => Some(window),
            Err(lineage) => {
                outbound.reply(&refused.answer(lineage.message()));
                None
            }
        }
    }

    /// Answers `build_launch_overlay`: builds the launch overlay of the window
    /// whose credentials the overlay door presents from what its environment
    /// holds, by the window's own profile and the rule a window run directly
    /// is built by, and hands it back once the window keeps that it was made.
    /// The one request a window's credentials serve before that.
    async fn handle_build_launch_overlay(
        &self,
        outbound: &Outbound,
        peer: Option<&PeerProcess>,
        (window_id, token): (&str, &str),
        facts: crate::launch_overlay::OverlayFacts,
    ) {
        let door = HookDoor {
            name: "build_launch_overlay",
            refused: RefusalAnswer::Error,
            registers_wait: false,
        };
        let Some(window) = self
            .verify_credentials(outbound, door, peer, token, Some(window_id))
            .await
        else {
            return;
        };
        let door = window.for_overlay_door();
        let Some(spec) = door.spec() else {
            outbound.reply(&error_msg(
                "invalid_state",
                "the window's profile declares no launch overlay",
            ));
            return;
        };
        let built = crate::launch_overlay::build_overlay(spec, &facts);
        for left_out in &built.left_out {
            tracing::warn!(
                window_id = door.window_id(),
                reason = left_out,
                "part of the user's settings is left out of the window's launch overlay; the \
                 window's credentials are kept from its tools all the same"
            );
        }
        if door.keep_made().await.is_err() {
            tracing::warn!(
                window_id = door.window_id(),
                "the window could not keep that its launch overlay was made; its launch does not \
                 start the CLI"
            );
            outbound.reply(&error_msg(
                "internal",
                "the window could not keep that its launch overlay was made",
            ));
            return;
        }
        outbound.reply(&DaemonMessage::LaunchOverlay {
            overlay: built.text,
        });
    }

    /// Takes one token from the daemon-wide `StatusEvent` bucket,
    /// reporting whether the event may proceed.
    ///
    /// The guard is confined to this call so it is never held across an
    /// `await`; a poisoned lock is recovered rather than propagated, because a
    /// bucket left mid-update is still a usable throttle and losing the limiter
    /// entirely would be the worse failure.
    fn charge_status_event_budget(&self) -> bool {
        let mut bucket = self
            .rate_bucket
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        bucket.try_acquire(std::time::Instant::now())
    }

    /// Writes structured input (`key`, `text`, `paste`, `pointer`, `wheel`,
    /// `focus`) to the attached window's PTY as the bytes its child's modes
    /// call for, or applies it to this connection's view when it is not the
    /// child's to see: a selecting pointer, a wheel that moves the view,
    /// Shift+PageUp / Shift+PageDown. The attach gate is the authorization
    /// step for the interactive path and is never relaxed: an unattached
    /// connection cannot reach any PTY. A view action also applies on a
    /// window whose child exited. Answers only on failure.
    async fn handle_structured_input(
        &self,
        outbound: &Outbound,
        state: &mut ConnectionState,
        msg: &ClientMessage,
    ) {
        let Some(entry) = attached_or_refuse(outbound, state) else {
            return;
        };
        let input = entry.session().input_state();
        if let Some(action) = view_action(msg, input) {
            if let Err(message) = check_input_bounds(msg) {
                outbound.reply(&error_msg("invalid_argument", message));
                return;
            }
            entry.session().view_op(action.into_op());
            return;
        }
        if is_exited_for_pty_write(&entry) {
            outbound.reply(&child_exited_msg());
            return;
        }
        if let Err(message) = check_input_bounds(msg) {
            outbound.reply(&error_msg("invalid_argument", message));
            return;
        }
        // The view's focus is not the child's to see as it stands: the daemon
        // tells the child the focus it should hold (see
        // `PtySession::set_view_focus`).
        if let ClientMessage::Focus { focused } = msg {
            entry.session().set_view_focus(*focused);
            return;
        }
        let Some(write) = ClientWrite::from_message(msg, input) else {
            return;
        };
        // A move with no button held carries no key or button: it goes out
        // as a report, ordered with the writes.
        if is_report_without_input(msg) {
            entry.session().send_report(write.bytes().to_vec());
            return;
        }
        // As with xterm.js `scrollOnUserInput`, typing or pasting brings the view
        // back to the live screen; reports (focus, pointer, wheel) do not.
        if matches!(
            msg,
            ClientMessage::Key(_) | ClientMessage::Text { .. } | ClientMessage::Paste { .. }
        ) {
            entry.session().view_op(HolderViewOp::ToBottom);
        }
        let written = entry
            .write_client_input(&write, InputOrigin::Interactive)
            .await;
        if written.is_err() {
            outbound.reply(&error_msg("internal", "failed to write input to the PTY"));
        }
    }

    /// Resizes the attached window's model and PTY, and tells its detector.
    /// Attach-gated exactly like structured input.
    async fn handle_resize(
        &self,
        outbound: &Outbound,
        state: &mut ConnectionState,
        cols: u16,
        rows: u16,
    ) {
        let Some(entry) = state.attached_entry() else {
            outbound.reply(&error_msg(
                "not_attached",
                "client is not attached to a window",
            ));
            return;
        };
        if is_exited_for_pty_write(&entry) {
            outbound.reply(&child_exited_msg());
            return;
        }
        // Out-of-range is invalid_argument, not a disconnect, and is never
        // clamped.
        if !yagura_protocol::window_size_within_limit(cols, rows) {
            outbound.reply(&size_out_of_range_msg());
            return;
        }
        // Armed after argument validation (so an invalid-argument train never
        // holds the attribution gate open) and before the PTY resize call (so
        // the redraw it produces cannot race ahead of the arm).
        entry.notify_resize_started();
        if entry.session().resize(cols, rows).await.is_err() {
            outbound.reply(&error_msg("internal", "failed to resize the PTY"));
            return;
        }
        // Detection reads the resized copy itself; it only learns whether
        // the resize had to rebuild the model.
        entry.propagate_resize();
    }
}

/// Reads the `lost` windows through the store's read-only port
/// (`open_readonly` + `read_lost_windows`).
///
/// Blocking: SQLite work only, run inside `spawn_blocking`.
fn read_lost_windows(db_path: &Path) -> Result<LostWindows, StoreError> {
    let conn = store::open_readonly(db_path)?;
    store::read_lost_windows(&conn)
}

/// The name of a restore candidate when neither its saved name nor its
/// command's name passes the window-name rule. Not the old window's id: the
/// new window gets another, and its mark would sit beside a name that reads
/// as a different window's id.
const RESTORED_NAME_FALLBACK: &str = "window";

/// Converts one stored row into its wire form: a field mapping, except that
/// the saved name is settled under the current window-name rule so the GUI
/// can open the candidate with it. The store's row type stays free of the
/// protocol crate, and the protocol's candidate stays free of the store's
/// own bounds.
fn to_restore_candidate(row: LostWindow) -> RestoreCandidate {
    let name = settled_saved_name(
        &row.name,
        row.command.first().map(String::as_str),
        RESTORED_NAME_FALLBACK,
    );
    RestoreCandidate {
        position: row.position,
        command: row.command,
        cwd: row.cwd,
        name,
        vendor: row.vendor,
        detection: row.detection,
        layout_json: row.layout_json,
        profile: row.profile,
        model: row.model,
        effort: row.effort,
        role: row.role,
    }
}

/// Converts one enumerated profile into its wire form. A pure field mapping,
/// mirroring [`to_restore_candidate`]: `cwd` becomes a `String` since the
/// daemon's own `PathBuf` has no portable wire representation.
fn to_profile_info(entry: crate::profile::ProfileEntry) -> ProfileInfo {
    ProfileInfo {
        id: entry.id,
        display_name: entry.display_name,
        detection: entry.detection,
        detection_warning: entry.detection_warning,
        cwd: entry.cwd.map(|path| path.to_string_lossy().into_owned()),
        command: entry.command,
        available: entry.available,
        unavailable_reason: entry.unavailable_reason,
        model: entry.model,
        effort: entry.effort,
        enabled: entry.enabled,
        unavailable_kind: entry.unavailable_kind,
        unavailable_guidance: entry.unavailable_guidance,
        limits: entry.limits,
        takes_role: entry.takes_role,
        takes_launch_prompt: entry.takes_launch_prompt,
        launch_args: entry.launch_args,
    }
}

/// The candidates of one answer, each with the identity of its row.
struct Budgeted {
    /// The candidates that fit, in ascending `position` order.
    kept: Vec<(i64, RestoreCandidate)>,
    /// The rows of candidates that cannot be serialized, which no answer can
    /// carry.
    unreturnable: Vec<i64>,
}

/// Keeps the trailing candidates whose summed JSON byte length stays within
/// [`RESTORE_REPLY_BUDGET_BYTES`], each with its row's `opened_seq` so what is
/// kept and what is marked as offered come from one list.
///
/// `candidates` arrives in ascending `position` order and is filled from its
/// end, so the kept part is always a contiguous high-position suffix, still in
/// ascending order: the restore UI shows the windows that were opened most
/// recently rather than an arbitrary subset. A candidate that cannot be
/// serialized at all (not reachable for the `String`-only shape, kept so a
/// future field type cannot turn into a panic) is left out the same way, and
/// its identity is returned. Either kind of loss warns once for the whole
/// call.
fn within_reply_budget(candidates: Vec<(i64, RestoreCandidate)>) -> Budgeted {
    let mut kept = Vec::with_capacity(candidates.len());
    let mut unreturnable = Vec::new();
    let mut used = 0usize;
    let mut dropped = false;
    for (opened_seq, candidate) in candidates.into_iter().rev() {
        let Ok(encoded) = serde_json::to_string(&candidate) else {
            dropped = true;
            unreturnable.push(opened_seq);
            continue;
        };
        used = used.saturating_add(encoded.len());
        if used > RESTORE_REPLY_BUDGET_BYTES {
            dropped = true;
            break;
        }
        kept.push((opened_seq, candidate));
    }
    kept.reverse();
    if dropped {
        tracing::warn!(
            kept = kept.len(),
            "truncated the restore candidates to stay within the reply budget"
        );
    }
    Budgeted { kept, unreturnable }
}

/// The `child_exited` gate: the window's confirmed status is the single
/// source of truth.
fn is_confirmed_exited(entry: &WindowEntry) -> bool {
    entry.current_status() == WindowStatus::Exited
}

fn is_report_without_input(msg: &ClientMessage) -> bool {
    match msg {
        ClientMessage::Pointer(pointer) => {
            pointer.kind == PointerKind::Move && pointer.button == PointerButton::None
        }
        _ => false,
    }
}

/// The `child_exited` gate for the interactive PTY paths (structured input
/// and `resize`), which additionally honour the PTY's own exit observation as a
/// secondary fail-safe: it becomes true immediately, while the confirmed
/// status only follows after debounce.
fn is_exited_for_pty_write(entry: &WindowEntry) -> bool {
    is_confirmed_exited(entry) || entry.session().exit_status().is_some()
}

/// Awaits the next confirmed status change if `rx` is `Some`; otherwise never
/// resolves (which is how an unattached connection is excluded).
async fn recv_status(
    rx: &mut Option<broadcast::Receiver<StatusReport>>,
) -> Result<StatusReport, broadcast::error::RecvError> {
    match rx {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

/// Awaits a supersede notification if `rx` is `Some`; otherwise never
/// resolves.
async fn recv_kick(rx: &mut Option<oneshot::Receiver<()>>) {
    match rx {
        Some(receiver) => {
            let _ = receiver.await;
        }
        None => std::future::pending().await,
    }
}

/// The window this connection is attached to, or `None` after refusing the
/// request with `not_attached`.
fn attached_or_refuse(outbound: &Outbound, state: &ConnectionState) -> Option<Arc<WindowEntry>> {
    let entry = state.attached_entry();
    if entry.is_none() {
        outbound.reply(&error_msg(
            "not_attached",
            "client is not attached to a window",
        ));
    }
    entry
}

/// What structured input does to the view instead of reaching the child.
enum ViewAction {
    Page(ViewPage),
    Select(PointerInput),
    Scroll(i32),
}

impl ViewAction {
    /// The operation the window's holder applies to its view.
    fn into_op(self) -> HolderViewOp {
        match self {
            Self::Page(page) => HolderViewOp::Page {
                up: page == ViewPage::Up,
            },
            Self::Select(pointer) => HolderViewOp::Select { pointer },
            Self::Scroll(lines) => HolderViewOp::Scroll { lines },
        }
    }
}

/// The view action `msg` is for a window in `input`, if it is one: a key that
/// pages the view, a pointer event that selects, a wheel that moves the
/// view. A pointer or wheel event off the screen is none.
fn view_action(msg: &ClientMessage, input: InputState) -> Option<ViewAction> {
    let modes = input.modes;
    match msg {
        ClientMessage::Key(key) => input_encode::view_page(key).map(ViewAction::Page),
        ClientMessage::Pointer(pointer)
            if input.contains_cell(pointer.cell.col, pointer.cell.row) =>
        {
            matches!(
                input_encode::encode_pointer(pointer, modes),
                PointerOutcome::Select
            )
            .then_some(ViewAction::Select(*pointer))
        }
        ClientMessage::Wheel(wheel) if input.contains_cell(wheel.cell.col, wheel.cell.row) => {
            match input_encode::encode_wheel(wheel, modes) {
                // The wheel's negative is up; the view's positive is back
                // into the history.
                WheelOutcome::ScrollView { lines } => {
                    Some(ViewAction::Scroll(lines.saturating_neg()))
                }
                WheelOutcome::Write(_) => None,
            }
        }
        _ => None,
    }
}

/// Encodes one [`DaemonMessage`] into its wire frame (LPJF).
fn encode_frame(msg: &DaemonMessage) -> Vec<u8> {
    frame_encode(&encode_daemon_message(msg))
}

/// A push's frame: the [`DaemonMessage`] of the same kind, with no
/// `correlation_id`.
fn encode_push(push: DaemonPush) -> Vec<u8> {
    encode_frame(&DaemonMessage::from(push))
}

/// Whether `token` is `entry`'s, checked once the window's token is settled
/// (a window being taken back has it only once its take-back ends); `None`
/// when the peer closed the connection while the token was still to come.
async fn verify_once_settled(
    entry: &WindowEntry,
    door: &str,
    token: &str,
    outbound: &Outbound,
) -> Option<bool> {
    // A settled token is checked at once, with nothing to wait for.
    if !entry.token_pending() {
        return Some(entry.verify_status_token(token));
    }
    tracing::info!(
        window_id = %entry.window_id(),
        door,
        "the request waits for the window's take-back to settle its token"
    );
    tokio::select! {
        biased;
        verified = entry.verify_status_token_once_settled(token) => Some(verified),
        () = outbound.gone() => None,
    }
}

/// Bytes a connection may have buffered ahead while one frame is handled: a
/// whole largest frame with its length prefix.
const READ_AHEAD_LIMIT: usize = yagura_protocol::MAX_FRAME_BODY_LEN + 4;

/// Runs `handling` to its end while still reading the connection, so a
/// handler waiting without a bound learns from [`ConnectionOutbound::gone`] that the
/// peer has closed it. `handling` is never cut short; what is read is kept in
/// `read_buf` for the frames after. Reading pauses at [`READ_AHEAD_LIMIT`].
async fn handle_while_reading<R: tokio::io::AsyncRead + Unpin>(
    handling: impl Future<Output = FrameOutcome>,
    reader: &mut R,
    read_buf: &mut Vec<u8>,
    chunk: &mut [u8],
    connection: &ConnectionOutbound,
) -> FrameOutcome {
    tokio::pin!(handling);
    let mut open = true;
    loop {
        tokio::select! {
            outcome = &mut handling => return outcome,
            read = reader.read(chunk), if open && read_buf.len() < READ_AHEAD_LIMIT => {
                match read {
                    Ok(0) | Err(_) => {
                        open = false;
                        connection.mark_gone();
                    }
                    Ok(n) => read_buf.extend_from_slice(&chunk[..n]),
                }
            }
        }
    }
}

/// Writes one connection's queued frames out, in order.
///
/// This is the only place that blocks on the client's read pace. It owns the
/// write half exclusively, so the connection task can keep reading while a
/// write is stalled -- the property that breaks the read/write deadlock (see
/// [`ConnectionOutbound`]).
///
/// The loop ends when the daemon has decided to close the connection
/// (`closing`) or every sender is dropped, and the queue is drained (so the
/// last frames -- e.g. `superseded` -- are still flushed), or at the first
/// write error. A write error also closes the queue, so the connection task
/// observes the dead peer instead of queueing frames nobody will read.
async fn write_loop<S: AsyncWrite>(
    mut writer: WriteHalf<S>,
    mut rx: mpsc::Receiver<Vec<u8>>,
    closing: Arc<Notify>,
) {
    loop {
        let frame = tokio::select! {
            frame = rx.recv() => frame,
            () = closing.notified() => {
                rx.close();
                rx.recv().await
            }
        };
        let Some(frame) = frame else { return };
        if writer.write_all(&frame).await.is_err() {
            rx.close();
            return;
        }
    }
}

/// Milliseconds since the Unix epoch, saturating to `u64::MAX` on overflow and
/// `0` on a clock set before the epoch: it only orders and displays records.
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// The refusal of a request only the approver may make, shared so every such
/// request is refused in the same words. It takes the refusal
/// [`control::require_approver`] gave, so a handler cannot refuse without
/// that one decision.
fn approver_only_msg(_: control::NotApprover) -> DaemonMessage {
    error_msg("auth_failed", control::APPROVER_ONLY_TEXT)
}

fn error_msg(code: &str, message: &str) -> DaemonMessage {
    DaemonMessage::Error {
        code: code.to_string(),
        message: message.to_string(),
        rejected_argument: None,
    }
}

/// [`crate::profile::ProfileLaunchError`] as the wire code the three
/// profile-addressed launch paths (`open_window_from_profile`,
/// `open_task_window`, `send_handoff`) send through
/// [`IpcServer::plan_from_profile`]: `UnknownProfile` is `profile_not_found`,
/// `Disabled` is `profile_disabled`, `Unavailable` is `profile_unavailable`
/// carrying the listing's reason, every other variant a caller mistake
/// reported as `invalid_argument`.
fn profile_launch_error_msg(err: &crate::profile::ProfileLaunchError) -> DaemonMessage {
    match err {
        crate::profile::ProfileLaunchError::UnknownProfile => {
            error_msg("profile_not_found", &err.to_string())
        }
        crate::profile::ProfileLaunchError::Disabled => {
            error_msg("profile_disabled", &err.to_string())
        }
        crate::profile::ProfileLaunchError::Unavailable(_) => {
            error_msg("profile_unavailable", &err.to_string())
        }
        _ => error_msg("invalid_argument", &err.to_string()),
    }
}

/// The single answer given for a `window_id` the daemon does not know,
/// including one that has already been evicted.
fn window_not_found_msg() -> DaemonMessage {
    error_msg("window_not_found", "no window with the requested window_id")
}

/// The single answer given for an operation aimed at a window whose child has
/// already exited.
fn child_exited_msg() -> DaemonMessage {
    error_msg("child_exited", "child process has exited")
}

/// Why a window that would be handed a request at launch is refused when its
/// profile declares no way to hand one over.
const NO_LAUNCH_PROMPT_MESSAGE: &str = "this profile declares no launch_prompt in its [delivery] \
     table, so a request cannot be handed to its CLI at launch: to run a command, open a window \
     with it (open_window's command)";

/// Translates a control primitive's failure into its client-facing answer.
///
/// The error's own payload is a write-failure summary meant for a log line;
/// the client is told only that the operation failed internally, so no OS
/// error text ever crosses the protocol boundary.
fn control_error_msg(err: &ControlError) -> DaemonMessage {
    // Matched exhaustively (no `_` arm) so a new failure mode must be given a
    // client-facing kind rather than silently inheriting one.
    match err {
        ControlError::ChildExited => child_exited_msg(),
        ControlError::WriteFailed(summary) => {
            tracing::warn!(error = %summary, "control operation failed");
            error_msg("internal", "the control operation failed")
        }
    }
}

/// Whether this connection may become an approver: the daemon was told which
/// executable an approver runs as, the peer's own executable was resolved
/// when the connection was accepted, and the two are the same path.
///
/// Both sides were canonicalized once already -- `--approver-exe` at startup
/// and the peer's path at capture time -- so this is a plain comparison with
/// no filesystem access. An unconfigured `--approver-exe` or an unresolvable
/// peer therefore denies (fail-closed).
fn approver_allowed(state: &ConnectionState, config: &DaemonConfig) -> bool {
    match (
        config.approver_exe.as_deref(),
        state.peer_executable.as_deref(),
    ) {
        (Some(configured), Some(peer)) => configured == peer,
        _ => false,
    }
}

/// A hook door's request in a window's name, as [`IpcServer::authenticate_window`]
/// judges it.
#[derive(Clone, Copy)]
pub(super) struct HookDoor {
    /// The door, as its refusals name it.
    pub(super) name: &'static str,
    /// How a request refused although its credentials hold is answered: one
    /// from outside the window's tree, or one in the name of a window whose
    /// launch overlay has not been made.
    pub(super) refused: RefusalAnswer,
    /// Whether the door registers a wait once admitted.
    pub(super) registers_wait: bool,
}

impl HookDoor {
    /// A door whose output the CLI reads, which a refusal leaves silent.
    pub(super) fn new(name: &'static str) -> Self {
        Self {
            name,
            refused: RefusalAnswer::Silence,
            registers_wait: false,
        }
    }

    /// The door, which registers a wait once admitted when `registers_wait`.
    pub(super) fn registering_wait(self, registers_wait: bool) -> Self {
        Self {
            registers_wait,
            ..self
        }
    }
}

/// How a door answers a request refused although its credentials hold.
#[derive(Clone, Copy)]
pub(super) enum RefusalAnswer {
    /// As a door with nothing to do: it prints nothing and succeeds.
    Silence,
    /// With the refusal's error.
    Error,
}

impl RefusalAnswer {
    /// The answer to a request refused with `error`.
    fn answer(self, error: DaemonMessage) -> DaemonMessage {
        match self {
            Self::Silence => crate::inbox::silence(),
            Self::Error => error,
        }
    }
}

/// A window whose credentials a request presented and the daemon verified,
/// from a process in the window's tree. What they serve is decided here
/// alone: a request reaches the window only once they speak for it
/// ([`Credentialed::past_overlay`]), except the overlay door's, the one
/// request that makes them do so ([`Credentialed::for_overlay_door`]).
mod credentialed {
    use std::sync::Arc;
    use std::time::Instant;

    use tokio::sync::Semaphore;
    use yagura_os::ProcessStart;
    use yagura_os::window_lineage::{LineageVerdict, Refusal, judge_peer};

    use super::{OverlayPending, PeerProcess, error_msg};
    use crate::launch_overlay::LaunchOverlaySpec;
    use crate::window::WindowEntry;
    use crate::window_table::RowUnwritten;
    use yagura_protocol::DaemonMessage;

    /// The log line of a request refused for not coming from its window's
    /// tree.
    const LINEAGE_REFUSED: &str = "refusing a request in a window's name from outside \
        the window's own process tree; a window's hooks and MCP bridge run under its CLI";

    /// Judges whether a request in a window's name comes from the window's
    /// tree: the only maker of a [`Credentialed`].
    pub(super) struct LineageGate {
        /// Admits the judgments, each on a blocking thread; sized like the
        /// daemon's windows.
        reads: Semaphore,
        /// This daemon's process id.
        daemon_pid: u32,
        /// This daemon's start; `None` when it could not be read, and then no
        /// peer is taken for the daemon itself.
        daemon_start: Option<ProcessStart>,
    }

    impl LineageGate {
        pub(super) fn new(max_windows: usize) -> Self {
            let daemon_pid = std::process::id();
            let read = yagura_os::process_start(daemon_pid);
            let daemon_start = read.as_ref().ok().and_then(Option::clone);
            if daemon_start.is_none() {
                tracing::warn!(
                    error = read.err().map(tracing::field::display),
                    "the daemon could not read its own start; requests in a window's name \
                     that the daemon relays itself are refused"
                );
            }
            Self {
                reads: Semaphore::new(max_windows),
                daemon_pid,
                daemon_start,
            }
        }

        /// Whether `peer` is this daemon: the one process a window's tree
        /// takes in that is not in it. Its ancestors are not.
        fn is_daemon(&self, peer: &PeerProcess) -> bool {
            peer.pid == self.daemon_pid && self.daemon_start.as_ref() == Some(&peer.start)
        }

        /// `entry`, whose own token the request presented, once `peer`, the
        /// process the request came from as captured when its connection was
        /// accepted, is judged a member of the window's tree: the window's
        /// child the holder named with its start, a process it started, or
        /// (Unix) one in its session. Whatever cannot be judged is refused.
        ///
        /// # Errors
        ///
        /// Returns [`LineageRefused`] when the peer is not known, the window
        /// has no child named with its start, the judgment could not run, or
        /// the peer is not a member.
        pub(super) async fn judge(
            &self,
            entry: Arc<WindowEntry>,
            peer: Option<&PeerProcess>,
        ) -> Result<Credentialed, LineageRefused> {
            let Some(peer) = peer else {
                return Err(refuse(
                    &entry,
                    None,
                    "the requester's process could not be named",
                ));
            };
            if self.is_daemon(peer) {
                return Ok(Credentialed(entry));
            }
            let Some((anchor_pid, anchor_start)) = entry.session().child_anchor() else {
                return Err(refuse(
                    &entry,
                    Some(peer),
                    "the window's holder named no running child with its start",
                ));
            };
            let Ok(_permit) = self.reads.acquire().await else {
                return Err(refuse(
                    &entry,
                    Some(peer),
                    "the judgment could not be admitted",
                ));
            };
            let (pid, start) = (peer.pid, peer.start.clone());
            let daemon_pid = self.daemon_pid;
            let begun = Instant::now();
            let verdict = tokio::task::spawn_blocking(move || {
                judge_peer((pid, &start), (anchor_pid, &anchor_start), daemon_pid)
            })
            .await;
            tracing::debug!(
                window_id = entry.window_id(),
                elapsed_us = u64::try_from(begun.elapsed().as_micros()).unwrap_or(u64::MAX),
                "judged whether a request comes from the window's tree"
            );
            match verdict {
                Ok(LineageVerdict::Member) => Ok(Credentialed(entry)),
                Ok(LineageVerdict::NotMember(refusal)) => {
                    Err(refuse(&entry, Some(peer), refusal_reason(refusal)))
                }
                Err(_) => Err(refuse(&entry, Some(peer), "the judgment did not finish")),
            }
        }
    }

    /// Logs a refusal of a request in `entry`'s name from `peer` for
    /// `reason`: the first for the window as a warning, every later one at
    /// debug. Each names the peer's id and executable, when captured.
    fn refuse(entry: &WindowEntry, peer: Option<&PeerProcess>, reason: &str) -> LineageRefused {
        let window_id = entry.window_id();
        let peer_pid = peer.map(|peer| peer.pid);
        let peer_executable = peer.map(|peer| tracing::field::display(peer.executable.display()));
        if entry.first_lineage_note() {
            tracing::warn!(
                window_id,
                peer_pid,
                peer_executable,
                reason,
                "{LINEAGE_REFUSED}"
            );
        } else {
            tracing::debug!(
                window_id,
                peer_pid,
                peer_executable,
                reason,
                "{LINEAGE_REFUSED}"
            );
        }
        LineageRefused
    }

    fn refusal_reason(refusal: Refusal) -> &'static str {
        match refusal {
            Refusal::ReachedDaemon => "the requester's lineage reached the daemon first",
            Refusal::NoParent => "the requester's lineage ended before the window's child",
            Refusal::TooDeep => "the window's child is too many steps above the requester",
            Refusal::PeerChanged => "the requester is not the process that connected",
            Refusal::AnchorEnded => "the window's child has ended",
            Refusal::Unreadable => "the requester's lineage could not be read",
            Refusal::Inverted => "the requester's lineage has a creator younger than its child",
        }
    }

    /// A request refused although it holds its window's credentials, for not
    /// coming from the window's tree.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct LineageRefused;

    impl LineageRefused {
        /// The error a refused request is answered with. Not a credential
        /// failure: the requester holds the window's credentials.
        pub(super) fn message(self) -> DaemonMessage {
            error_msg(
                "lineage_refused",
                "the request does not come from the window's own process tree",
            )
        }
    }

    pub(super) struct Credentialed(Arc<WindowEntry>);

    impl Credentialed {
        pub(super) fn window_id(&self) -> &str {
            self.0.window_id()
        }

        /// The profile the window was opened from, when a claim must
        /// declare it.
        pub(super) fn named_profile(&self) -> Option<&str> {
            self.0.named_profile()
        }

        /// The window, unless its profile declares a launch overlay that was
        /// not made: until it is, its CLI may hand the credentials to its
        /// tools, which must not speak for the window.
        pub(super) fn past_overlay(self) -> Result<Arc<WindowEntry>, OverlayPending> {
            let entry = self.0;
            if !entry.overlay_pending() {
                return Ok(entry);
            }
            if entry.first_overlay_note() {
                tracing::warn!(
                    window_id = entry.window_id(),
                    "refusing a request in the name of a window whose launch overlay has not \
                     been made; its launch statement runs the overlay door before the CLI \
                     starts and hands the CLI the overlay"
                );
            } else {
                tracing::debug!(
                    window_id = entry.window_id(),
                    "refusing a request in the name of a window whose launch overlay has not \
                     been made"
                );
            }
            Err(OverlayPending)
        }

        /// The window, for its overlay door's request.
        pub(super) fn for_overlay_door(self) -> OverlayDoor {
            OverlayDoor(self.0)
        }
    }

    /// A window as its overlay door's request reaches it: what its overlay is
    /// built by, and keeping that it was made.
    pub(super) struct OverlayDoor(Arc<WindowEntry>);

    impl OverlayDoor {
        pub(super) fn window_id(&self) -> &str {
            self.0.window_id()
        }

        pub(super) fn spec(&self) -> Option<&LaunchOverlaySpec> {
            self.0.launch_overlay()
        }

        pub(super) async fn keep_made(&self) -> Result<(), RowUnwritten> {
            self.0.keep_overlay_made().await
        }
    }
}

use credentialed::Credentialed;

/// A request presenting a window's credentials, refused although they hold
/// because the window's launch overlay has not been made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverlayPending;

impl OverlayPending {
    /// The error a refused request is answered with. Not a credential
    /// failure: the requester holds the window's credentials.
    fn message(self) -> DaemonMessage {
        error_msg(
            "launch_overlay_pending",
            "the window's launch overlay has not been made, so its credentials do not speak for \
             it",
        )
    }
}

fn reject_identify(outbound: &Outbound, state: &mut ConnectionState) -> FrameOutcome {
    state.identify_failures = state.identify_failures.saturating_add(1);
    if state.identify_failures == 1 {
        // One line per connection: a client retrying in a loop must not be
        // able to flood the log with its own failures.
        tracing::warn!("rejecting an identify whose credential does not match the target window");
    }
    outbound.reply(&error_msg("auth_failed", IDENTIFY_AUTH_FAILED_MESSAGE));
    if state.identify_failures >= IDENTIFY_FAILURE_LIMIT {
        FrameOutcome::Disconnect
    } else {
        FrameOutcome::Continue
    }
}

/// Names each message's parcel in its window's inbox.
static NEXT_MESSAGE_PARCEL: AtomicU64 = AtomicU64::new(1);

/// Puts an approved `send_message` envelope in its window's inbox and answers
/// what became of it ([`answer_deposit`]).
///
/// The permit is taken by value: only a gate can issue one, so no caller can
/// reach this deposit without having passed one.
async fn execute_send_text(
    outbound: &Outbound,
    registry: &WindowRegistry,
    entry: &Arc<WindowEntry>,
    envelope: String,
    sender: Sender,
    _permit: Permit<permit::SendMessage>,
) {
    // Audit trail: the window and the envelope size only. The text itself is
    // never logged, matching the rule that no raw PTY data is logged.
    tracing::info!(
        window_id = %entry.window_id(),
        envelope_len = envelope.len(),
        "accepted send_text"
    );
    let Some(id) = handoff::envelope_id(&envelope) else {
        outbound.reply(&error_msg("internal", "the envelope carries no id"));
        return;
    };
    let key = format!(
        "message:{}:{}",
        registry.boot_nonce(),
        NEXT_MESSAGE_PARCEL.fetch_add(1, Ordering::Relaxed)
    );
    // Unsaved, as a handoff is: a next daemon never hands out an envelope
    // whose sender it cannot answer.
    let parcel = Parcel::new(key, envelope)
        .unsaved()
        .sent_by(id.clone(), sender.clone());
    let answered = match deposit_envelope(registry, entry, parcel, &sender) {
        Ok(tracked) => answer_deposit(entry, tracked, false).await,
        Err(refused) => Err(refused),
    };
    outbound.reply(&match answered {
        Ok(Sent { state, note }) => DaemonMessage::TextSent {
            window_id: entry.window_id().to_string(),
            id,
            state,
            note,
        },
        Err(refusal) => refusal,
    });
}

/// Delivers an approved interrupt by `means` and answers the caller with what
/// was done.
///
/// The permit is taken by value: only a gate can issue one, so no caller can
/// reach the interrupt without having passed one.
async fn execute_interrupt(
    outbound: &Outbound,
    entry: &WindowEntry,
    config: &DaemonConfig,
    means: InterruptMeans,
    _permit: Permit<permit::InterruptWindow>,
) {
    let outcome = match means {
        InterruptMeans::Mark => match entry.turn().mark() {
            Marked::Open => InterruptOutcome::StopRequested,
            Marked::Unobserved => InterruptOutcome::StopRequestedUnconfirmed,
            Marked::NoOpenTurn => InterruptOutcome::NoOpenTurn,
        },
        InterruptMeans::Keys { keys, ends_waits } => {
            let write = keys.map(|keys| {
                let presses: Vec<_> = keys.iter().map(|key| key.press()).collect();
                ClientWrite::from_presses(&presses, entry.session().input_state().modes)
            });
            let (bytes, press) = match &write {
                Some(write) => (write.bytes(), write.press()),
                None => (config.interrupt_bytes.as_slice(), None),
            };
            if let Err(err) = control::interrupt_window(entry, bytes, press).await {
                outbound.reply(&control_error_msg(&err));
                return;
            }
            // The keys take effect at once, so what the window waited for
            // ends with them.
            if ends_waits {
                entry.turn().interrupted_by_keys();
            }
            InterruptOutcome::Interrupted
        }
    };
    outbound.reply(&DaemonMessage::WindowInterrupted {
        window_id: entry.window_id().to_string(),
        outcome,
    });
}

/// How an `interrupt_window` stops its window's CLI, decided by who asks and
/// the `[interrupt]` of the profile the window was launched from.
#[derive(Debug)]
enum InterruptMeans {
    /// Writing keys: the profile's (`None`: the daemon's `interrupt_bytes`,
    /// for a window whose profile declares none). `ends_waits` for an AI's
    /// interrupt, which ends what the window waits for.
    Keys {
        keys: Option<Vec<crate::input_encode::NamedPress>>,
        ends_waits: bool,
    },
    /// Marking the window's open turn.
    Mark,
}

/// The means `origin`'s interrupt of a window whose profile declares
/// `interrupt` takes; `None` when the profile gives an AI none. The user's
/// own interrupt (an approver's) is never refused and puts no mark: it writes
/// the user's keys.
fn interrupt_means(
    interrupt: Option<crate::profile_interrupt::ProfileInterrupt>,
    origin: &RequestOrigin,
) -> Option<InterruptMeans> {
    use crate::profile_interrupt::AiMeans;

    let ai = !matches!(origin, RequestOrigin::Approver);
    let Some(interrupt) = interrupt else {
        return Some(InterruptMeans::Keys {
            keys: None,
            ends_waits: ai,
        });
    };
    if !ai {
        return Some(InterruptMeans::Keys {
            keys: Some(interrupt.user_keys),
            ends_waits: false,
        });
    }
    match interrupt.ai {
        AiMeans::Keys(keys) => Some(InterruptMeans::Keys {
            keys: Some(keys),
            ends_waits: true,
        }),
        AiMeans::Hook(_) => Some(InterruptMeans::Mark),
        AiMeans::None => None,
    }
}

/// The refusal of an AI's interrupt of a window whose profile gives an AI no
/// means to stop its CLI.
fn interrupt_unsupported_msg() -> DaemonMessage {
    error_msg(
        "interrupt_unsupported",
        "the window's profile gives an AI no way to interrupt its CLI; nothing was written",
    )
}

/// What a `wait_for_status` ended by an interrupt of its requester answers.
const WAIT_STOP_REQUESTED: &str = "stop_requested";

/// Terminates an approved window's whole process tree and answers the caller.
///
/// The reply goes out only after [`control::close_window`] has returned, so
/// once the child's exit was observed every later read (`list_windows`,
/// status events) already reports the window `Exited`: the GUI, which drops
/// the pane on this reply without re-querying, never sees it come back. An
/// exit not yet observed is published by the exit watcher when it arrives;
/// the reply does not wait for it.
///
/// The permit is taken by value: only a gate can issue one, so no caller can
/// reach the teardown without having passed one.
async fn execute_close(
    outbound: &Outbound,
    config: &DaemonConfig,
    entry: &WindowEntry,
    request: CloseRequest,
    _permit: Permit<permit::CloseWindow>,
) {
    let CloseRequest { force, closer } = request;
    // Before the window can end by it: its end is told right as it happens.
    if let Some(closer) = &closer {
        entry.closers().add(closer);
    }
    match close_for_cleanup(config, entry, force).await {
        Ok(closed) => {
            if let Some(closer) = &closer {
                entry.withdraw_notice_to(closer);
            }
            if closed.exit.is_err() {
                tracing::warn!(
                    window_id = entry.window_id(),
                    "the child's exit was not observed within the close grace; the window keeps \
                     its status until the exit is reported"
                );
            }
        }
        Err(err) => {
            if let Some(closer) = &closer {
                entry.closers().remove(closer);
            }
            outbound.reply(&control_error_msg(&err));
            return;
        }
    }
    outbound.reply(&DaemonMessage::WindowClosed {
        window_id: entry.window_id().to_string(),
    });
}

/// Terminates a window's process tree and removes its row, so it never
/// becomes a restore candidate, with nobody to answer.
///
/// Shared by the explicit close and by the teardown of a handoff that was
/// never delivered, so a window is retired the same way whoever retires it.
///
/// # Errors
///
/// Returns whatever [`control::close_window`] refused with, in which case
/// nothing was marked closed. The window's row is gone either way: it is
/// removed before the holder is told to end.
async fn close_for_cleanup(
    config: &DaemonConfig,
    entry: &WindowEntry,
    force: bool,
) -> Result<control::Closed, ControlError> {
    let grace = Duration::from_millis(config.close_grace_ms);
    let closed = entry
        .remove_row_then(control::close_window(entry, force, grace))
        .await?;
    entry.mark_closed();
    Ok(closed)
}

/// Names each handoff's parcel, so the one this handoff put in a window's
/// inbox can be withdrawn and no other.
static NEXT_HANDOFF_PARCEL: AtomicU64 = AtomicU64::new(1);

/// Puts a handoff's envelope in its window's inbox and answers what became of
/// it ([`answer_deposit`]): the answer waits only for an attempt the deposit
/// itself started, and nothing is withdrawn once the envelope is in, whatever
/// the requester does.
async fn deliver_handoff(job: DeliveryJob) {
    let DeliveryJob {
        outbound,
        registry,
        entry,
        envelope,
        sender,
        requester,
        slot,
        closed,
        permit: _permit,
        attachment,
    } = job;

    // A requester gone before anything was put in leaves nothing to deliver.
    if let Some(left) = closed.now() {
        drop(slot);
        if left.can_answer() {
            outbound.reply(&send_withdrawn_msg(left));
        }
        return;
    }
    drop(closed);

    // Audit trail: who asked, which window received it, and how long the
    // envelope was. The envelope itself is never logged, matching the rule
    // that no raw PTY data is logged.
    tracing::info!(
        requester = ?requester,
        window_id = %entry.window_id(),
        envelope_len = envelope.len(),
        "accepted send_handoff"
    );
    let Some(id) = handoff::envelope_id(&envelope) else {
        drop(slot);
        outbound.reply(&error_msg("internal", "the envelope carries no id"));
        return;
    };

    let key = format!(
        "handoff:{}:{}",
        registry.boot_nonce(),
        NEXT_HANDOFF_PARCEL.fetch_add(1, Ordering::Relaxed)
    );
    // Before the envelope: its receiver may read at once.
    let mut granted_now = None;
    if let Some(HandoffAttachment { runtime, grant }) = attachment {
        let attachment_id = grant.attachment_id.clone();
        let refusal = match runtime.grant(grant, entry.window_id()).await {
            Ok(GrantOutcome::Granted { new }) => {
                if new {
                    granted_now = Some((runtime, attachment_id));
                }
                None
            }
            Ok(GrantOutcome::NotReadable) => Some(plan::attachment_not_found_msg()),
            // Nothing could bound how long it reads the attachment.
            Ok(GrantOutcome::NoWindowRow) => Some(error_msg(
                "invalid_state",
                "the target window has no row to keep an attachment with",
            )),
            Err(message) => Some(message),
        };
        if let Some(refusal) = refusal {
            drop(slot);
            outbound.reply(&refusal);
            return;
        }
    }

    // A next daemon never hands out an envelope whose sender it cannot
    // answer: the daemon's end withdraws it.
    let parcel = Parcel::new(key.clone(), envelope)
        .unsaved()
        .sent_by(id.clone(), sender.clone());
    let answered = match deposit_envelope(&registry, &entry, parcel, &sender) {
        Ok(tracked) => {
            #[cfg(feature = "fault-injection")]
            if entry.inbox().holds(&key) {
                entry
                    .faults()
                    .reach(crate::fault_point::FaultPoint::HandoffDeposited);
            }
            answer_deposit(&entry, tracked, false).await
        }
        // The envelope never went in, so neither does the row it came with.
        Err(refused) => {
            if let Some((runtime, attachment_id)) = granted_now {
                runtime.drop_reader(&attachment_id, entry.window_id()).await;
            }
            Err(refused)
        }
    };
    tracing::info!(
        requester = ?requester,
        window_id = %entry.window_id(),
        "handoff delivery finished"
    );
    // Given back before the answer, so a caller holding the answer also has
    // its budget back.
    drop(slot);
    outbound.reply(&match answered {
        Ok(Sent { state, note }) => DaemonMessage::HandoffSent {
            window_id: entry.window_id().to_string(),
            opened: false,
            id,
            state,
            note,
            name: Some(entry.name()),
        },
        Err(refusal) => refusal,
    });
}

/// What a sender is answered about an envelope it put in a window's inbox.
struct Sent {
    state: DeliveryState,
    note: Option<String>,
}

/// Puts `parcel`, an envelope `sender` sent, in `entry`'s inbox for
/// [`answer_deposit`].
///
/// A sending window's end withdraws what it left waiting, so one that ended
/// before the envelope went in has it withdrawn here: checked after the
/// deposit, one end or the other always sees the envelope.
///
/// # Errors
///
/// The refusal to answer when the inbox would not take it, or when its
/// sending window ended.
// The error is the wire reply itself, as in `IpcServer::plan_from_profile`.
#[allow(clippy::result_large_err)]
fn deposit_envelope(
    registry: &WindowRegistry,
    entry: &Arc<WindowEntry>,
    parcel: Parcel,
    sender: &Sender,
) -> Result<notice_queue::Tracked, DaemonMessage> {
    let mut deposited = entry.inbox().deposit_tracked(parcel);
    if let Sender::Window(window_id) = sender
        && deposited.end.is_some()
        && !deposited.handed_to_wait
        && !matches!(registry.liveness(window_id), WindowLiveness::Alive(_))
    {
        entry.inbox().withdraw_sent_by(window_id);
        return Err(error_msg(
            "invalid_state",
            "the sending window has ended, so its envelope was withdrawn",
        ));
    }
    let sender_at_bound = deposited.sender_at_bound;
    let handed_to_wait = deposited.handed_to_wait;
    let place = deposited.place.take();
    match notice_queue::after_deposit(registry, entry, deposited) {
        // A parcel taken in always comes with its place.
        Ok(end) => place
            .map(|place| notice_queue::Tracked {
                end,
                handed_to_wait,
                place,
            })
            .ok_or_else(child_exited_msg),
        Err(notice_queue::Refused::Full) if sender_at_bound => Err(sender_bound_msg()),
        Err(notice_queue::Refused::Full) => Err(inbox_full_msg()),
        Err(notice_queue::Refused::Ended) => Err(child_exited_msg()),
    }
}

/// How an attempt the deposit started to hand its parcel over came out.
enum Attempted {
    /// The parcel left the inbox.
    Ended(Result<ParcelEnd, oneshot::error::RecvError>),
    /// The parcel waits in the inbox: nothing carried it, or what carried it
    /// gave it back.
    Waiting,
    /// A door or a push still carries it at the daemon's bound on the
    /// attempt.
    Carried,
}

/// Answers what became of a parcel `tracked` names: `delivered` once the
/// attempt the deposit itself started handed it to the CLI, `queued`
/// otherwise. That attempt is the registered wait the deposit answered
/// (bounded by [`yagura_protocol::DOOR_ANSWER_TIMEOUT`]) or the wake command
/// the window's agent runs for it (bounded by
/// [`notice_queue::WAKE_COMMAND_TIMEOUT`]); with neither, the answer is at
/// once. A bound that runs out leaves the parcel to whatever carries it: it
/// is never taken back.
///
/// # Errors
///
/// The refusal to answer when the parcel ended other than by being handed
/// over.
// The error is the wire reply itself, as in `IpcServer::plan_from_profile`.
#[allow(clippy::result_large_err)]
async fn answer_deposit(
    entry: &WindowEntry,
    tracked: notice_queue::Tracked,
    saved: bool,
) -> Result<Sent, DaemonMessage> {
    let notice_queue::Tracked {
        mut end,
        handed_to_wait,
        mut place,
    } = tracked;
    let bound = if handed_to_wait {
        Some(yagura_protocol::DOOR_ANSWER_TIMEOUT)
    } else if notice_queue::wakes_by_command_now(entry) {
        Some(notice_queue::WAKE_COMMAND_TIMEOUT)
    } else {
        None
    };
    let attempted = match bound {
        Some(bound) => await_attempt(&mut end, &mut place, bound).await,
        None => Attempted::Waiting,
    };
    let carried = match attempted {
        Attempted::Ended(ended) => return ended_answer(ended),
        Attempted::Waiting => false,
        Attempted::Carried => true,
    };
    Ok(Sent {
        state: DeliveryState::Queued,
        note: waiting_note_for(entry, carried, saved),
    })
}

/// Waits, for at most `bound`, for the attempt to hand over the parcel `end`
/// and `place` follow to end: the parcel leaving the inbox, or coming back to
/// waiting after something carried it. A parcel that ends tells how through
/// `end` before its `place` closes.
async fn await_attempt(
    end: &mut oneshot::Receiver<ParcelEnd>,
    place: &mut watch::Receiver<crate::inbox::Place>,
    bound: Duration,
) -> Attempted {
    use crate::inbox::Place;

    let deadline = tokio::time::sleep(bound);
    tokio::pin!(deadline);
    let mut carried = *place.borrow_and_update() == Place::Carried;
    loop {
        tokio::select! {
            biased;
            ended = &mut *end => return Attempted::Ended(ended),
            changed = place.changed() => {
                if changed.is_err() {
                    return Attempted::Ended((&mut *end).await);
                }
                match *place.borrow_and_update() {
                    Place::Carried => carried = true,
                    Place::Waiting if carried => return Attempted::Waiting,
                    Place::Waiting => {}
                }
            }
            () = &mut deadline => {
                return if carried { Attempted::Carried } else { Attempted::Waiting };
            }
        }
    }
}

/// The answer for a parcel that left the inbox during the attempt.
// The error is the wire reply itself, as in `IpcServer::plan_from_profile`.
#[allow(clippy::result_large_err)]
fn ended_answer(
    ended: Result<ParcelEnd, oneshot::error::RecvError>,
) -> Result<Sent, DaemonMessage> {
    match ended {
        Ok(ParcelEnd::Taken | ParcelEnd::TakenRecorded) => Ok(Sent {
            state: DeliveryState::Delivered,
            note: None,
        }),
        Ok(ParcelEnd::Closed | ParcelEnd::Stopped) => Err(child_exited_msg()),
        Err(_) => Err(error_msg(
            "internal",
            "the envelope left the window's inbox without being handed over",
        )),
    }
}

/// What a sender is told about when an envelope waiting in `entry`'s inbox
/// is handed over: the one place the facts [`handoff::waiting_note`] reads are
/// gathered from a window. `carried` says a door still carries it, and
/// `saved` that it outlives a daemon restart.
pub(crate) fn waiting_note_for(entry: &WindowEntry, carried: bool, saved: bool) -> Option<String> {
    let wake = match entry.delivery().map(|delivery| &delivery.wake) {
        _ if !entry.delivers() => WaitingWake::Undeclared,
        None => WaitingWake::Undeclared,
        Some(WakeMode::Wait) => WaitingWake::Wait,
        Some(WakeMode::Command(_)) => WaitingWake::Command,
        Some(WakeMode::None) => WaitingWake::Doors,
    };
    handoff::waiting_note(WaitingFacts {
        wake,
        status: entry.current_status(),
        has_waiter: entry.inbox().has_waiter(),
        asks_again: entry.wake_record().is_some(),
        session_known: entry.session_id().is_some(),
        carried,
        saved,
    })
}

/// Answers a handoff that reserved a slot but will never be delivered: the
/// slot is released strictly before the answer goes out, so a caller holding
/// that answer also has its budget back.
fn abandon_handoff(outbound: &Outbound, slot: HandoffSlot, message: &DaemonMessage) {
    drop(slot);
    outbound.reply(message);
}

/// The refusal for a window that would be handed a request at launch whose
/// profile declares no way to.
fn no_launch_prompt_msg() -> DaemonMessage {
    error_msg("no_composer", NO_LAUNCH_PROMPT_MESSAGE)
}

/// Whose the launch options of a planned launch are, which decides whether a
/// refusal of one names its argument: only a value the caller sent is named.
#[derive(Clone, Copy)]
enum OptionsFrom {
    /// The request itself.
    Caller,
    /// The role table or a plan's assignment.
    Table,
}

impl OptionsFrom {
    /// `refusal` of the option on `axis`, naming the argument when the caller sent it.
    fn refusal(
        self,
        axis: crate::profile::LaunchOptionAxis,
        refusal: DaemonMessage,
    ) -> DaemonMessage {
        match (self, refusal) {
            (Self::Caller, DaemonMessage::Error { code, message, .. }) => DaemonMessage::Error {
                code,
                message,
                rejected_argument: Some(RejectedArgument::from(axis).wire_name().to_string()),
            },
            (_, refusal) => refusal,
        }
    }
}

/// The refusal for a launch that needs a capability its profile cannot offer
/// on this host, before anyone is asked to approve it. The limit's reason
/// comes last, so its guidance ends the message.
fn limit_refusal_msg(limit: &yagura_protocol::ProfileLimit) -> DaemonMessage {
    error_msg(
        "unsupported",
        &format!("nothing was started: {}", limit.reason),
    )
}

/// Judges a profile-addressed handoff before anything starts, then starts its
/// window with the envelope.
async fn approve_profile_handoff(job: ProfileHandoffOpen) {
    let outcome = {
        let context = GateContext {
            config: &job.config,
            broker: &job.broker,
            registry: &job.registry,
            origin: &job.origin,
            caller_id: job.caller_id,
            policy: &job.policy,
        };
        permit::gate_launched_handoff(&context, &job.approval_text)
    };
    match outcome {
        GateOutcome::Proceed(permit) => start_profile_handoff(job, permit).await,
        GateOutcome::Refused(message) => job.abandon(&message),
        GateOutcome::Pending(ticket) => {
            let RequestWatch {
                outbound,
                left: mut closed,
            } = RequestWatch::detached(
                &job.registry,
                &job.outbound,
                &job.origin,
                &job.closed,
                open_withdrawn_msg,
            );
            tokio::spawn(async move {
                let verdict = await_verdict(ticket, &mut closed).await;
                let requester_left = closed.now().is_some();
                drop(closed);
                let job = ProfileHandoffOpen { outbound, ..job };
                match verdict {
                    Some(Verdict::Approved(permit)) if !requester_left => {
                        start_profile_handoff(job, permit).await;
                    }
                    Some(Verdict::Refused(message)) if !requester_left => job.abandon(&message),
                    // Nobody is left to answer; dropping the job gives its slot back.
                    _ => drop(job),
                }
            });
        }
    }
}

/// Starts the window a profile-addressed handoff is for, with its envelope as
/// the launch prompt, and answers `taken` once the window started: the CLI
/// was handed the envelope by being started with it.
async fn start_profile_handoff(job: ProfileHandoffOpen, permit: Permit<permit::LaunchHandoff>) {
    let (open_permit, _handoff_permit) = permit.split();
    let ProfileHandoffOpen {
        mut planned,
        provenance,
        outbound,
        registry,
        config,
        closed,
        envelope,
        slot,
        ..
    } = job;
    if let Some(left) = closed.now() {
        drop(slot);
        if left.can_answer() {
            outbound.reply(&open_withdrawn_msg(left));
        }
        return;
    }
    let Some(prompt) = planned
        .delivery
        .as_ref()
        .and_then(|delivery| launch_prompt_injection(delivery, &envelope))
    else {
        abandon_handoff(&outbound, slot, &no_launch_prompt_msg());
        return;
    };
    planned.injections.push(prompt);
    match open_planned(&registry, &config, planned, provenance, open_permit).await {
        Ok(opened) => {
            tracing::info!(
                window_id = %opened.window_id,
                envelope_len = envelope.len(),
                "handoff envelope handed over at launch"
            );
            abandon_handoff(
                &outbound,
                slot,
                &DaemonMessage::HandoffSent {
                    window_id: opened.window_id,
                    opened: true,
                    id: handoff::envelope_id(&envelope).unwrap_or_default(),
                    state: DeliveryState::Delivered,
                    note: None,
                    name: Some(opened.name),
                },
            );
        }
        Err(err) => abandon_handoff(&outbound, slot, &window_open_error_msg(&err)),
    }
}

/// What opening the window of one plan task needs once the open gate allows
/// it: everything [`IpcServer::handle_open_task_window`] decided while it held
/// the plan's lock, with that lock carried along in `change`.
///
/// Owned throughout, so that it can wait for an approver on a task of its own.
struct TaskWindowOpen {
    ledger: Arc<plan::PlanRuntime>,
    registry: Arc<WindowRegistry>,
    broker: Arc<ApprovalBroker>,
    config: DaemonConfig,
    outbound: Arc<Outbound>,
    planned: PlannedOpen,
    change: plan_permit::ChangePermit,
    plan_id: String,
    task_id: String,
    has_instruction: bool,
    role_name: Option<String>,
    resolved: crate::plan::ResolvedAssignment,
    attachment_grants: Vec<ReaderGrant>,
}

/// Opens the window for a plan task under the permit the open gate issued,
/// binds it to the task and answers the requester.
///
/// A binding write that fails closes the window just opened, the same
/// teardown an explicit `close_window` gives (`close_for_cleanup`), rather
/// than leaving an unreachable child behind.
async fn open_task_window(job: TaskWindowOpen, permit: Permit<OpenWindow>) {
    let TaskWindowOpen {
        ledger,
        registry,
        broker,
        config,
        outbound,
        mut planned,
        change,
        plan_id,
        task_id,
        has_instruction,
        role_name,
        resolved,
        attachment_grants,
    } = job;
    // Handed over as the launch prompt only, so a window started again from
    // what is stored is never handed the task a second time.
    if has_instruction {
        let notice = compose_task_notice(&plan_id, &task_id, role_name.as_deref());
        let Some(prompt) = planned
            .delivery
            .as_ref()
            .and_then(|delivery| launch_prompt_injection(delivery, &notice))
        else {
            outbound.reply(&no_launch_prompt_msg());
            return;
        };
        planned.injections.push(prompt);
    }
    // No opener: a task window's parent comes from its plan alone, and
    // it has none once it is no longer bound to the task.
    let provenance = WindowProvenance {
        task_origin: Some(TaskOrigin {
            plan_id: plan_id.clone(),
            task_id: task_id.clone(),
        }),
        attachment_grants,
        ..WindowProvenance::default()
    };
    let opened = match open_planned(&registry, &config, planned, provenance, permit).await {
        Ok(opened) => opened,
        Err(WindowOpenError::AttachmentNotFound) => {
            outbound.reply(&error_msg(
                "attachment_not_found",
                "the task's instruction attachment no longer exists; point the task at another \
                 with update_plan",
            ));
            return;
        }
        Err(err) => {
            outbound.reply(&window_open_error_msg(&err));
            return;
        }
    };

    let plan_id_for_bind = plan_id.clone();
    let task_id_for_bind = task_id.clone();
    let window_id_for_bind = opened.window_id.clone();
    let bind_result = ledger
        .with_store(move |store| {
            store.set_task_window(&change, &task_id_for_bind, &window_id_for_bind)
        })
        .await;

    match bind_result {
        Ok(Ok(())) => {
            // The window was started with its notice, so it is delivered.
            if has_instruction {
                plan::record_task_notice(
                    &ledger,
                    &broker,
                    &opened.window_id,
                    &plan_id_for_bind,
                    &task_id,
                    InstructionNoticeState::Delivered,
                )
                .await;
            }
            broker.notify_approvers(&DaemonPush::PlanChanged {
                plan_id: plan_id_for_bind.clone(),
            });
            outbound.reply(&DaemonMessage::TaskWindowOpened {
                plan_id: plan_id_for_bind,
                task_id,
                window_id: opened.window_id,
                name: Some(opened.name),
                assignment: plan::wire_resolved(resolved),
            });
        }
        Ok(Err(store_err)) => {
            tracing::warn!(
                error = %store_err,
                "task binding write failed; closing the window it was opening for"
            );
            if let Err(close_err) = close_for_cleanup(&config, &opened.entry, false).await {
                tracing::warn!(
                    error = %close_err,
                    "cleanup close after a failed binding write also failed"
                );
            }
            outbound.reply(&plan::internal_msg());
        }
        Err(access_err) => {
            tracing::warn!(
                "the plan store became unavailable while binding a task window; closing the \
                 window it was opening for"
            );
            if let Err(close_err) = close_for_cleanup(&config, &opened.entry, false).await {
                tracing::warn!(
                    error = %close_err,
                    "cleanup close after a failed binding write also failed"
                );
            }
            outbound.reply(&plan::map_access_error(access_err));
        }
    }
}

/// Opens a window that runs the caller's own command. The permit is the
/// approval gate's licence for starting the process.
///
/// # Errors
///
/// Returns the registry's own [`WindowOpenError`]; callers translate it
/// to the answer they must send via [`window_open_error_msg`].
async fn open_command_window(
    registry: &WindowRegistry,
    request: OpenWindowRequest,
    provenance: WindowProvenance,
    _permit: Permit<OpenWindow>,
) -> Result<OpenedWindow, WindowOpenError> {
    let report = crate::config::ensure(registry.config()).await;
    let provenance = WindowProvenance {
        report_folder: report.folder,
        ..provenance
    };
    registry
        .open_with_extra_env(request, Vec::new(), Vec::new(), provenance)
        .await
}

/// Opens a window from an already-decided plan, through the registry's
/// additional-env entry point so the profile's own `[env]` table and
/// `[mcp]` / `[hooks]` injections reach the child, recording `provenance` -- with the
/// plan's own launch identity -- on the new window. The permit is the
/// approval gate's licence for starting the process.
///
/// # Errors
///
/// Returns the registry's own [`WindowOpenError`]; callers translate it
/// to the answer they must send via [`window_open_error_msg`].
async fn open_planned(
    registry: &WindowRegistry,
    config: &DaemonConfig,
    planned: PlannedOpen,
    provenance: WindowProvenance,
    _permit: Permit<OpenWindow>,
) -> Result<OpenedWindow, WindowOpenError> {
    let mut planned = planned;
    let mut hooks_left_out = None;
    // Before the launch's entries are read and rendered: they name the copy.
    let report = crate::config::ensure(config).await;
    // Read at each launch so a registration changed outside the daemon
    // is seen by the next window, and rewritten when out of date.
    if let Some(gate) = planned.hooks_gate.take() {
        let reconciled = mcp_registration::read_launch_entries(
            config,
            &report,
            &gate.writes,
            &gate.profile,
            &gate.registration,
            &gate.env,
        )
        .await;
        let left_out = match (reconciled.read, reconciled.rewrite) {
            (mcp_registration::EntriesRead::Hold, _) => {
                // Without hooks of its own, the profile's CLI runs the
                // registered entries as its hooks.
                if planned.hooks == HooksRoute::Unarranged {
                    planned.hooks = HooksRoute::RegisteredEntries;
                }
                None
            }
            (_, mcp_registration::Rewrite::Failed(reason)) => {
                Some(HooksLeftOut::NotRewritten(reason))
            }
            (mcp_registration::EntriesRead::Unreadable, _) => {
                Some(HooksLeftOut::NotRewritten("the settings could not be read"))
            }
            // The normal state of a CLI the user chose not to register.
            (mcp_registration::EntriesRead::Differ(_), _) => Some(HooksLeftOut::NotRegistered),
        };
        if let Some(left_out) = left_out {
            planned
                .profile_injections
                .retain(|injection| injection.kind() != crate::window::InjectionKind::Hooks);
            planned.hooks = HooksRoute::LeftOut;
            hooks_left_out = Some((gate.profile, left_out));
        }
    }
    if let Some(read) = planned.mcp_absent.take()
        && let Some(reason) = mcp_registration::mcp_injection_conflicts(config, read).await
    {
        planned
            .profile_injections
            .retain(|injection| injection.kind() != crate::window::InjectionKind::Mcp);
        tracing::warn!(
            profile = %planned.launch.profile,
            reason,
            "the MCP bridge was left out of this launch; the window opens without it"
        );
    }
    let mut deny_by_args = None;
    let mut deny_in_settings = None;
    match planned.bridge_deny.take() {
        Some(scan) if !scan.deny.draws_settings() => deny_by_args = Some(scan),
        // The settings of their own are made whatever the hooks are now:
        // whether they ride is decided on the spawn argv, after every place
        // the hooks can still be left out.
        Some(scan)
            if scan.deny.carries_without_hooks()
                || planned
                    .profile_injections
                    .iter()
                    .any(|injection| injection.kind() == crate::window::InjectionKind::Hooks) =>
        {
            let denied = mcp_registration::denied_bridges(config, scan).await;
            let in_settings = denied.in_settings();
            planned.profile_injections = std::mem::take(&mut planned.profile_injections)
                .into_iter()
                .map(|injection| injection.with_denied_bridges(&in_settings))
                .collect();
            deny_in_settings = denied.turned_off();
        }
        _ => {}
    }
    // A CLI the daemon converts paths for runs in another environment.
    let runs_in_guest = planned.host_paths.is_some();
    let credentials_dir = plan_window_credentials(config, &mut planned);
    let mut answers = hook_answers_of(&planned);
    let state_base = wake_state_base(&planned, &answers, credentials_dir.is_some());
    let identity = planned
        .host_paths
        .as_ref()
        .filter(|_| planned.names_transcript || planned.handed_in.is_some())
        .and_then(continue_window::identity_tool);
    // A table whose path cannot be converted is left out here; a `[hooks]`
    // table left out this way settles as left out at spawn.
    let mut injections = mcp_registration::render_profile_injections(
        config,
        &report,
        std::mem::take(&mut planned.profile_injections),
        &mut planned.request.command,
        planned.host_paths.take(),
    )
    .await
    .map_err(|reason| {
        WindowOpenError::SpawnFailed(format!(
            "the daemon's path could not be drawn for the command ({reason}); the window is not \
             opened"
        ))
    })?;
    let overlay = overlay_at_open(config, &mut planned, runs_in_guest);
    // Whether or not the injections above survived.
    if !planned.launch_args.is_empty() {
        injections.push(CliInjection {
            kind: crate::window::InjectionKind::LaunchArgs,
            args: std::mem::take(&mut planned.launch_args),
            config_file: None,
            config_dir: None,
        });
    }
    if !planned.launch_only.is_empty() {
        injections.push(CliInjection {
            kind: crate::window::InjectionKind::LaunchOnly,
            args: std::mem::take(&mut planned.launch_only),
            config_file: None,
            config_dir: None,
        });
    }
    let hooks_in_argv = injections
        .iter()
        .any(|injection| injection.kind == crate::window::InjectionKind::Hooks);
    let launch_context = launch_context_injection_for(config, &planned, hooks_in_argv);
    injections.append(&mut planned.injections);
    planned.injections = injections;
    if let Some(context) = launch_context {
        // Before the launch prompt, which has to stay the CLI's last argument.
        insert_before_launch_prompt(&mut planned.injections, context);
    }
    let bridge_scan = planned.bridge_scan.take();
    let disable_bridges = async {
        let scan = bridge_scan?;
        mcp_registration::disable_other_bridges(config, scan).await
    };
    let deny_bridges = async {
        mcp_registration::denied_bridges(config, deny_by_args?)
            .await
            .turned_off()
    };
    // The answers ride on the hooks: a window whose `[hooks]` were left out
    // has nothing to read them, and no wake record.
    let state_base = state_base.filter(|_| hooks_in_argv);
    if !hooks_in_argv {
        answers = crate::wake_file::HookAnswers::default();
    }
    // They run the CLI's environment's tools or read the host's files as
    // the window opens, so they run side by side.
    let (disable, deny, wake, environment) = tokio::join!(
        disable_bridges,
        deny_bridges,
        wake_place(config, &planned.launch.profile, state_base),
        continue_window::launch_environment(config, identity)
    );
    if planned.handed_in.is_some() && environment != planned.handed_in {
        return Err(WindowOpenError::EnvironmentChanged);
    }
    // Whether the launch can start with them is judged on its spawn argv.
    for turned_off in [disable, deny, deny_in_settings].into_iter().flatten() {
        insert_before_launch_prompt(&mut planned.injections, turned_off.into_injection());
    }
    answers.wake = wake;
    let provenance = WindowProvenance {
        launch: Some(planned.launch),
        delivery: planned.delivery,
        hooks: planned.hooks,
        wake_command: planned.wake_command,
        credentials: planned.credentials,
        credentials_dir,
        hook_answers: answers,
        facts: WindowFacts {
            overlay,
            wake: None,
            hook_timeouts: Some(planned.hook_timeouts),
            // The open itself sets it.
            report_owed: None,
            transcript: None,
            environment: environment.filter(|_| planned.names_transcript),
            continues: provenance.facts.continues.clone(),
        },
        names_transcript: planned.names_transcript,
        launch_overlay: planned.launch_overlay,
        report_folder: report.folder,
        ..provenance
    };
    let opened = registry
        .open_with_extra_env(
            planned.request,
            planned.extra_env,
            planned.injections,
            provenance,
        )
        .await?;
    match hooks_left_out {
        Some((profile, HooksLeftOut::NotRewritten(reason))) => tracing::warn!(
            window_id = %opened.window_id,
            profile,
            reason,
            "hooks were left out of this launch; register the CLI again to restore them"
        ),
        Some((profile, HooksLeftOut::NotRegistered)) => tracing::info!(
            window_id = %opened.window_id,
            profile,
            reason = "this instance is not registered in the CLI's settings",
            "hooks were left out of this launch"
        ),
        None => {}
    }
    Ok(opened)
}

/// Starts a window opened without a folder, whose CLI runs in another
/// environment, in the home its `[host_paths] home` prints, if it can be had.
async fn fill_guest_home(config: &DaemonConfig, planned: &mut PlannedOpen) {
    if planned.request.cwd.is_some() {
        return;
    }
    let Some(conversion) = planned.host_paths.as_ref() else {
        return;
    };
    let Some(argv) = conversion.host_paths.home() else {
        return;
    };
    match guest_home(config, conversion.tool(argv)).await {
        Ok(home) => planned.request.cwd = Some(crate::window::RequestedCwd::from_profile(home)),
        Err(reason) => tracing::warn!(
            profile = %planned.launch.profile,
            %reason,
            "the guest's home could not be had; the window opens in the daemon's default folder"
        ),
    }
}

/// The existing directory `tool` prints as its one line.
async fn guest_home(
    config: &DaemonConfig,
    tool: crate::guest_tool::GuestTool,
) -> Result<PathBuf, String> {
    let stdout = crate::guest_tool::run(config, tool)
        .await
        .map_err(|err| err.to_string())?;
    let home = crate::guest_tool::printed_absolute_path(&stdout)
        .ok_or_else(|| "the home tool printed no absolute path".to_string())?;
    tokio::task::spawn_blocking(move || {
        crate::window::resolve_existing_dir(&home, crate::window::CwdOrigin::ProfileDeclared)
    })
    .await
    .map_err(|_| "the home could not be checked".to_string())?
    .map_err(|err| err.to_string())
}

/// The answers of the `[hooks]` injection of the window `planned` opens,
/// before where its wake file goes is decided.
fn hook_answers_of(planned: &PlannedOpen) -> crate::wake_file::HookAnswers {
    let texts = planned
        .profile_injections
        .iter()
        .find(|injection| injection.kind() == crate::window::InjectionKind::Hooks)
        .map(|injection| injection.answers().clone())
        .unwrap_or_default();
    crate::wake_file::HookAnswers { texts, wake: None }
}

/// How the wake file of the window `planned` opens is placed, decided before
/// its paths are converted: `None` when it gets none (its hooks are not
/// injected, no answer names its wake paths, or it has no credentials
/// folder), `Some(None)` for a CLI the daemon runs directly, and
/// `Some(Some(tool))` for one in another environment, whose state base the
/// tool prints. A guest profile without `state_base` has no place for one.
fn wake_state_base(
    planned: &PlannedOpen,
    answers: &crate::wake_file::HookAnswers,
    has_folder: bool,
) -> Option<Option<crate::guest_tool::GuestTool>> {
    if planned.hooks != HooksRoute::Injection || !answers.names_wake_paths() || !has_folder {
        return None;
    }
    let Some(conversion) = planned.host_paths.as_ref() else {
        return Some(None);
    };
    let Some(argv) = conversion.host_paths.state_base() else {
        tracing::warn!(
            profile = %planned.launch.profile,
            "the profile names no guest state base; the window opens without a wake file, so a \
             message for it waits for its CLI's next event"
        );
        return None;
    };
    Some(Some(conversion.tool(argv)))
}

/// Where the wake file of a window goes, from [`wake_state_base`]'s plan:
/// a guest's state base is read here.
async fn wake_place(
    config: &DaemonConfig,
    profile: &str,
    state_base: Option<Option<crate::guest_tool::GuestTool>>,
) -> Option<crate::wake_file::WakePlace> {
    match state_base? {
        None => Some(crate::wake_file::WakePlace::Folder),
        Some(tool) => crate::wake_file::read_guest_base(config, profile, tool)
            .await
            .map(crate::wake_file::WakePlace::Guest),
    }
}

/// Whether the launch overlay of the window `planned` opens is made, `None`
/// when its profile declares none. A CLI the daemon runs directly sees the
/// environment a window's child inherits, so its overlay is made here from
/// that ([`crate::window::inherited_child_var`]) and handed
/// to the CLI in the profile's variable, before the window's row and record
/// are written. One in another environment is handed its overlay by its
/// launch statement through the overlay door, so it is not made yet.
fn overlay_at_open(
    config: &DaemonConfig,
    planned: &mut PlannedOpen,
    runs_in_guest: bool,
) -> Option<crate::window::OverlayFact> {
    use crate::window::OverlayFact;
    let spec = planned.launch_overlay.as_ref()?;
    if runs_in_guest {
        return Some(OverlayFact::Pending);
    }
    let env = |name: &str| {
        crate::window::inherited_child_var(config, name).and_then(|value| value.into_string().ok())
    };
    let facts = crate::launch_overlay::host_facts(
        spec,
        config.home_dir.as_deref(),
        config.host_os.platform() != yagura_os::program::Platform::Windows,
        &env,
    );
    let built = crate::launch_overlay::build_overlay(spec, &facts);
    for left_out in &built.left_out {
        tracing::warn!(
            profile = %planned.launch.profile,
            reason = left_out,
            "part of the user's settings is left out of the window's launch overlay; the \
             window's credentials are kept from its tools all the same"
        );
    }
    planned
        .extra_env
        .retain(|(name, _)| !name.eq_ignore_ascii_case(&spec.env));
    planned.extra_env.push((spec.env.clone(), built.text));
    Some(OverlayFact::Made)
}

/// For a `launch` window: plans its credentials folder and points its
/// `[hooks]` and `[mcp]` settings at it, returning the folder. A window that
/// cannot be given a usable place for the credentials file (none configured,
/// or a location whose characters could break out of the settings) keeps
/// neither injection and gets no folder.
fn plan_window_credentials(config: &DaemonConfig, planned: &mut PlannedOpen) -> Option<PathBuf> {
    use crate::profile::CredentialsMode;
    use crate::window::{InjectionKind, credentials_file_argument, plan_credentials_folder};

    if planned.credentials != CredentialsMode::Launch {
        return None;
    }
    let dir = config
        .mcp_config_dir
        .as_deref()
        .and_then(|config_dir| plan_credentials_folder(config_dir).ok());
    let usable = dir.and_then(|dir| credentials_file_argument(&dir).map(|file| (dir, file)));
    let Some((dir, file)) = usable else {
        tracing::warn!(
            profile = %planned.launch.profile,
            "no usable place for the window's credentials file; the window opens without hooks \
             and the MCP bridge"
        );
        planned.profile_injections.retain(|injection| {
            !matches!(injection.kind(), InjectionKind::Hooks | InjectionKind::Mcp)
        });
        return None;
    };
    planned.profile_injections = std::mem::take(&mut planned.profile_injections)
        .into_iter()
        .map(|injection| injection.for_window_folder(&dir, &file))
        .collect();
    Some(dir)
}

/// Puts `injection` ahead of the launch prompt, which has to stay the CLI's
/// last argument.
fn insert_before_launch_prompt(injections: &mut Vec<CliInjection>, injection: CliInjection) {
    let at = injections
        .iter()
        .position(|injection| injection.kind == crate::window::InjectionKind::LaunchPrompt)
        .unwrap_or(injections.len());
    injections.insert(at, injection);
}

/// How `launch`'s window gets its credentials: in a file only when the profile
/// asks for it and every setting the window really uses ([`DaemonConfig::mcp_bridge`]
/// decides whether `[mcp]` is used) hands that file to its CLI. Otherwise the
/// window's hooks or bridge would never learn its credentials and would go
/// silent, so it opens with them in its environment.
fn credentials_mode_for(
    config: &DaemonConfig,
    launch: &crate::profile::ProfileLaunch,
) -> crate::profile::CredentialsMode {
    use crate::profile::CredentialsMode;

    if launch.credentials.mode != CredentialsMode::Launch {
        return CredentialsMode::Env;
    }
    let used: Vec<&crate::profile::InjectionSpec> = launch
        .hooks
        .iter()
        .chain(launch.mcp.iter().filter(|_| config.mcp_bridge.is_some()))
        .collect();
    if !used.is_empty() && used.iter().all(|spec| spec.spells_credentials_file()) {
        return CredentialsMode::Launch;
    }
    tracing::warn!(
        profile = %launch.vendor,
        "the profile asks for launch credentials but a setting it uses does not name the credentials file; the window opens with its credentials in the environment"
    );
    CredentialsMode::Env
}

/// The room's introduction as a launch argument, for a window that will take
/// part in chat. `hooks_in_argv` is whether the launch's `[hooks]` injection
/// survived rendering. A program that is a `.cmd` / `.bat` shim is opened
/// without it ([`crate::profile::shim_limits`]).
///
/// The detection name is the one the window will be asked to load; a
/// definition that then fails to load leaves the window a participant
/// whatever the exclusion list says, so only the name is judged here.
fn launch_context_injection_for(
    config: &DaemonConfig,
    planned: &PlannedOpen,
    hooks_in_argv: bool,
) -> Option<CliInjection> {
    let delivery = planned.delivery.as_ref()?;
    delivery.launch_context.as_ref()?;
    let detection = planned
        .request
        .detection
        .as_deref()
        .unwrap_or(config.detection_name.as_str());
    let intro =
        planned
            .chat
            .launch_intro(true, planned.hooks.settle(hooks_in_argv), Some(detection));
    // A command line takes the pointer to the role, never its text.
    let chosen =
        StartupText::new(planned.startup_role.as_ref(), intro).choose(BodyRoom::PointerOnly);
    let text = crate::role_prompt::join(chosen.role, chosen.intro);
    if text.is_empty() {
        return None;
    }
    if planned
        .limit(yagura_protocol::ProfileCapability::LaunchContext)
        .is_some()
    {
        tracing::warn!(
            profile = %planned.launch.profile,
            "the start-up text (the room's introduction and the note naming the window's role) was left out of this launch: the program is a command interpreter shim"
        );
        return None;
    }
    launch_context_injection(delivery, &text)
}

/// The answer to a request that opened a window.
fn opened_message(opened: OpenedWindow) -> DaemonMessage {
    DaemonMessage::WindowOpened {
        window_id: opened.window_id,
        detection_warning: opened.detection_warning,
        name: Some(opened.name),
    }
}

/// Answers a caller whose destructive request the gate refused.
///
/// [`GateOutcome::Refused`] carries the answer rather than sending it, so
/// every caller that reaches it ends the same way; that ending lives here
/// instead of being written out again at each gate.
fn reply_refused(outbound: &Outbound, message: &DaemonMessage) {
    outbound.reply(message);
}

/// Waits for the decision on `ticket` and settles its ledger entry, so no
/// approver is left holding a dialog nobody can answer.
///
/// Meant for a task of its own: a decision that waits for a human must not
/// consume the connection's `wait_for_status` budget, and it must not be
/// aborted when the connection ends either, since the ledger entry it owns has
/// to be withdrawn. The connection's end reaches it through `closed` instead.
async fn await_approval(ticket: &mut Ticket, closed: &mut LeftWatch) -> ApprovalEnd {
    let remaining = ticket.remaining();
    tokio::select! {
        decided = &mut ticket.rx => match decided {
            Ok(true) => ApprovalEnd::Approved,
            Ok(false) => ApprovalEnd::Refused(error_msg(
                "approval_denied",
                "an approver denied this operation",
            )),
            Err(_) => timed_out(ticket),
        },
        () = tokio::time::sleep(remaining) => timed_out(ticket),
        left = closed.wait() => {
            ticket.withdraw(left.withdraw_reason());
            ApprovalEnd::RequesterGone(left)
        }
    }
}

fn timed_out(ticket: &mut Ticket) -> ApprovalEnd {
    ticket.withdraw(WithdrawReason::Timeout);
    ApprovalEnd::Refused(error_msg(
        "approval_timeout",
        "no decision was made before the approval deadline elapsed",
    ))
}

fn spawn_pending(
    request: RequestWatch,
    registry: Arc<WindowRegistry>,
    config: DaemonConfig,
    entry: Arc<WindowEntry>,
    action: PendingAction,
    mut ticket: Ticket,
) {
    let RequestWatch {
        outbound,
        left: mut closed,
    } = request;
    let tool = action.tool();

    tokio::spawn(async move {
        match await_approval(&mut ticket, &mut closed).await {
            ApprovalEnd::Approved => {}
            ApprovalEnd::Refused(message) => {
                drop(action);
                outbound.reply(&message);
                return;
            }
            ApprovalEnd::RequesterGone(left) => {
                // These watches answer nothing themselves; a requester that
                // ended its turn or was interrupted still has a connection to
                // answer on.
                let answer = match &action {
                    PendingAction::SendHandoff { .. } | PendingAction::SendText(..) => {
                        send_withdrawn_msg(left)
                    }
                    PendingAction::Interrupt(_) | PendingAction::Close(_) => {
                        control_withdrawn_msg(left)
                    }
                };
                drop(action);
                if left.can_answer() {
                    outbound.reply(&answer);
                }
                return;
            }
        }

        // The window may have become undetectable while the request sat
        // waiting, and an approval decided against the old status is no
        // licence to fire at the new one.
        let permitted = match gate_approved(action, entry.current_detected()) {
            ApprovedOutcome::Permitted(permitted) => permitted,
            ApprovedOutcome::Denied(action, reason) => {
                drop(action);
                outbound.reply(&deny_msg(tool, reason));
                return;
            }
        };

        match permitted {
            PermittedAction::SendText(envelope, sender, permit) => {
                execute_send_text(&outbound, &registry, &entry, envelope, sender, permit).await;
            }
            PermittedAction::Interrupt(means, permit) => {
                execute_interrupt(&outbound, &entry, &config, means, permit).await;
            }
            PermittedAction::Close(request, permit) => {
                execute_close(&outbound, &config, &entry, request, permit).await;
            }
            PermittedAction::SendHandoff {
                text,
                sender,
                requester,
                slot,
                attachment,
                permit,
            } => {
                deliver_handoff(DeliveryJob {
                    outbound,
                    registry,
                    entry,
                    envelope: text,
                    sender,
                    requester,
                    slot,
                    closed,
                    permit,
                    attachment,
                })
                .await;
            }
        }
    });
}

/// The limits a request for approval is submitted under, read from the daemon's own
/// configuration.
fn approval_limits(config: &DaemonConfig) -> ApprovalLimits {
    ApprovalLimits {
        max_pending: config.max_pending_approvals,
        max_pending_per_caller: config.max_pending_approvals_per_caller,
        timeout: Duration::from_secs(config.approval_timeout_secs),
    }
}

/// Describes `origin` to an approver.
///
/// A window is named with the display name the registry holds now, which is
/// the only place that name lives. One whose entry can no longer be found is
/// reported as an unidentified caller rather than as a window with a missing
/// name.
fn requester_for(registry: &WindowRegistry, origin: &RequestOrigin) -> ApprovalRequester {
    if let RequestOrigin::Window(window_id) = origin
        && let Some(entry) = registry.get(window_id)
    {
        let window = entry.window_info();
        return ApprovalRequester {
            kind: ApprovalRequesterKind::Window,
            // The mark comes from the identified window's own id: the approver
            // matches it against that window's header.
            mark: Some(window_mark(window_id)),
            window_id: Some(window_id.clone()),
            name: Some(window.name),
            status: Some(window.status),
            wants_answer: window
                .status_detail
                .is_some_and(|detail| detail.wants_answer),
            profile: entry.launch_profile().map(str::to_string),
        };
    }
    ApprovalRequester {
        kind: ApprovalRequesterKind::External,
        window_id: None,
        name: None,
        mark: None,
        status: None,
        wants_answer: false,
        profile: None,
    }
}

/// The registry's current record for `window_id`, if it still holds one.
///
/// Reads the one entry asked about rather than every window the registry
/// holds; the record is `list`'s record minus the listing-only `room`.
fn window_info(registry: &WindowRegistry, window_id: &str) -> Option<WindowInfo> {
    registry.get(window_id).map(|entry| entry.window_info())
}

/// The opener a window opened on behalf of `origin` records: only an
/// identified window can be one, so an approver's or an unidentified
/// caller's window has no parent to report to.
fn opener_of(origin: &RequestOrigin) -> Option<String> {
    match origin {
        RequestOrigin::Window(window_id) => Some(window_id.clone()),
        RequestOrigin::External | RequestOrigin::Approver => None,
    }
}

/// The window a connection speaks for, as the registry knows it now.
///
/// `None` for a caller that never identified, for an approver, and for one
/// whose window is gone: all three are callers a handoff cannot be replied
/// to.
fn requester_window(registry: &WindowRegistry, origin: &RequestOrigin) -> Option<WindowInfo> {
    match origin {
        RequestOrigin::Window(window_id) => window_info(registry, window_id),
        RequestOrigin::External | RequestOrigin::Approver => None,
    }
}

/// How a request learns that its requester left it, and why. The one place a
/// connection's end is watched: what a request waits on carries the reason,
/// so every receiver ends the way its reason asks.
mod request_watch {
    use std::sync::Arc;

    use tokio::sync::{broadcast, watch};
    use yagura_protocol::{DaemonMessage, WindowStatus};

    use super::{ConnectionState, Outbound, RequestOrigin, WindowRegistry, WithdrawReason};
    use crate::waiter::StatusAt;

    /// Raised once, when a connection ends. Read only through a
    /// [`RequestWatch`], so no request waits on the connection alone and
    /// misses the other reasons its requester leaves it.
    pub(super) struct ConnectionClosed(watch::Sender<bool>);

    impl ConnectionClosed {
        pub(super) fn new() -> Self {
            Self(watch::channel(false).0)
        }

        /// The connection ended.
        pub(super) fn close(&self) {
            let _ = self.0.send(true);
        }
    }

    /// Why a requester left its request.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Left {
        /// Its connection closed: nobody is left to answer.
        Disconnected,
        /// Its window's CLI ended the turn the request was made in, dropping
        /// the call.
        TurnEnded,
        /// An AI interrupted its window, which ends what that window waits
        /// for.
        Interrupted,
    }

    impl Left {
        /// The reason an approval it waited for is withdrawn with.
        pub(super) fn withdraw_reason(self) -> WithdrawReason {
            match self {
                Self::Disconnected | Self::TurnEnded => WithdrawReason::RequesterDisconnected,
                Self::Interrupted => WithdrawReason::RequesterInterrupted,
            }
        }

        /// Whether the request's connection is still open to be answered on.
        pub(super) fn can_answer(self) -> bool {
            self != Self::Disconnected
        }
    }

    /// Tells whether, and why, a request's requester left it.
    #[derive(Clone)]
    pub(super) struct LeftWatch {
        closed: watch::Receiver<bool>,
        /// Raised by the watch of the requester's window; `None` for a
        /// requester that is no window.
        window: Option<watch::Receiver<Option<Left>>>,
    }

    impl LeftWatch {
        /// Why the requester left, if it has.
        pub(super) fn now(&self) -> Option<Left> {
            if *self.closed.borrow() {
                return Some(Left::Disconnected);
            }
            self.window.as_ref().and_then(|window| *window.borrow())
        }

        /// Resolves once the requester left, with why; never when nothing
        /// can tell any more.
        pub(super) async fn wait(&mut self) -> Left {
            let Self { closed, window } = self;
            let window = async {
                let left = match window.as_mut() {
                    Some(window) => window.wait_for(Option::is_some).await.map(|left| *left),
                    None => return std::future::pending().await,
                };
                match left {
                    Ok(left) => left.unwrap_or(Left::Disconnected),
                    Err(_) => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                // A connection's state that is gone without a word is the
                // same news.
                () = connection_closed(closed) => Left::Disconnected,
                left = window => left,
            }
        }
    }

    /// What a request answers through, and what tells it its requester left.
    pub(super) struct RequestWatch {
        pub(super) outbound: Arc<Outbound>,
        pub(super) left: LeftWatch,
    }

    /// The answer a watch gives on its own, when its requester's window left
    /// the request with its connection still open.
    pub(super) type Withdrawn = fn(Left) -> DaemonMessage;

    impl RequestWatch {
        /// Watches the requesting connection, and a requesting window being
        /// interrupted; the request answers itself.
        pub(super) fn connection_only(
            registry: &WindowRegistry,
            outbound: &Arc<Outbound>,
            state: &ConnectionState,
        ) -> Self {
            Self::watching(
                registry,
                outbound,
                state.origin(),
                state.closed.0.subscribe(),
                Watching {
                    turn_end: false,
                    withdrawn: None,
                },
            )
        }

        /// [`RequestWatch::connection_only`], also watching, when the
        /// requester is a window whose CLI drops its calls at the end of a
        /// turn without cancelling them, that window ending the turn the
        /// request was made in.
        ///
        /// When the requester's window leaves the request, its connection is
        /// still open, so `withdrawn` is answered on it at once, and whatever
        /// is later returned for the same request is not answered again.
        pub(super) fn new(
            registry: &WindowRegistry,
            outbound: &Arc<Outbound>,
            state: &ConnectionState,
            withdrawn: Withdrawn,
        ) -> Self {
            Self::watching(
                registry,
                outbound,
                state.origin(),
                state.closed.0.subscribe(),
                Watching {
                    turn_end: true,
                    withdrawn: Some(withdrawn),
                },
            )
        }

        /// [`RequestWatch::new`] that answers nothing itself: the request
        /// answers, why its requester left included, once it has let go of
        /// what it holds.
        pub(super) fn quiet(
            registry: &WindowRegistry,
            outbound: &Arc<Outbound>,
            state: &ConnectionState,
        ) -> Self {
            Self::watching(
                registry,
                outbound,
                state.origin(),
                state.closed.0.subscribe(),
                Watching {
                    turn_end: true,
                    withdrawn: None,
                },
            )
        }

        /// [`RequestWatch::new`] for a task that no longer holds the
        /// connection's state: `origin` is the requester it took from it, and
        /// `base` a watch made while it held it.
        pub(super) fn detached(
            registry: &WindowRegistry,
            outbound: &Arc<Outbound>,
            origin: &RequestOrigin,
            base: &LeftWatch,
            withdrawn: Withdrawn,
        ) -> Self {
            Self::watching(
                registry,
                outbound,
                origin,
                base.closed.clone(),
                Watching {
                    turn_end: true,
                    withdrawn: Some(withdrawn),
                },
            )
        }

        fn watching(
            registry: &WindowRegistry,
            outbound: &Arc<Outbound>,
            origin: &RequestOrigin,
            closed: watch::Receiver<bool>,
            watching: Watching,
        ) -> Self {
            let requester = match origin {
                RequestOrigin::Window(window_id) => registry.get(window_id),
                RequestOrigin::External | RequestOrigin::Approver => None,
            };
            let Some(requester) = requester else {
                return Self {
                    outbound: Arc::clone(outbound),
                    left: LeftWatch {
                        closed,
                        window: None,
                    },
                };
            };
            // Subscribed before the current turn and status are read, so no
            // change between the two is missed.
            let stops = requester.turn().subscribe_stops();
            let (changes, turn) = if watching.turn_end && requester.abandons_calls_at_turn_end() {
                let changes = requester.subscribe_status();
                let turn = TurnWatch {
                    ran: requester.current_status() == WindowStatus::Running,
                };
                (Some(changes), Some(turn))
            } else {
                (None, None)
            };
            // A request the window starts while its marked turn is open ends
            // at once, as the ones it waited on did.
            let already = requester.turn().ends_requests_now();
            let outbound = match watching.withdrawn {
                Some(_) => outbound.for_one_answer(),
                None => Arc::clone(outbound),
            };
            let (left_tx, window) = watch::channel(None);
            tokio::spawn(watch_requester(
                Requester {
                    closed: closed.clone(),
                    stops,
                    changes,
                    turn,
                    already,
                },
                left_tx,
                Arc::clone(&outbound),
                watching.withdrawn,
            ));
            Self {
                outbound,
                left: LeftWatch {
                    closed,
                    window: Some(window),
                },
            }
        }
    }

    /// What a watch looks for besides the connection and an interrupt.
    struct Watching {
        /// The end of the requester's turn, for a CLI that drops its calls
        /// there.
        turn_end: bool,
        withdrawn: Option<Withdrawn>,
    }

    /// What a requesting window's watch follows.
    struct Requester {
        closed: watch::Receiver<bool>,
        stops: watch::Receiver<u64>,
        changes: Option<broadcast::Receiver<StatusAt>>,
        turn: Option<TurnWatch>,
        /// The window's marked turn was open when the request was made.
        already: bool,
    }

    /// The requester's turn, as its confirmed statuses tell it.
    struct TurnWatch {
        /// Whether the requester has been `Running` since the request was
        /// made, the moment it was made included: a CLI is running when it
        /// calls a tool.
        ran: bool,
    }

    impl TurnWatch {
        /// Whether `now` ends the turn. `Unknown` and `WaitingApproval` say
        /// nothing about it: an undetectable window never ends a request, and
        /// an approval dialog is part of a turn.
        fn ends_at(&mut self, now: WindowStatus) -> bool {
            match now {
                WindowStatus::Running => {
                    self.ran = true;
                    false
                }
                WindowStatus::WaitingInput
                | WindowStatus::Interrupted
                | WindowStatus::Idle
                | WindowStatus::Exited => self.ran,
                WindowStatus::WaitingApproval | WindowStatus::Unknown => false,
            }
        }
    }

    /// Raises `left` once the requesting window leaves the request: it is
    /// interrupted, or its turn ends (answering `withdrawn` first when given,
    /// since its connection is still open).
    ///
    /// Ends without raising it once nobody watches it, which is when the
    /// request it watches for has ended, or once the connection closed,
    /// which every [`LeftWatch`] sees for itself.
    async fn watch_requester(
        requester: Requester,
        left: watch::Sender<Option<Left>>,
        outbound: Arc<Outbound>,
        withdrawn: Option<Withdrawn>,
    ) {
        let Requester {
            mut closed,
            mut stops,
            mut changes,
            mut turn,
            already,
        } = requester;
        let raise = |reason: Left| {
            if let Some(withdrawn) = withdrawn {
                outbound.reply(&withdrawn(reason));
            }
            let _ = left.send(Some(reason));
        };
        if already {
            raise(Left::Interrupted);
            return;
        }
        let mut stops_open = true;
        loop {
            tokio::select! {
                biased;
                () = left.closed() => return,
                () = connection_closed(&mut closed) => return,
                changed = stops.changed(), if stops_open => {
                    if changed.is_err() {
                        // The window is gone: no interrupt can reach it.
                        stops_open = false;
                        continue;
                    }
                    raise(Left::Interrupted);
                    return;
                }
                change = next_status(&mut changes), if changes.is_some() => {
                    let now = match change {
                        Ok(change) => change.status.status(),
                        // Statuses were missed: whether the turn ended among
                        // them cannot be told, so it is left to the ones
                        // that follow.
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        // The window is gone.
                        Err(broadcast::error::RecvError::Closed) => {
                            changes = None;
                            WindowStatus::Exited
                        }
                    };
                    if turn.as_mut().is_some_and(|turn| turn.ends_at(now)) {
                        raise(Left::TurnEnded);
                        return;
                    }
                }
            }
        }
    }

    /// Resolves once the connection ended, or its state is gone.
    async fn connection_closed(closed: &mut watch::Receiver<bool>) {
        let _ = closed.wait_for(|closed| *closed).await.map(|_| ());
    }

    async fn next_status(
        changes: &mut Option<broadcast::Receiver<StatusAt>>,
    ) -> Result<StatusAt, broadcast::error::RecvError> {
        match changes {
            Some(changes) => changes.recv().await,
            None => std::future::pending().await,
        }
    }
}

use request_watch::{ConnectionClosed, Left, LeftWatch, RequestWatch};

/// The answer to a request whose requester left it before an approver
/// decided, with its connection still open: nothing was done.
fn withdrawn_msg(left: Left, nothing_done: &str) -> DaemonMessage {
    match left {
        Left::Interrupted => error_msg(
            "requester_interrupted",
            &format!(
                "the requesting window was interrupted before an approver decided, so {nothing_done}"
            ),
        ),
        Left::TurnEnded | Left::Disconnected => error_msg(
            "approval_timeout",
            &format!("the requester ended its turn before an approver decided, so {nothing_done}"),
        ),
    }
}

/// [`withdrawn_msg`] for a `send_message` or `send_handoff`: nothing was put
/// in the window's inbox.
fn send_withdrawn_msg(left: Left) -> DaemonMessage {
    withdrawn_msg(left, "nothing was sent")
}

/// [`withdrawn_msg`] for a request to open a window.
fn open_withdrawn_msg(left: Left) -> DaemonMessage {
    withdrawn_msg(left, "no window was opened")
}

/// [`withdrawn_msg`] for an `interrupt_window` or `close_window`.
fn control_withdrawn_msg(left: Left) -> DaemonMessage {
    withdrawn_msg(left, "the window was left as it was")
}

/// Who a request on this connection sends as: the window it identified as,
/// when the registry still holds it, or else the connection's caller, which
/// is no window. Read from the same record as [`envelope_from`], so an
/// envelope's sender and its `from` never disagree.
fn sender_from(requester: Option<&WindowInfo>, state: &ConnectionState) -> Sender {
    match requester {
        Some(window) => Sender::Window(window.window_id.clone()),
        None => Sender::External(state.caller.id),
    }
}

/// [`sender_from`] for a request that composes no envelope.
fn sender_of(registry: &WindowRegistry, state: &ConnectionState) -> Sender {
    sender_from(requester_window(registry, state.origin()).as_ref(), state)
}

/// Turns the requester's registry record into the envelope's `from` value.
fn envelope_from(requester: Option<&WindowInfo>) -> EnvelopeFrom {
    match requester {
        Some(window) => EnvelopeFrom::Window {
            id: window.window_id.clone(),
            name: window.name.clone(),
            cwd: window.cwd.clone(),
        },
        None => EnvelopeFrom::External,
    }
}

/// Refuses an operation nobody is connected to approve.
///
/// Shared by the gate, which learns it from a failed submit, and by the
/// pre-judgement that asks before opening a window, so both refusals read the
/// same to a caller.
fn deny_no_approver(tool: DestructiveTool) -> DaemonMessage {
    deny_msg(tool, DenyReason::ApprovalRequired)
}

/// The refusal for a `role` paired with a launch profile that declares no way
/// to hand its CLI yagura's bridge, so yagura cannot promise the role reaches
/// the window. It names the argument and never the value.
fn role_unsupported_msg() -> DaemonMessage {
    DaemonMessage::Error {
        code: "invalid_argument".to_string(),
        message: "this launch profile does not declare how to give its CLI yagura's MCP bridge, so a role cannot be delivered to its window".to_string(),
        rejected_argument: Some(RejectedArgument::Role.wire_name().to_string()),
    }
}

/// The refusal for an open request whose arguments exclude one another.
fn exclusivity_msg(error: OpenWindowExclusivityError) -> DaemonMessage {
    error_msg("invalid_argument", &error.to_string())
}

/// The refusal for a window name that is taken or reserved.
fn name_taken_msg(refusal: &NameRefusal) -> DaemonMessage {
    DaemonMessage::Error {
        code: "name_taken".to_string(),
        message: refusal.to_string(),
        rejected_argument: Some(RejectedArgument::Name.wire_name().to_string()),
    }
}

/// Renders a refused window open, one answer per [`WindowOpenError`] variant.
fn window_open_error_msg(err: &WindowOpenError) -> DaemonMessage {
    match err {
        WindowOpenError::InvalidArgument { reason, argument } => DaemonMessage::Error {
            code: "invalid_argument".to_string(),
            message: reason.clone(),
            rejected_argument: argument.map(|argument| argument.wire_name().to_string()),
        },
        WindowOpenError::NameTaken(refusal) => name_taken_msg(refusal),
        WindowOpenError::SpawnFailed(reason) => error_msg("spawn_failed", reason),
        WindowOpenError::ResourceExhausted => error_msg(
            "resource_exhausted",
            "the daemon already holds the maximum number of windows",
        ),
        WindowOpenError::EnvironmentChanged => {
            continue_window::transcript_changed_msg(&err.to_string())
        }
        WindowOpenError::ShuttingDown => error_msg("invalid_state", "the daemon is shutting down"),
        WindowOpenError::AttachmentNotFound => plan::attachment_not_found_msg(),
        WindowOpenError::AttachmentUnwritable => {
            error_msg("internal", "the window's row could not be written")
        }
    }
}

/// Renders a refused destructive operation.
///
/// An undetectable status is reported as such to every caller alike:
/// the window's detected state is already readable through
/// `get_window_status`, so masking it here only cost the caller a diagnosis.
fn deny_msg(tool: DestructiveTool, reason: DenyReason) -> DaemonMessage {
    match reason {
        DenyReason::StatusUnknown(reason) => error_msg(
            "status_unknown",
            &format!(
                "the window's status could not be detected ({}), so this operation is refused",
                reason.phrase()
            ),
        ),
        DenyReason::ApprovalRequired => {
            error_msg("approval_required", &approval_required_message(tool, false))
        }
        DenyReason::PlaybookBroken => {
            error_msg("approval_required", &approval_required_message(tool, true))
        }
    }
}

/// Explains *why* the operation needed an approval it did not get, so that an
/// operator can tell a broken policy file apart from the ordinary case where
/// the tool simply needs a human and none is available.
fn approval_required_message(tool: DestructiveTool, playbook_broken: bool) -> String {
    if playbook_broken {
        return format!(
            "the configured playbook failed to load, so {} is denied",
            tool.as_tool_name()
        );
    }
    format!(
        "no approver is connected, so {} is denied",
        tool.as_tool_name()
    )
}

/// The one place a completed wait is answered.
///
/// Every outcome -- including the two that surface as errors -- is enqueued
/// through the fail-closed `reply()` path: a `wait_result` that silently
/// vanished under back pressure would leave the caller waiting forever, so a
/// queue that cannot take it marks the connection broken instead.
///
/// Every answer is built from what `outcome` carries and nothing else: the
/// window is never read back here, so a reported status is always one the
/// wait actually observed. `target_status` is what the caller asked to wait
/// for, which is the status a `Reached` settled on by definition.
fn send_wait_result(
    outbound: &Arc<Outbound>,
    window_id: &str,
    outcome: WaitOutcome,
    target_status: WindowStatus,
) {
    let message = match outcome {
        WaitOutcome::Reached => DaemonMessage::WaitResult {
            window_id: window_id.to_string(),
            outcome: "reached".to_string(),
            status: target_status,
        },
        WaitOutcome::Timeout { current } => DaemonMessage::WaitResult {
            window_id: window_id.to_string(),
            outcome: "timeout".to_string(),
            status: current.status(),
        },
        // The target can never be reached now.
        WaitOutcome::ChildExited { .. } => child_exited_msg(),
        // A dropped status sender means the window is gone from the registry.
        WaitOutcome::Detached => window_not_found_msg(),
    };
    outbound.reply(&message);
}

impl std::fmt::Debug for IpcServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IpcServer")
            .field("endpoint", &self.endpoint)
            .field("registry", &self.registry)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use yagura_protocol::DetectedStatus;

    use super::*;

    /// Well-formed, so the request reaches the window lookup.
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    /// On a paused clock, reached only once nothing else can run: a handler
    /// that has not answered by then is waiting on something other than time.
    const UNTIL_IDLE: Duration = Duration::from_secs(3600);

    /// A peer captured as this process, as a connection from it would be.
    fn this_process() -> VerifiedPeer {
        let pid = std::process::id();
        let start = yagura_os::process_start(pid)
            .expect("this process's start is read")
            .expect("this process runs");
        VerifiedPeer {
            process: Some(PeerProcess {
                pid,
                start,
                executable: std::env::current_exe().expect("this process's executable is read"),
            }),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn identify_waits_for_an_open_in_progress_before_answering() {
        let registry = Arc::new(WindowRegistry::new(DaemonConfig::default()));
        let server = IpcServer::new(Arc::clone(&registry), "unused", DaemonConfig::default());
        let (tx, mut rx) = mpsc::channel(8);
        let outbound = Outbound::new(tx);
        let mut state = ConnectionState::new(0, &this_process(), None);
        let opening = registry.begin_opening("w-pending", "pending");

        let identify = server.handle_identify(&outbound, &mut state, "w-pending", TOKEN, None);
        tokio::pin!(identify);
        assert!(
            tokio::time::timeout(UNTIL_IDLE, &mut identify)
                .await
                .is_err(),
            "identify must not answer while the window's open is in progress"
        );
        assert!(rx.try_recv().is_err());

        drop(opening);
        let outcome = tokio::time::timeout(UNTIL_IDLE, identify)
            .await
            .expect("identify must answer once the open ends");
        assert!(matches!(outcome, FrameOutcome::Continue));
        assert_eq!(
            rx.try_recv().ok(),
            Some(encode_frame(&window_not_found_msg()))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_hook_status_event_waits_for_an_open_in_progress_before_answering() {
        let registry = Arc::new(WindowRegistry::new(DaemonConfig::default()));
        let server = IpcServer::new(Arc::clone(&registry), "unused", DaemonConfig::default());
        let (tx, mut rx) = mpsc::channel(8);
        let outbound = Outbound::new(tx);
        let opening = registry.begin_opening("w-pending", "pending");

        let peer = this_process();
        let event = server.handle_status_event(
            &outbound,
            peer.process.as_ref(),
            TOKEN,
            "hook-child",
            WindowStatus::WaitingApproval,
            Some("w-pending"),
        );
        tokio::pin!(event);
        assert!(
            tokio::time::timeout(UNTIL_IDLE, &mut event).await.is_err(),
            "a hook must not be refused while the window's open is in progress"
        );
        assert!(rx.try_recv().is_err());

        drop(opening);
        tokio::time::timeout(UNTIL_IDLE, event)
            .await
            .expect("the hook must be answered once the open ends");
        assert_eq!(
            rx.try_recv().ok(),
            Some(encode_frame(&window_not_found_msg()))
        );
    }

    #[tokio::test]
    async fn an_exit_seen_before_exited_is_published_gives_no_code_to_any_reader() {
        let registry = Arc::new(WindowRegistry::new(DaemonConfig::default()));
        let server = IpcServer::new(Arc::clone(&registry), "unused", DaemonConfig::default());
        let (opened, _holder) = registry
            .open_played(OpenWindowRequest {
                command: vec!["played-child".to_owned()],
                cwd: None,
                name: None,
                vendor: None,
                detection: None,
                on_name_taken: OnNameTaken::default(),
            })
            .await;
        let entry = registry.get(&opened.window_id).expect("registered");
        entry
            .session()
            .observe_exit_unannounced(crate::pty::ChildExit { code: Some(0) });
        let report = entry.status_report();
        assert_ne!(report.at.status.status(), WindowStatus::Exited);

        assert_eq!(registry.list()[0].exit_code, None, "the window list");
        assert!(
            matches!(
                entry.status_changed(report),
                DaemonPush::StatusChanged {
                    exit_code: None,
                    ..
                }
            ),
            "the status push"
        );

        let (tx, mut rx) = mpsc::channel(8);
        let outbound = Outbound::new(tx);
        let state = ConnectionState::new(0, &this_process(), None);
        server
            .handle_get_window_status(&outbound, &state, &opened.window_id)
            .await;
        let frame = rx.try_recv().expect("the status reply is sent");
        let (body, _) = frame_decode(&frame)
            .expect("a valid frame")
            .expect("a whole frame");
        match yagura_protocol::decode_daemon_message(body).expect("a daemon message") {
            DaemonMessage::WindowStatus {
                status, exit_code, ..
            } => {
                assert_ne!(status, WindowStatus::Exited);
                assert_eq!(exit_code, None, "the status reply");
            }
            other => panic!("expected the status reply, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_request_whose_process_could_not_be_captured_is_refused_by_the_lineage_gate() {
        let registry = Arc::new(WindowRegistry::new(DaemonConfig::default()));
        let (opened, _holder) = registry
            .open_played(OpenWindowRequest {
                command: vec!["played-child".to_owned()],
                cwd: None,
                name: None,
                vendor: None,
                detection: None,
                on_name_taken: OnNameTaken::default(),
            })
            .await;
        let entry = registry.get(&opened.window_id).expect("registered");
        let gate = credentialed::LineageGate::new(DaemonConfig::default().max_windows);

        let daemon = this_process();
        assert!(
            gate.judge(Arc::clone(&entry), daemon.process.as_ref())
                .await
                .is_ok(),
            "the daemon itself is let through, so a refusal below is the missing peer's"
        );
        assert_eq!(
            gate.judge(entry, None).await.err(),
            Some(credentialed::LineageRefused)
        );
    }

    /// The status `lost` first among a full channel's worth of `kept` ones,
    /// published before the watch can read any: it is told only that it lagged
    /// behind, and reads on from the oldest of `kept`.
    fn confirm_unseen(entry: &WindowEntry, lost: &[DetectedStatus], kept: [DetectedStatus; 2]) {
        let mut missed = entry.subscribe_status();
        let kept = kept
            .into_iter()
            .cycle()
            .take(crate::window::STATUS_BROADCAST_CAPACITY);
        for status in lost.iter().copied().chain(kept) {
            entry.confirm(status);
        }
        assert_eq!(
            missed.try_recv().err(),
            Some(broadcast::error::TryRecvError::Lagged(lost.len() as u64)),
            "exactly the lost ones are missed"
        );
    }

    /// What a lagging watch still reads is judged as usual: a status that ends
    /// a turn ends the request if the requester was seen `Running` before. An
    /// end that was itself missed, or whose `Running` was, goes unseen until the
    /// next turn's end: a known limit, not a promise.
    #[tokio::test]
    async fn a_turn_end_among_missed_statuses_is_seen_only_if_the_requester_was_seen_running() {
        use DetectedStatus::{Running, WaitingApproval, WaitingInput};

        let registry = Arc::new(WindowRegistry::new(DaemonConfig {
            detection_dir: Some(concat!(env!("CARGO_MANIFEST_DIR"), "/detection").into()),
            ..DaemonConfig::default()
        }));
        let (opened, _holder) = registry
            .open_played(OpenWindowRequest {
                command: vec!["played-child".to_owned()],
                cwd: None,
                name: None,
                vendor: None,
                detection: Some("codex-cli".to_owned()),
                on_name_taken: OnNameTaken::default(),
            })
            .await;
        let entry = registry.get(&opened.window_id).expect("registered");
        assert!(entry.abandons_calls_at_turn_end());
        let (tx, _rx) = mpsc::channel(8);
        let outbound = Arc::new(Outbound::new(tx));
        let state = ConnectionState::new(0, &this_process(), None);
        assert!(state.caller.settle_window(&opened.window_id));
        tokio::time::pause();

        entry.confirm(Running);
        let mut left = RequestWatch::quiet(&registry, &outbound, &state).left;
        confirm_unseen(&entry, &[WaitingInput], [WaitingApproval, WaitingInput]);
        assert_eq!(
            tokio::time::timeout(UNTIL_IDLE, left.wait()).await.ok(),
            Some(Left::TurnEnded),
            "it was running when it called, and the last status says it no longer is"
        );

        let mut left = RequestWatch::quiet(&registry, &outbound, &state).left;
        confirm_unseen(&entry, &[Running], [WaitingApproval, WaitingInput]);
        assert_eq!(
            tokio::time::timeout(UNTIL_IDLE, left.wait()).await.ok(),
            None,
            "nothing it read says a turn was running"
        );
        entry.confirm(Running);
        entry.confirm(WaitingInput);
        assert_eq!(
            tokio::time::timeout(UNTIL_IDLE, left.wait()).await.ok(),
            Some(Left::TurnEnded),
            "the next turn's end ends it"
        );
    }

    #[tokio::test]
    async fn a_push_handed_to_a_request_answer_carries_no_correlation_id_and_spends_no_answer() {
        let push = DaemonMessage::ModelChoices {
            request_id: 1,
            profile: "played".to_owned(),
            source: None,
            choices: Vec::new(),
            error: None,
        };
        let (tx, mut rx) = mpsc::channel(8);
        let connection = Arc::new(ConnectionOutbound::new(tx));
        let handles = [
            (
                "a handle that is not racing",
                connection.answer_for(Some(7)),
            ),
            (
                "a handle racing for one answer",
                connection.answer_for(Some(7)).for_one_answer(),
            ),
        ];
        for (which, handle) in handles {
            handle.reply(&push);
            handle.reply(&DaemonMessage::Pong);
            let mut sent = Vec::new();
            while let Ok(frame) = rx.try_recv() {
                let (body, _) = frame_decode(&frame)
                    .expect("a valid frame")
                    .expect("a whole frame");
                sent.push(
                    yagura_protocol::decode_correlated_daemon_message(body)
                        .expect("a daemon message"),
                );
            }
            assert_eq!(
                sent,
                [(None, push.clone()), (Some(7), DaemonMessage::Pong)],
                "{which}: a push carries no correlation id and the answer after it still carries the request's"
            );
        }
    }
}
