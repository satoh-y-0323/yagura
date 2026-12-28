//! The WebView boundary: the canonical Tauri event set.
//!
//! Every field name here is `snake_case` and is mirrored verbatim by the
//! TypeScript narrowing layer (`gui/src/`), per the cross-boundary naming
//! rule (Rust is the source of truth).

use serde::{Deserialize, Serialize};
use yagura_protocol::{
    ApprovalRequest, McpRegistrationAction, McpRegistrationStatusInfo, McpRegistrationStep,
    ModelChoice, ModelChoiceSource, StatusBoot, StatusDetail, TaskReportMark, UnknownReason,
    WindowInfo, WindowStatus, WithdrawReason,
};

use crate::recovery_state::RecoveryStatus;

/// An attach found the child process already exited
/// (`attached.child_exited == true`). Payload: [`ExitPayload`].
///
/// A child that exits while its window is attached is reported by
/// [`EVENT_STATUS`] reporting `exited`, which carries the exit code.
pub const EVENT_EXIT: &str = "session://exit";

/// A window's link to the daemon moved, or an attach reported where it
/// stands. The only source of a window's connection phase: a command's result
/// never sets it. Payload: [`WindowLinkPayload`].
pub const EVENT_WINDOW_LINK: &str = "session://window-link";

/// The control connection reached a daemon start it had not announced, so
/// what belongs to a daemon start (its health, its profiles) should be read
/// again. Payload: [`DaemonConnectedPayload`].
///
/// A WebView that starts listening after one has gone out reads the last
/// one with its own request.
pub const EVENT_DAEMON_CONNECTED: &str = "session://daemon-connected";

/// A confirmed status transition of the child process. Payload:
/// [`StatusPayload`].
pub const EVENT_STATUS: &str = "session://status";

/// The daemon's current window list (polling). Payload:
/// [`WindowListPayload`].
pub const EVENT_WINDOW_LIST: &str = "session://window-list";

/// The approver connection's pending queue must be replaced wholesale: sent
/// once, before the per-item [`EVENT_APPROVAL_REQUESTED`] events, whenever
/// approver registration completes (fresh or after a reconnect). Payload:
/// [`ApprovalResetPayload`].
pub const EVENT_APPROVAL_RESET: &str = "session://approval-reset";

/// A destructive operation needs a human decision. Sent once per pending
/// request right after [`EVENT_APPROVAL_RESET`], and again, individually,
/// whenever a new request arrives while already registered. Payload:
/// [`ApprovalRequestedPayload`].
pub const EVENT_APPROVAL_REQUESTED: &str = "session://approval-requested";

/// A pending request is no longer actionable (decided elsewhere, timed out,
/// or its requester disconnected). Payload: [`ApprovalWithdrawnPayload`].
pub const EVENT_APPROVAL_WITHDRAWN: &str = "session://approval-withdrawn";

/// This connection's `register_approver` attempt was refused (the
/// peer executable did not match `--approver-exe`, or the daemon has none
/// configured). Payload: [`ApprovalRegistrationRefusedPayload`].
pub const EVENT_APPROVAL_REGISTRATION_REFUSED: &str = "session://approval-registration-refused";

/// A chat room changed in a way a human should see. Payload:
/// [`ChatChangedPayload`].
pub const EVENT_CHAT_CHANGED: &str = "session://chat-changed";

/// The chat rooms, or who takes part in one, changed, so a displayed roster
/// should be read again. Payload: [`ChatParticipantsChangedPayload`].
pub const EVENT_CHAT_PARTICIPANTS_CHANGED: &str = "session://chat-participants-changed";

/// A chat room's history was cleared, or the room was deleted, so what the
/// WebView holds for it is stale. Payload: [`ChatHistoryClearedPayload`].
pub const EVENT_CHAT_HISTORY_CLEARED: &str = "session://chat-history-cleared";

/// A plan's stored content changed, so a displayed copy should be read
/// again. Payload: [`PlanChangedPayload`].
pub const EVENT_PLAN_CHANGED: &str = "session://plan-changed";

/// The model list a `list_model_choices` request asked for is ready or could
/// not be taken. Payload: [`ModelChoicesPayload`].
pub const EVENT_MODEL_CHOICES: &str = "session://model-choices";

/// One profile's MCP registration state, read for a `list_mcp_registrations`
/// request. Payload: [`McpRegistrationStatusPayload`].
pub const EVENT_MCP_REGISTRATION_STATUS: &str = "session://mcp-registration-status";

/// The outcome of a `run_mcp_registration` request. Payload:
/// [`McpRegistrationResultPayload`].
pub const EVENT_MCP_REGISTRATION_RESULT: &str = "session://mcp-registration-result";

/// Daemon recovery moved to a new status. Payload:
/// [`DaemonRecoveryPayload`].
///
/// Only status *changes* are pushed, so a WebView that starts listening
/// after one has gone out reads the current status with its own request
/// rather than waiting for the next change.
pub const EVENT_DAEMON_RECOVERY: &str = "session://daemon-recovery";

/// The control connection came to, or left, a daemon that speaks another wire
/// revision than this build. Payload: [`DaemonCompatibilityPayload`].
pub const EVENT_DAEMON_COMPATIBILITY: &str = "session://daemon-compatibility";

/// A clicked desktop notice's target was kept for the WebView, after the main
/// window was brought forward. No payload: the WebView takes the target with
/// `take_pending_desktop_notice`. A notice whose target cannot be read only
/// brings the main window forward and sends nothing.
pub const EVENT_DESKTOP_NOTICE_ACTIVATED: &str = "desktop-notice://activated";

/// Whether the system shows yagura's desktop notices changed, as read again
/// when the main window came back to the front. Payload:
/// [`DesktopNoticeAvailabilityPayload`], the shape
/// `get_desktop_notice_availability` answers with.
pub const EVENT_DESKTOP_NOTICE_AVAILABILITY: &str = "desktop-notice://availability";

/// This GUI lost its instance's GUI presence while running. No payload: the
/// WebView reads the presence with `get_gui_presence`.
pub const EVENT_GUI_PRESENCE_LOST: &str = "gui-presence://lost";

/// Payload of [`EVENT_DESKTOP_NOTICE_AVAILABILITY`] and the answer of
/// `get_desktop_notice_availability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DesktopNoticeAvailabilityPayload {
    /// The availability's kebab-case name.
    pub availability: &'static str,
}

/// Payload of [`EVENT_EXIT`].
#[derive(Debug, Clone, Serialize)]
pub struct ExitPayload {
    /// The window this exit event belongs to (protocol v2).
    pub window_id: String,
    /// Exit code of the child process; `None` when it could not be
    /// determined.
    pub exit_code: Option<i32>,
}

/// The state a [`WindowLinkPayload`] reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowLinkState {
    /// Not attached yet, or attaching again after the link went down.
    Connecting,
    /// Attached to a live child.
    Attached,
    /// The window could not be reached; the next window-list poll tries
    /// again.
    Lost,
    /// Another GUI took the window over; this one never reconnects it.
    Superseded,
}

/// Why a window's link was lost: a fixed code, never a rendered error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkLostReason {
    /// The reconnect after the connection dropped gave up.
    ReconnectFailed,
    /// An attach of the window failed.
    AttachFailed,
}

/// Payload of [`EVENT_WINDOW_LINK`].
#[derive(Debug, Clone, Serialize)]
pub struct WindowLinkPayload {
    /// The window whose link this is.
    pub window_id: String,
    /// Where the link stands.
    pub state: WindowLinkState,
    /// Why the link was lost; present on [`WindowLinkState::Lost`] only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<LinkLostReason>,
    /// Larger than the epoch of every link report before it, of any window.
    pub epoch: u64,
}

/// Payload of [`EVENT_DAEMON_CONNECTED`]. All keys are always present.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DaemonConnectedPayload {
    /// The boot the daemon answered with; `None` from a daemon that names
    /// none, which is announced on every control connection.
    pub status_boot: Option<StatusBoot>,
    /// English text the WebView shows verbatim when this client started the
    /// daemon with the weaker detachment fallback
    /// (`DetachedSpawn::used_fallback`), so it names the consequence. On Unix
    /// `setsid` detachment has no such fallback, so it is never set there.
    pub spawn_warning: Option<String>,
    /// Whether the daemon speaks the wire revision this build speaks. When it
    /// does not, the GUI writes it nothing but the revision probe.
    pub compatible: bool,
}

/// Payload of [`EVENT_STATUS`].
///
/// `Deserialize` is derived alongside `Serialize` even though nothing in the
/// desktop layer decodes this payload: it is what lets this crate's own tests
/// read back a body in the shape a WebView receives, including one produced
/// before an optional key existed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusPayload {
    /// The window this status transition belongs to (protocol v2).
    pub window_id: String,
    /// The new (confirmed) status of the child process.
    pub status: WindowStatus,
    /// Why `status` is `Unknown`, if it is. Omitted from the wire when
    /// `None`, so a peer predating this field still decodes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_reason: Option<UnknownReason>,
    /// The generation of the status pair this event reports, forwarded
    /// verbatim from `DaemonMessage::StatusChanged`. `None` when the daemon
    /// predates the field, which the WebView treats as "always apply".
    /// Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_rev: Option<u64>,
    /// The daemon boot `status_rev` was counted in, forwarded verbatim from
    /// `DaemonMessage::StatusChanged`: the WebView orders by the pair.
    /// Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_boot: Option<StatusBoot>,
    /// The window's task-report mark, forwarded verbatim from
    /// `DaemonMessage::StatusChanged`; the WebView orders it on its own key.
    /// Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_report: Option<TaskReportMark>,
    /// The exit code of a window reporting `exited`, forwarded verbatim from
    /// `DaemonMessage::StatusChanged`. `None` for any other status, or when
    /// the code could not be determined. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// When the window entered `status`, forwarded verbatim from
    /// `DaemonMessage::StatusChanged`. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_at_ms: Option<u64>,
    /// What the window's CLI said about `status`, forwarded verbatim from
    /// `DaemonMessage::StatusChanged`. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_detail: Option<StatusDetail>,
}

/// Payload of [`EVENT_WINDOW_LIST`].
#[derive(Debug, Clone, Serialize)]
pub struct WindowListPayload {
    /// Every window the daemon reported on this poll.
    pub windows: Vec<WindowInfo>,
}

/// Payload of [`EVENT_APPROVAL_RESET`].
#[derive(Debug, Clone, Serialize)]
pub struct ApprovalResetPayload {
    /// Every request pending at the moment registration completed.
    pub requests: Vec<ApprovalRequest>,
}

/// Payload of [`EVENT_APPROVAL_REQUESTED`].
#[derive(Debug, Clone, Serialize)]
pub struct ApprovalRequestedPayload {
    /// The request awaiting a decision.
    pub request: ApprovalRequest,
}

/// Payload of [`EVENT_APPROVAL_WITHDRAWN`].
#[derive(Debug, Clone, Serialize)]
pub struct ApprovalWithdrawnPayload {
    /// The request that is no longer pending.
    pub request_id: String,
    /// Why the request ended. The protocol's own enum: an unrecognized wire
    /// value decodes as `WithdrawReason::Unknown` (forward compatibility)
    /// rather than failing the frame.
    pub reason: WithdrawReason,
}

/// Payload of [`EVENT_APPROVAL_REGISTRATION_REFUSED`].
///
/// Fieldless on purpose: a unit struct or `()` would serialize to JSON
/// `null`, which the TypeScript boundary's object narrowing rejects. This
/// struct serializes to `{}` instead.
#[derive(Debug, Clone, Serialize)]
pub struct ApprovalRegistrationRefusedPayload {}

/// Payload of [`EVENT_CHAT_CHANGED`].
#[derive(Debug, Clone, Serialize)]
pub struct ChatChangedPayload {
    /// The room whose state changed.
    pub room_id: String,
    /// The sequence number of the message that triggered the change.
    pub seq: u64,
    /// The room's `needs_user` state at the moment of this push.
    pub needs_user: bool,
}

/// Payload of [`EVENT_CHAT_PARTICIPANTS_CHANGED`].
///
/// Fieldless on purpose, serializing to `{}` rather than `null` for the same
/// reason as [`ApprovalRegistrationRefusedPayload`].
#[derive(Debug, Clone, Serialize)]
pub struct ChatParticipantsChangedPayload {}

/// Payload of [`EVENT_CHAT_HISTORY_CLEARED`].
#[derive(Debug, Clone, Serialize)]
pub struct ChatHistoryClearedPayload {
    /// The room that was cleared or deleted.
    pub room_id: String,
}

/// Payload of [`EVENT_PLAN_CHANGED`].
#[derive(Debug, Clone, Serialize)]
pub struct PlanChangedPayload {
    /// The plan that changed.
    pub plan_id: String,
}

/// Payload of [`EVENT_MODEL_CHOICES`].
#[derive(Debug, Clone, Serialize)]
pub struct ModelChoicesPayload {
    /// The id the request was sent with.
    pub request_id: u64,
    /// The profile whose models were listed.
    pub profile: String,
    /// Where the list came from, `None` when the profile declares no source.
    pub source: Option<ModelChoiceSource>,
    /// The models found, in the source's order.
    pub choices: Vec<ModelChoice>,
    /// Why the list could not be taken, `None` on success.
    pub error: Option<String>,
}

/// Payload of [`EVENT_MCP_REGISTRATION_STATUS`].
#[derive(Debug, Clone, Serialize)]
pub struct McpRegistrationStatusPayload {
    /// The id the list request was sent with.
    pub request_id: u64,
    /// The row's state as the daemon read it.
    pub status: McpRegistrationStatusInfo,
}

/// Payload of [`EVENT_MCP_REGISTRATION_RESULT`].
#[derive(Debug, Clone, Serialize)]
pub struct McpRegistrationResultPayload {
    /// The id the run request was sent with.
    pub request_id: u64,
    /// The profile whose registration was changed.
    pub profile: String,
    /// What was done.
    pub action: McpRegistrationAction,
    /// The steps taken, in the order they ran.
    pub steps: Vec<McpRegistrationStep>,
    /// Why the operation failed, `None` on success.
    pub error: Option<String>,
    /// The row's state read again after the operation.
    pub status: McpRegistrationStatusInfo,
    /// A copy of the last result the daemon sent right after this connection
    /// registered, not the completion of a live change.
    pub replay: bool,
}

/// Payload of [`EVENT_DAEMON_RECOVERY`].
#[derive(Debug, Clone, Serialize)]
pub struct DaemonRecoveryPayload {
    /// The status recovery has moved to.
    pub status: RecoveryStatus,
    /// The generation of this change, which orders it against every other
    /// delivery of a status -- including the one a fresh WebView reads.
    pub rev: u64,
}

/// Payload of [`EVENT_DAEMON_COMPATIBILITY`]. The default is the value before
/// any change: not open to an unusable daemon, at generation 0.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DaemonCompatibilityPayload {
    /// Whether the control connection is open to a daemon that speaks
    /// another wire revision than this build.
    pub incompatible: bool,
    /// The generation of this change, which orders it against every other
    /// delivery of the value -- including the one a fresh WebView reads.
    pub rev: u64,
}

/// What the daemon answered an attach with (`DaemonMessage::Attached`). Read
/// in the core only: the window's link reaches the WebView as
/// [`EVENT_WINDOW_LINK`] and [`EVENT_EXIT`].
#[derive(Debug, Clone)]
pub struct AttachResponse {
    /// Whether the child process has already exited.
    pub child_exited: bool,
    /// Exit code of the child process when `child_exited` is true; `None`
    /// when it could not be determined.
    pub exit_code: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `unknown_reason` is an `Option`, and `skip_serializing_if`
    /// omits the key entirely rather than emitting `null` when there is
    /// nothing to report, matching the TypeScript boundary's key-omission
    /// contract for every other optional field on this payload family.
    #[test]
    fn status_payload_omits_unknown_reason_key_when_none() {
        let payload = StatusPayload {
            window_id: "window-a".to_owned(),
            status: WindowStatus::Running,
            unknown_reason: None,
            status_rev: Some(1),
            status_boot: None,
            task_report: None,
            exit_code: None,
            status_at_ms: None,
            status_detail: None,
        };
        let json = serde_json::to_value(&payload).unwrap();
        assert!(!json.as_object().unwrap().contains_key("unknown_reason"));
    }

    #[test]
    fn status_payload_carries_unknown_reason_key_when_some() {
        let payload = StatusPayload {
            window_id: "window-a".to_owned(),
            status: WindowStatus::Unknown,
            unknown_reason: Some(UnknownReason::ScreenLost),
            status_rev: Some(1),
            status_boot: None,
            task_report: None,
            exit_code: None,
            status_at_ms: None,
            status_detail: None,
        };
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["unknown_reason"], "screen_lost");
    }

    /// The status generation as this layer forwards it: the same optional
    /// `status_rev` key the daemon's own wire shapes carry, so the WebView
    /// orders push and list observations of one window by a single name.
    #[test]
    fn status_payload_omits_status_rev_key_when_none() {
        let payload = StatusPayload {
            window_id: "window-a".to_owned(),
            status: WindowStatus::Running,
            unknown_reason: None,
            status_rev: None,
            status_boot: None,
            task_report: None,
            exit_code: None,
            status_at_ms: None,
            status_detail: None,
        };
        let json = serde_json::to_value(&payload).unwrap();
        assert!(!json.as_object().unwrap().contains_key("status_rev"));
    }

    #[test]
    fn status_payload_wire_key_for_the_generation_is_literally_status_rev() {
        let payload = StatusPayload {
            window_id: "window-a".to_owned(),
            status: WindowStatus::Running,
            unknown_reason: None,
            status_rev: Some(7),
            status_boot: Some(yagura_protocol::StatusBoot { origin: 7, seq: 3 }),
            task_report: None,
            exit_code: None,
            status_at_ms: None,
            status_detail: None,
        };
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["status_rev"], 7);
        assert_eq!(
            json["status_boot"],
            serde_json::json!({"origin": 7, "seq": 3})
        );
    }

    #[test]
    fn status_payload_decodes_a_body_predating_the_status_rev_key() {
        let body = r#"{"window_id":"window-a","status":"running"}"#;
        let payload: StatusPayload = serde_json::from_str(body).unwrap();
        assert_eq!(
            payload,
            StatusPayload {
                window_id: "window-a".to_owned(),
                status: WindowStatus::Running,
                unknown_reason: None,
                status_rev: None,
                status_boot: None,
                task_report: None,
                exit_code: None,
                status_at_ms: None,
                status_detail: None,
            }
        );
    }

    #[test]
    fn status_payload_round_trips_with_a_generation_and_a_reason() {
        let payload = StatusPayload {
            window_id: "window-a".to_owned(),
            status: WindowStatus::Unknown,
            unknown_reason: Some(UnknownReason::ScreenLost),
            status_rev: Some(42),
            status_boot: None,
            task_report: None,
            exit_code: None,
            status_at_ms: None,
            status_detail: None,
        };
        let json = serde_json::to_string(&payload).unwrap();
        let back: StatusPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(back, payload);
    }
}
