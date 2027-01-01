//! `yagura-protocol`: the wire protocol shared between the yagura GUI (client)
//! and the yagura daemon.
//!
//! This crate has no I/O of its own beyond reading the files a window's holder
//! leaves ([`holder`]). It only defines:
//! - the length-prefixed JSON framing (LPJF) used on top of the IPC transport
//!   (Windows named pipe / Unix domain socket),
//! - the two message enums (`ClientMessage` for client-to-daemon, `DaemonMessage`
//!   for daemon-to-client) with their internally-tagged JSON representation,
//! - the frames between the daemon and a window's holder ([`holder`]), and
//! - the frames between the daemon and a window's MCP relay ([`relay`]).
//!
//! # How this wire may be extended
//!
//! The GUI talks only to a daemon that reports its own wire revision. The
//! doors a CLI runs, the CLI itself and a window's MCP relay are built and
//! installed separately, so they regularly meet a daemon of another build, and
//! a daemon regularly meets such a peer. The three rules below are what keeps
//! an extension from breaking such a meeting. They are stated here and nowhere
//! else; anything that needs them points at this module instead of restating
//! them.
//!
//! ## R1: client to daemon
//!
//! An extension that carries the caller's *intent* must not be added as a new
//! field on an existing [`ClientMessage`] variant. A daemon built before that
//! field decodes the message, drops the unknown key, and acts as though the
//! intent had never been expressed -- while the caller is told the request
//! succeeded. Give a new intent a new `type` instead, which an older daemon
//! refuses by name, or establish the peer's wire revision before sending it.
//!
//! ## R2: daemon to client
//!
//! Adding an optional field to a [`DaemonMessage`] is allowed, but its absence
//! must mean nothing beyond "the peer does not carry this field". A reader
//! that turns absence into a value -- a default, a denial, an empty result --
//! attributes that value to every peer older than the field, silently and
//! wrongly.
//!
//! ## R3: adding a value to an enum that travels on the wire
//!
//! Before adding a value, check whether that enum accepts strings it does not
//! know: `serde`'s catch-all attribute on a fallback variant is the only thing
//! that makes it do so, and each enum on this wire either carries it or does
//! not. An enum without it rejects an unknown string, and because these enums
//! sit inside messages, the rejection fails the decode of the whole frame --
//! a peer built before the value loses the entire message, not just the field.
//! So either the enum already has the catch-all variant, or the peer's wire
//! revision has to be established before a message carrying the new value is
//! sent.
//!
//! # Wire revisions
//!
//! [`PROTOCOL_REVISION`] names the wire this build implements; the GUI talks
//! only to a daemon that reports the same revision. The protocol tests hold a
//! frozen inventory of the wire for every revision ever minted. Changing
//! anything a peer can observe means raising the revision and minting a new
//! frozen inventory beside it.
//!
//! Revision 10 adds the model-alias messages (`list_model_choices`,
//! `save_model_aliases`, `add_model_choices` and their answers).
//!
//! Revision 11 adds `set_profile_enabled` with its answer and the `enabled`
//! field of [`ProfileInfo`].
//!
//! Revision 12 adds `get_approval_settings`, `set_auto_approve` and
//! `set_plan_approval_required` with their answers, and the
//! [`ApprovalSettingsInfo`] / [`ToolAutoApprove`] / [`PlaybookState`] types
//! those answers carry.
//!
//! Revision 13 adds `list_mcp_registrations` and `run_mcp_registration` with
//! their answers and pushes, and the `McpRegistration*` types they carry.
//!
//! Revision 14 adds `status_reports_missing` to [`WindowInfo`] and
//! `hook_entries` (of `McpRegistrationHookEntry`) to [`McpRegistrationRow`],
//! and drops `ttl_ms` from `status_event`. Both new fields are optional on
//! decode and a frame still carrying `ttl_ms` decodes with it ignored, so no
//! message needs a revision gate.
//!
//! Revision 15 drops `add_model_choices` and its answer: a profile's user file
//! is now laid over the shipped profile, so the shipped model list always
//! applies and there is nothing left to add.
//!
//! Revision 16 adds `get_profile_detail` and `set_profile_command` with their
//! answers, and the [`ProfileDetailEntry`] / [`ProfileCommandDetail`] types
//! they carry.
//!
//! Revision 17 replaces `attach` with `attach_at`, which carries the size the
//! caller will draw the window at, and renames `scrollback_b64` to `screen_b64`
//! in `attached` and `resync`: the daemon no longer replays raw output but
//! sends the window's terminal model as escape sequences. The old request is
//! a new `type` under R1, so a daemon built before this revision refuses
//! `attach_at` by name; the renamed answer fields are not readable by an older
//! client, which is why the revision is raised.
//!
//! Revision 18 adds the structured input messages (`key`, `text`, `paste`,
//! `pointer`, `wheel`, `focus`) and the types they carry: the daemon turns
//! them into bytes with the window's terminal modes.
//!
//! Revision 19 makes the daemon the window's only terminal: `attach_at` is
//! renamed `attach_view`, `attached` loses `screen_b64`, and `output` and
//! `resync` give way to `frame`, which carries the window's cells as the
//! daemon's model holds them. The client acknowledges each frame
//! (`frame_ack`), sends its theme colors (`set_palette`), reports whether the
//! window is on screen (`set_visible`), asks for the selected text
//! (`copy_selection`, answered by `selection_text`), clears the selection
//! (`clear_selection`) and scrolls the view (`scroll_view`). An older
//! client's `attach_at` is refused by name. Raw input bytes (`input`) are
//! gone: a client sends input only as the structured messages of revision 18.
//!
//! Revision 20 adds `get_daemon_health`, answered with `daemon_health`: the
//! problems that keep the daemon from opening windows.
//!
//! Revision 21 drops `initial_window_failed` from [`DaemonProblemKind`]: the
//! daemon starts with no window, so there is no start-up window to fail. A
//! `status_event` without `window_id` is now refused as `invalid_argument`
//! instead of being attributed to the first window the daemon opened.
//!
//! Revision 22 adds the doors a CLI's hook reads a window's inbox through:
//! `deliver_context`, `deliver_take` and `deliver_wait`, answered with
//! `delivery`, and `report_session`, answered with `session_recorded`.
//!
//! Revision 23 answers a handoff with `taken`, `undelivered_timeout` or
//! `undelivered_no_delivery` in place of what a composer was seen to do, and
//! adds `unavailable_kind` and `unavailable_guidance` ([`ProfileGuidance`])
//! to [`ProfileInfo`].
//!
//! Revision 24 adds the [`DaemonMessage::ChatParticipantsChanged`] push, sent
//! to every approver when a chat room appears or who takes part in one
//! changes.
//!
//! Revision 25 makes a window's name unique among the windows that are
//! running. An open request says what to do when its name is taken
//! (`on_name_taken`: `refuse`, the default, or `number`), a refusal is the
//! `name_taken` error, and `window_opened`, `task_window_opened` and
//! `handoff_sent` carry the `name` the window was given. A `"` is no longer
//! accepted in a window name.
//!
//! Revision 26 lets an approver remove chat history. `clear_chat_room` empties
//! a room's messages and deliveries (answered with `chat_room_cleared`) and
//! `delete_chat_room` removes a workspace room that has no window left in it
//! (answered with `chat_room_deleted`; `room_in_use` while a window that has
//! not exited belongs to it). Either one is followed by a `chat_history_cleared` push
//! to every approver. [`ChatRoomInfo`] gains `has_open_windows`. A message's
//! `seq` never goes back, so a reader's `after_seq` stays valid.
//!
//! Revision 27 adds `set_default_palettes` ([`DefaultPalettes`]): the colors
//! the GUI would draw a new window with, which the daemon keeps and answers a
//! window's color queries with until a view sends that window its own.
//!
//! Revision 28 lets a registration have no command of its own:
//! [`McpRegistrationRow`]'s `add` and `remove` become optional and are left
//! out when absent, and `hook_entries` is renamed `entries`
//! ([`McpRegistrationEntry`]), since it now lists every entry registration
//! writes into a CLI's files. [`McpRegistrationStatusInfo`] gains
//! `refused_by_claim`, the pointer of a claim that makes Register and Update
//! refuse, and [`ProfileInfo`] gains `limits` ([`ProfileLimit`]), what a
//! launchable profile cannot do on this host. A client built before this
//! revision reads a row without `add` as malformed, so the GUI and the daemon
//! must be the same version.
//!
//! Revision 29 adds tickets, a workspace's record of what is to be done.
//! `list_ticket_workspaces` (approver-only, answered with
//! `ticket_workspace_list`), `list_tickets` (answered with `ticket_list`),
//! `get_ticket`, `create_ticket`, `update_ticket` and `add_ticket_result`
//! (answered with `ticket_detail`) and `set_milestone` (answered with
//! `milestone_set`) read and write them. A `ticket_changed` push, sent only to
//! approvers, names the workspace whose tickets changed. `create_plan` may
//! name the `ticket` the plan is made from, and [`PlanInfo`] carries it back.
//! State, field and milestone names are opaque strings on the wire, since the
//! user's settings define them.
//!
//! Revision 30 lets a registration row carry a `notice`, a sentence the
//! profile wants its user to read before registering ([`McpRegistrationRow`]),
//! and adds `launch_context` to [`ProfileCapability`], the launch capability a
//! profile's limits name when the room's introduction cannot be passed on the
//! command line. Both are additive: a peer that predates them reads a row
//! without a `notice` as having none, and reads `launch_context` as
//! [`ProfileCapability::Unknown`].
//!
//! Revision 31 adds `run_hook`, the one request a `--hook <profile-id> <Event>`
//! door sends: the daemon looks the event up in the named profile's
//! `[hook_events]` and answers with `delivery`, or with `hook_input_wanted`
//! when the event reads values from the hook's input.
//!
//! Revision 32 makes `pong` a point a client can sync on: for a connection
//! attached to a window, it comes after the frames for everything that
//! window's daemon side had received when the `ping` was read (see
//! [`ClientMessage::Ping`]). The messages keep their shape.
//!
//! Revision 33 lets a door confirm a take before it prints: `deliver_context`,
//! `deliver_take`, `deliver_wait` and `run_hook` gain `held`, and a held read's parcels
//! stay the daemon's until the door sends `deliver_done` on the same
//! connection, answered with `deliver_confirmed`. A read without `held` is
//! settled before it is answered.
//!
//! Revision 34 makes a door print before it says so. One request, `door_read`
//! ([`ClientMessage::DoorRead`]), replaces the four held reads and names the
//! door in `door` ([`Door`]); the daemon keeps what it took until the door sends
//! `deliver_printed` ([`ClientMessage::DeliverPrinted`], never answered) or its
//! connection ends, and a connection that ends first gives the parcels back. The
//! answer, [`DaemonMessage::Delivery`], carries `hook_timeout_sec`: the time the
//! CLI gives the hook, which the door measures its own end against. The reads of
//! revision 33 and `deliver_done` are answered with nothing to print, for a door
//! built before this revision.
//! The same revision drops `send_keys` and its answer `keys_sent`: the daemon
//! no longer writes into a window's input on an agent's behalf.
//! It also adds `withdraw_message` ([`ClientMessage::WithdrawMessage`], answered
//! with [`DaemonMessage::MessageWithdrawn`]), which takes back an envelope still
//! waiting, and reports what waits in a window's inbox: `queued_count` in
//! [`WindowInfo`] and `window_status`, and `queued_ids` in `window_status`.
//! It also adds `build_launch_overlay` ([`ClientMessage::BuildLaunchOverlay`],
//! answered with [`DaemonMessage::LaunchOverlay`]): the overlay door of a
//! window whose CLI runs in another environment asks for the window's launch
//! overlay.
//!
//! Revision 35 adds an optional `task_report` ([`TaskReportMark`]) to
//! [`WindowInfo`] and `status_changed`: whether a plan task window's report to
//! its owner still stands. A body without the key decodes as `None`, which is
//! what a daemon predating this revision means by sending nothing.
//!
//! Revision 36 replaces the mark's `standing` with `state` ([`ReportState`]):
//! the report stands, or it was released by a new instruction, or it has no
//! reader. A revision 35 mark, and a state this build does not know, decode as
//! [`ReportState::Unknown`].
//!
//! Revision 37 adds an optional `exit_code` to `status_changed`: the code of a
//! window that reports `exited`, or `None` when the code could not be
//! determined. It removes the `exit` message, which no daemon sent. From this
//! revision an `exit_code` of `-1` is a real code, not a stand-in for
//! "unknown". It also adds an optional `boot` to
//! `protocol_revision`: the daemon start that answered.
//!
//! Revision 38 adds an optional `correlation_id` (an unsigned 64-bit integer)
//! beside the `type` of any frame. A request may carry one, and the answer to
//! it carries the same value back, so a caller can tell which request an
//! answer is for. A frame without the key reads and answers as before; a
//! pushed message carries none. A `correlation_id` that is not an unsigned
//! 64-bit integer makes the frame malformed. [`read_frame_label`] reads the key
//! and the `type` of a frame apart from decoding its variant, so a frame that
//! does not decode can still be answered by name.
//!
//! Revision 39 adds the window's mark ([`WindowMark`], derived from the window
//! ID by [`window_mark`]): an optional `mark` in [`WindowInfo`], which the
//! daemon always sends to the GUI; `mark`, `status` and `profile` in
//! [`ApprovalRequester`] for a window; and `mark` and an optional `profile` in
//! [`ApprovalTarget`]. `profile` is the launch profile the window was opened
//! from, absent for a window opened from a raw argv. `rename_window` is
//! answered only for the registered approver; any other connection gets
//! `auth_failed`. A window name may no longer start or end with a blank
//! character nor lack a visible one ([`validate_window_name`]).
//!
//! Revision 40 adds an optional `ticket_ref` to each [`PlanSummary`] of
//! `list_plans`: the workspace and number (`PlanTicketRef`) of the ticket the
//! plan was made from. What a peer sends is unchanged.
//!
//! Revision 41 lets an approver connection follow an MCP registration change
//! across connections. `list_mcp_registrations` is no longer refused while a
//! change runs, and a new request on the same connection cancels the previous
//! one. The result of `run_mcp_registration` is pushed to every registered
//! approver, not only the connection that asked. The answer to a listing
//! carries `running`, the change in progress ([`McpRunningChange`]) or none.
//! Right after `register_approver` is answered, the daemon sends the last
//! finished result once to that connection alone with `replay` set, so a
//! connection that missed it can settle. A connection the daemon decides to
//! close is closed at once and the peer reads EOF.
//!
//! Revision 42 removes tickets from the daemon: the seven ticket requests
//! (`list_ticket_workspaces`, `list_tickets`, `get_ticket`, `create_ticket`,
//! `update_ticket`, `add_ticket_result` and `set_milestone`), their four
//! answers and the `ticket_changed` push are gone, and a peer that sends or
//! expects them is not understood. A plan names the ticket it was made from as
//! one opaque string: `create_plan` takes `ticket_ref` in place of `ticket`,
//! [`PlanInfo`] carries `ticket_ref` in place of `ticket`, and
//! [`PlanSummary::ticket_ref`] is that string in place of a workspace and a
//! number. A reference is checked by [`validate_ticket_ref`].
//!
//! Revision 43 gives a window a role and a role a prompt. `get_role` reads one
//! role's row and prompt (a named read is for any identified connection, an
//! unnamed one reads the calling window's own role and is for a window only)
//! and `save_role_prompt` writes or deletes one role's prompt file (approver
//! only); both are answered with `role_detail`, which carries the row and a
//! [`RolePromptDetail`]. `save_roles` takes `carry_prompts`
//! ([`PromptCarry`]), the prompt files that follow a renamed row; it is
//! omitted from the wire when empty. Each row of `role_list` carries `prompt`,
//! a [`RolePromptSummary`] beside the four keys of the row. A prompt that
//! cannot be read is reported by a [`RolePromptUnreadableReason`] and never by
//! its text. `open_window_from_profile` may leave `profile` out and takes an
//! optional `role`: a role alone opens the window from the profile its row
//! names. Each [`RestoreCandidate`] carries the `role` its window was opened
//! with, absent when it had none. [`validate_open_window_exclusivity`] now
//! takes `role` and checks `command` with `role` right after `command` with
//! `profile`, refusing it with [`OpenWindowExclusivityError::RoleWithCommand`];
//! a role beside `detection`, `vendor` or a lone launch option is refused as a
//! profile is. Each [`ProfileInfo`] of `profile_list` carries `takes_role`, true
//! when the profile declares a way to hand its CLI yagura's MCP bridge on this
//! host, and an open request that names a role together with a profile whose
//! `takes_role` is false is refused with `invalid_argument` and
//! `rejected_argument` `role` before any approval is asked. `save_role_prompt`
//! takes `seen_text`, the prompt the sender last saw (omitted when it saw
//! none), `role_detail` carries `moved_aside` (omitted when false), and a
//! [`RolePromptSummary`] gains `waiting` for a prompt that sits in
//! `roles/removed/` until a save that stopped part way is settled (the role's
//! own place is not read).
//! [`ProfileUnavailableKind`] gains `invalid_detection`, and the three requests
//! that open a window from a profile (`open_window_from_profile`,
//! `open_task_window` and `send_handoff`) refuse a profile `profile_list`
//! reports as not launchable with the error code `profile_unavailable`,
//! carrying the listed reason as the message.
//!
//! Revision 44 lets a window leave a long text with the daemon and point to it
//! by id. `write_attachment`, `read_attachment` and `delete_attachment` are
//! new, answered with `attachment_written`, `attachment_read` and
//! `attachment_deleted`; an id the caller cannot read, or that does not exist,
//! is refused with the error code `attachment_not_found`
//! ([`validate_attachment_id`] gives the shape of an id, and a read returns at
//! most [`ATTACHMENT_READ_MAX_BYTES`] unless the last character crosses it).
//! `write_attachment` takes an optional `append_to`, which adds to an
//! attachment the caller wrote and has not yet pointed anything at.
//! `send_report` takes `attachment_id` in place of `path`, and a received or a
//! recorded report carries `attachment_id` in place of `path`. `send_handoff`
//! takes an optional `attachment_id`, and a plan task carries an optional
//! `instruction_attachment_id`. A window bound to a task is not sent the other
//! tasks' instructions and reports by `get_plan`. These fields are added to
//! existing variants because their only sender is the MCP side of the same
//! daemon build, and the GUI establishes the peer's revision before it talks,
//! which satisfies R1.
//!
//! Revision 45 tells the GUI since when a window is in its status and what its
//! CLI said about it. [`WindowInfo`] and `status_changed` carry an optional
//! `status_at_ms`, the wall-clock time the status began, and an optional
//! `status_detail` ([`StatusDetail`]): one line of what the CLI asks the user
//! or is doing, or that it said nothing, and since when. A `status_changed` may now repeat the
//! pair it last reported when only the detail changed. A hook door says it can
//! read text with `reads_text` in [`Door::Hook`], and only such a door is sent
//! the new [`HookPointerKind::Text`], answered with [`HookInputValue::Text`]:
//! both enums refuse a value they do not know (R3), so a door built before
//! this revision is asked for what it was always asked for, and its window
//! reports no detail. `reads_text` carries what the door can do, not what its
//! caller wants, so a daemon that drops it loses nothing the door was promised
//! (R1).
//!
//! Revision 46 tells an approver how long a request still waits. An
//! [`ApprovalRequest`] carries an optional `remaining_ms`, the length left
//! before the daemon denies the request by itself, counted when the request is
//! handed over: when it is pushed, and again in the pending list a newly
//! registered approver is given. An approver that ignores it decides as before
//! (R1).
//!
//! Revision 47 gives [`DaemonMessage::PlanList`] an order: the plans come as
//! they were made, the oldest first, where they came in the order of their
//! random ids, so a client may tell the oldest plan from the list. A
//! [`PlanTaskInfo`] carries `window_opened`, whether a window was ever opened
//! for the task: a daemon start clears the `window_id` of a window that is
//! gone, and without this the task read as one that never started.
//!
//! Revision 48 lets `wait_for_report` return for a child window that waits for
//! approval or exited without a report. [`DaemonMessage::Reports`] carries an
//! optional `window_events` ([`WindowEvent`]): which window, and what
//! happened. Such an answer carries no report, as one whose wait timed out
//! does, so a caller that ignores the field waits again as it did before.
//!
//! Revision 49 tells the answer to a question apart from a permission. A
//! [`StatusDetail`] carries `wants_answer` (omitted when false) when the CLI's
//! own hook said that the window waits for an answer, and so do an
//! [`ApprovalRequester`] and an [`ApprovalTarget`] beside their status. The
//! status stays `waiting_approval`, so a peer that does not know the field
//! reads the wait as it did before (R1).
//!
//! Revision 50 lets the daemon learn where a window's CLI keeps the transcript
//! of its conversation. A hook door says it can send a path whole with
//! `reads_path` in [`Door::Hook`], and only such a door is sent the new
//! [`HookPointerKind::Path`], answered with [`HookInputValue::Path`]: as with
//! `reads_text`, a door built before this revision is asked for what it was
//! always asked for (R3). [`WindowInfo`] carries an optional
//! `transcript_known`, whether the daemon knows the place; the place itself is
//! in no message the daemon sends.
//!
//! Revision 51 lets the user go on with a window's work in another CLI. An
//! approver asks for the place of a window's transcript
//! ([`ClientMessage::GetTranscriptPlace`], answered with
//! [`DaemonMessage::TranscriptPlaceTold`]) and has a new window opened that is
//! handed it ([`ClientMessage::ContinueWindow`]); every other caller is refused
//! both, so the place is told to the user alone. A place also tells when the
//! folder its CLI usually uses is itself a link
//! ([`TranscriptUsual::Linked`]), and a check has a time limit
//! ([`TranscriptBlock::TimedOut`]). [`WindowInfo`] carries an
//! optional `transcript_expected`, whether the window's CLI tells its place at
//! all, and an optional `continues` ([`Continuation`]), which window's work it
//! goes on with and whether its CLI has started on it. A [`ProfileInfo`]
//! carries `takes_launch_prompt`: absence decodes as `false`, so a daemon
//! without it offers no receiver (R1). It also carries `launch_args`, what the
//! profile adds to its command for a window alone.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub mod holder;
mod input_modes;
pub mod relay;

pub use input_modes::{
    InputModes, KITTY_DISAMBIGUATE, KITTY_REPORT_ALL_KEYS, KITTY_SUPPORTED_FLAGS, MouseTracking,
};
mod screen_copy;
pub use screen_copy::{
    MAX_SCREEN_LINE_BYTES, MAX_ZEROWIDTH_PER_CELL, SCREEN_ROWS_BUDGET, ScreenCell, ScreenCopy,
    ScreenCursor, ScreenLine, ScreenPush, ScreenRows,
};

/// The wire revision this build implements.
///
/// The value is a whole number that only ever increases, by one per change to
/// anything a peer can observe on the wire. It is what a peer reports when
/// asked which wire it speaks, and what the GUI compares against before it
/// uses a daemon at all.
pub const PROTOCOL_REVISION: u32 = 51;

/// The largest column count, and the largest row count, a window takes.
///
/// [`ClientMessage::Resize`] with `cols` outside
/// `MIN_WINDOW_COLS..=MAX_WINDOW_DIMENSION` or `rows` outside
/// `MIN_WINDOW_ROWS..=MAX_WINDOW_DIMENSION` is refused by the daemon and
/// changes nothing.
pub const MAX_WINDOW_DIMENSION: u16 = 1000;

/// The fewest columns a window takes: the narrowest screen the daemon's
/// terminal model can hold.
pub const MIN_WINDOW_COLS: u16 = 2;

/// The fewest rows a window takes.
pub const MIN_WINDOW_ROWS: u16 = 1;

/// Whether `cols` x `rows` is a size a window takes: `cols` within
/// [`MIN_WINDOW_COLS`]`..=`[`MAX_WINDOW_DIMENSION`] and `rows` within
/// [`MIN_WINDOW_ROWS`]`..=`[`MAX_WINDOW_DIMENSION`].
#[must_use]
pub const fn window_size_within_limit(cols: u16, rows: u16) -> bool {
    cols >= MIN_WINDOW_COLS
        && cols <= MAX_WINDOW_DIMENSION
        && rows >= MIN_WINDOW_ROWS
        && rows <= MAX_WINDOW_DIMENSION
}

/// How long a hook door waits for one answer of the daemon.
pub const DOOR_ANSWER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The most vendors one [`DefaultPalettes`] may assign a palette to; the
/// daemon refuses a larger one as `invalid_argument`.
pub const DEFAULT_PALETTES_MAX_VENDORS: usize = 256;

/// The most JSON bytes (as [`encode_daemon_message`] produces them) one
/// [`Frame`] part may take; a larger frame is split into several parts by
/// row range.
pub const FRAME_BUDGET_BYTES: usize = 8 * 1024 * 1024;

/// The environment variable carrying a window's id to the process it runs.
pub const WINDOW_ID_ENV: &str = "YAGURA_WINDOW_ID";

/// The environment variable carrying a window's status token to the process
/// it runs. Its value is a credential and must never appear in an argv or a
/// log; the only file that holds it is a window's credentials file.
pub const STATUS_TOKEN_ENV: &str = "YAGURA_STATUS_TOKEN";

/// The environment variable naming the yagura instance a process belongs to.
pub const INSTANCE_ENV: &str = "YAGURA_INSTANCE";

/// The environment variable marking a window: its value is the registration
/// name (`yagura` or `yagura-<id>`) of the instance whose daemon opened the
/// window. The daemon of every instance, the default one included, sets it in
/// each window's process over any inherited value, and on a Windows host
/// forwards it into WSL through `WSLENV`. It is never used to resolve an
/// endpoint, and is not one of [`MCP_CHANNEL_ENV_VARS`].
///
/// The MCP bridge given [`FOR_INSTANCE_FLAG`] reads it only as "inside a
/// window" and takes the window's instance from [`INSTANCE_ENV`], since a
/// daemon that predates the mark leaves an outer window's value in place; a
/// bridge without the flag compares this value with its own registration.
/// Where a hook door leaves an invalid `--for-instance` for its argument
/// parsing to reject, the bridge has no later parsing and steps down on an
/// invalid flag or mark instead; neither falls back to the default instance.
pub const WINDOW_SERVER_ENV: &str = "YAGURA_WINDOW_SERVER";

/// The environment variable marking a window's side: its value names the
/// side (Windows or Unix) of the daemon that opened the window.
///
/// A relay or a hook door reaches only a daemon of its own side, so in a
/// window whose mark names the other side, or neither side, the relay steps
/// down and the door stays silent before any instance name is compared. The
/// spellings (`windows`, `unix`) are `yagura_os::side_mark`'s.
pub const WINDOW_HOST_ENV: &str = "YAGURA_WINDOW_HOST";

/// The environment variable carrying the path of the MCP bridge executable
/// to a window's process, so a CLI's MCP configuration can start the bridge
/// without naming a path of its own.
pub const MCP_BRIDGE_ENV: &str = "YAGURA_MCP_BRIDGE";

/// Every mark a daemon sets in, or lets pass to, a window's process. A new
/// mark of a window belongs here.
pub const WINDOW_MARK_ENV_VARS: [&str; 6] = [
    WINDOW_ID_ENV,
    STATUS_TOKEN_ENV,
    INSTANCE_ENV,
    MCP_BRIDGE_ENV,
    WINDOW_SERVER_ENV,
    WINDOW_HOST_ENV,
];

/// The environment variables the MCP bridge reads to reach its window's
/// daemon and identify itself as that window, in this order.
pub const MCP_CHANNEL_ENV_VARS: [&str; 3] = [WINDOW_ID_ENV, STATUS_TOKEN_ENV, INSTANCE_ENV];

/// The argument of a hook door and of the MCP bridge that names a credentials
/// file (see [`window_credentials`]).
pub const CREDENTIALS_FLAG: &str = "--credentials";

/// The most bytes of a credentials file that are read; a larger file names no
/// window. A window id and a token fit in a small fraction of it.
pub const CREDENTIALS_FILE_MAX_BYTES: u64 = 4096;

/// The window a process claims to belong to: its id and the token that proves it.
#[derive(Clone, PartialEq, Eq)]
pub struct WindowCredentials {
    /// The id of the window.
    pub window_id: String,
    /// The window's status token. A credential: never logged or printed.
    pub token: String,
}

impl std::fmt::Debug for WindowCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowCredentials")
            .field("window_id", &self.window_id)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// The argument of the MCP bridge that names the profile it was started for
/// (see [`Declaration`]).
pub const PROFILE_FLAG: &str = "--profile";

/// What a process claiming a window states about itself, beside the
/// credentials that prove the claim. Self-stated: it keeps yagura's own
/// parts from claiming the wrong window, not a party holding the token.
///
/// Fields are only ever added, each optional with its absence meaning
/// "states nothing about it".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declaration {
    /// The id of the profile whose registration or launch started the
    /// claimant.
    pub profile: String,
}

/// The value of `--credentials` in `args` (the command line without the program
/// name); `None` when it is absent, empty, repeated or missing its value.
#[must_use]
pub fn credentials_path_arg(args: &[String]) -> Option<std::path::PathBuf> {
    single_flag_value(args, CREDENTIALS_FLAG).map(Into::into)
}

/// The [`Declaration`] `args` (the command line without the program name)
/// makes through [`PROFILE_FLAG`]; `None` when the profile flag is absent,
/// empty, repeated or missing its value.
#[must_use]
pub fn declaration_arg(args: &[String]) -> Option<Declaration> {
    single_flag_value(args, PROFILE_FLAG).map(|profile| Declaration {
        profile: profile.clone(),
    })
}

/// The argument of a hook door and of the MCP bridge that names the
/// registration (`yagura` or `yagura-<id>`) the command was written for.
pub const FOR_INSTANCE_FLAG: &str = "--for-instance";

/// What `args` (the command line without the program name) say through
/// [`FOR_INSTANCE_FLAG`]. Only the shape of the arguments is read here; whether
/// the value names a registration is the caller's to judge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForInstanceArg<'a> {
    /// The flag is not given.
    Absent,
    /// The flag is given once, followed by this value (which may be empty).
    Named(&'a str),
    /// The flag is given more than once, or is the last argument.
    Malformed,
}

/// Reads [`FOR_INSTANCE_FLAG`] from `args` (the command line without the
/// program name); see [`ForInstanceArg`].
#[must_use]
pub fn for_instance_arg(args: &[String]) -> ForInstanceArg<'_> {
    let mut values = flag_values(args, FOR_INSTANCE_FLAG);
    match (values.next(), values.next()) {
        (None, _) => ForInstanceArg::Absent,
        (Some(Some(value)), None) => ForInstanceArg::Named(value),
        _ => ForInstanceArg::Malformed,
    }
}

/// The argument after each occurrence of `flag` in `args`; `None` for an
/// occurrence that is the last argument.
fn flag_values<'a>(
    args: &'a [String],
    flag: &'a str,
) -> impl Iterator<Item = Option<&'a String>> + 'a {
    args.iter()
        .enumerate()
        .filter(move |(_, arg)| *arg == flag)
        .map(move |(at, _)| args.get(at + 1))
}

fn single_flag_value<'a>(args: &'a [String], flag: &'a str) -> Option<&'a String> {
    let mut values = flag_values(args, flag);
    match (values.next(), values.next()) {
        (Some(Some(value)), None) if !value.is_empty() => Some(value),
        _ => None,
    }
}

/// The one decision of which window a process belongs to, shared by the hook
/// doors and the MCP bridge. In order: both environment values when neither is
/// empty (or invalid Unicode); otherwise the JSON object
/// `{"window_id":"<id>","token":"<hex>"}` in `file`, when it can be read within
/// [`CREDENTIALS_FILE_MAX_BYTES`] and neither field is empty; otherwise `None`,
/// i.e. outside any window. An empty value is no value, since a CLI can only
/// spell "unset" as empty.
///
/// `open` opens the file, only when the environment does not decide. This crate
/// does not depend on the operating-system layer, so the caller passes the open
/// that refuses anything but a regular file (`yagura_os::open_regular_file`).
#[must_use]
pub fn window_credentials(
    env_window_id: Option<std::ffi::OsString>,
    env_token: Option<std::ffi::OsString>,
    file: Option<&std::path::Path>,
    open: impl FnOnce(&std::path::Path) -> std::io::Result<std::fs::File>,
) -> Option<WindowCredentials> {
    let from_env = |value: Option<std::ffi::OsString>| {
        value
            .and_then(|value| value.into_string().ok())
            .filter(|value| !value.is_empty())
    };
    if let (Some(window_id), Some(token)) = (from_env(env_window_id), from_env(env_token)) {
        return Some(WindowCredentials { window_id, token });
    }
    read_credentials_file(file?, open)
}

/// This process's command line without the program name. An argument that is
/// not valid Unicode is read with each invalid part as U+FFFD rather than
/// panicking as `std::env::args` does.
#[must_use]
pub fn process_args() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .unwrap_or_else(|arg| arg.to_string_lossy().into_owned())
        })
        .collect()
}

/// [`window_credentials`] over this process's environment and the
/// `--credentials` argument of `args`; `open` is as for [`window_credentials`].
#[must_use]
pub fn process_window_credentials(
    args: &[String],
    open: impl FnOnce(&std::path::Path) -> std::io::Result<std::fs::File>,
) -> Option<WindowCredentials> {
    window_credentials(
        std::env::var_os(WINDOW_ID_ENV),
        std::env::var_os(STATUS_TOKEN_ENV),
        credentials_path_arg(args).as_deref(),
        open,
    )
}

fn read_credentials_file(
    path: &std::path::Path,
    open: impl FnOnce(&std::path::Path) -> std::io::Result<std::fs::File>,
) -> Option<WindowCredentials> {
    use std::io::Read;

    #[derive(Deserialize)]
    struct CredentialsFile {
        window_id: String,
        token: String,
    }

    let mut bytes = Vec::new();
    open(path)
        .ok()?
        .take(CREDENTIALS_FILE_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if u64::try_from(bytes.len()).ok()? > CREDENTIALS_FILE_MAX_BYTES {
        return None;
    }
    let parsed: CredentialsFile = serde_json::from_slice(&bytes).ok()?;
    (!parsed.window_id.is_empty() && !parsed.token.is_empty()).then_some(WindowCredentials {
        window_id: parsed.window_id,
        token: parsed.token,
    })
}

/// The fixed enumeration of a child process window's runtime states.
///
/// The values are transmitted over IPC as lowercase `snake_case` strings and
/// are vendor-neutral (no vendor-specific variants).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowStatus {
    /// The child process is currently running.
    Running,
    /// The child process is waiting for input from the user.
    WaitingInput,
    /// The child process is waiting for user approval or acknowledgement.
    WaitingApproval,
    /// The child process has been interrupted (e.g., by `Ctrl+C`).
    Interrupted,
    /// The child process is running but producing no output (quiescent).
    Idle,
    /// The child process has exited.
    Exited,
    /// The status is unknown or could not be determined.
    Unknown,
}

/// The reason [`DetectedStatus::Unknown`] carries when a window's status
/// cannot be determined more specifically.
///
/// Transmitted over IPC as a `snake_case` string and persisted to SQLite the
/// same way ([`UnknownReason::as_wire`] / [`UnknownReason::from_wire_str`]
/// are the single conversion point both uses share). A
/// reader that meets a string outside this set never guesses: `serde`
/// deserialization fails, and so does `from_wire_str`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownReason {
    /// No usable detection definition is assigned to the window.
    NoDefinition,
    /// The screen matches no rule of the detection definition.
    NoRuleMatched,
    /// The screen model was lost and has not been trusted again.
    ScreenLost,
    /// The detection task stopped reporting for this window.
    DetectorStopped,
    /// The window just opened and nothing has been judged yet.
    NotYetJudged,
    /// A detection rule or a status event reported the status as unknown.
    DeclaredUnknown,
}

impl UnknownReason {
    /// The English phrase used in log lines and refusal messages (e.g. `"the
    /// window's status could not be detected ({phrase}), so this operation is
    /// refused"`).
    pub fn phrase(self) -> &'static str {
        match self {
            Self::NoDefinition => "no usable detection definition",
            Self::NoRuleMatched => "the screen matches no detection rule",
            Self::ScreenLost => "the screen model was lost",
            Self::DetectorStopped => "the detection task stopped",
            Self::NotYetJudged => "nothing has been judged yet",
            Self::DeclaredUnknown => "a rule or a status event reported unknown",
        }
    }

    /// The `snake_case` wire string this variant serializes to (matches
    /// `#[serde(rename_all = "snake_case")]`).
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::NoDefinition => "no_definition",
            Self::NoRuleMatched => "no_rule_matched",
            Self::ScreenLost => "screen_lost",
            Self::DetectorStopped => "detector_stopped",
            Self::NotYetJudged => "not_yet_judged",
            Self::DeclaredUnknown => "declared_unknown",
        }
    }

    /// The inverse of [`UnknownReason::as_wire`]. Returns `None` for any
    /// string outside the six wire forms, including one a newer build
    /// persisted that this build does not recognize (the caller, e.g. the
    /// chat delivery store, decides whether that means "no reason" or an
    /// error).
    pub fn from_wire_str(s: &str) -> Option<Self> {
        match s {
            "no_definition" => Some(Self::NoDefinition),
            "no_rule_matched" => Some(Self::NoRuleMatched),
            "screen_lost" => Some(Self::ScreenLost),
            "detector_stopped" => Some(Self::DetectorStopped),
            "not_yet_judged" => Some(Self::NotYetJudged),
            "declared_unknown" => Some(Self::DeclaredUnknown),
            _ => None,
        }
    }
}

/// A window's detected runtime status, together with why it is `Unknown`
/// when it is.
///
/// Distinct from [`WindowStatus`], which [`DetectedStatus::status`] projects
/// to and which every existing readiness / destructive-operation gate keeps
/// matching on. There is deliberately no function that reconstructs a
/// `DetectedStatus` from a transmitted `(status, unknown_reason)` pair: the
/// emitting side guarantees `unknown_reason().is_some()` iff `status() ==
/// WindowStatus::Unknown`, and that invariant is not re-derived by every
/// consumer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedStatus {
    /// See [`WindowStatus::Running`].
    Running,
    /// See [`WindowStatus::WaitingInput`].
    WaitingInput,
    /// See [`WindowStatus::WaitingApproval`].
    WaitingApproval,
    /// See [`WindowStatus::Interrupted`].
    Interrupted,
    /// See [`WindowStatus::Idle`].
    Idle,
    /// See [`WindowStatus::Exited`].
    Exited,
    /// See [`WindowStatus::Unknown`], carrying why.
    Unknown(UnknownReason),
}

impl DetectedStatus {
    /// Projects to the wire-level [`WindowStatus`], discarding the reason.
    pub fn status(self) -> WindowStatus {
        match self {
            Self::Running => WindowStatus::Running,
            Self::WaitingInput => WindowStatus::WaitingInput,
            Self::WaitingApproval => WindowStatus::WaitingApproval,
            Self::Interrupted => WindowStatus::Interrupted,
            Self::Idle => WindowStatus::Idle,
            Self::Exited => WindowStatus::Exited,
            Self::Unknown(_) => WindowStatus::Unknown,
        }
    }

    /// The carried reason. `Some` exactly when `self` is `Unknown`.
    pub fn unknown_reason(self) -> Option<UnknownReason> {
        match self {
            Self::Unknown(reason) => Some(reason),
            Self::Running
            | Self::WaitingInput
            | Self::WaitingApproval
            | Self::Interrupted
            | Self::Idle
            | Self::Exited => None,
        }
    }

    /// Builds the `DetectedStatus` for every `WindowStatus` other than
    /// `Unknown`. Returns `None` for `Unknown`, which carries an
    /// [`UnknownReason`] this function has no way to supply.
    pub fn known(status: WindowStatus) -> Option<Self> {
        match status {
            WindowStatus::Running => Some(Self::Running),
            WindowStatus::WaitingInput => Some(Self::WaitingInput),
            WindowStatus::WaitingApproval => Some(Self::WaitingApproval),
            WindowStatus::Interrupted => Some(Self::Interrupted),
            WindowStatus::Idle => Some(Self::Idle),
            WindowStatus::Exited => Some(Self::Exited),
            WindowStatus::Unknown => None,
        }
    }
}

impl From<DetectedStatus> for WindowStatus {
    fn from(value: DetectedStatus) -> Self {
        value.status()
    }
}

/// The single implementation of the `[a-z0-9_-]{1,64}` character-set rule
/// shared by every identifier held to it across the daemon and its wire
/// protocol: a `StatusEvent` source name ([`is_valid_source`]), a detection
/// definition name (`yagura_daemon::detector::definition::is_valid_detection_name`)
/// and a launch profile identifier (`yagura_daemon::profile::validate_profile_id`)
/// all delegate here rather than restating the rule.
///
/// A value must be non-empty, at most 64 bytes long, and made up only of
/// ASCII lowercase letters, digits, hyphens and underscores. Every validated
/// value ends up as a filesystem path component in at least one caller, so
/// this admits no path separator, `..`, uppercase letter or empty input.
pub fn is_valid_token(value: &str) -> bool {
    if value.is_empty() || value.len() > 64 {
        return false;
    }
    value
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Whether `name` opens a device instead of a file on Windows: the stem
/// (everything before the first `.`) is `CON`, `PRN`, `AUX`, `NUL`, or `COM`
/// / `LPT` followed by one digit, compared without regard to ASCII case. An
/// extension does not help (`con.md` is still the console), so a name that
/// becomes a file name in a config directory must pass this too.
///
/// The digit `0` is reserved as well as `1`-`9`: refusing `COM0` and `LPT0`
/// is the safe side whether or not the platform documentation lists them.
///
/// This is the one implementation of the rule: role names, detection names
/// and the daemon's config-directory file names all call it rather than
/// restating it.
#[must_use]
pub fn is_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    let lower = stem.to_ascii_lowercase();
    if matches!(lower.as_str(), "con" | "prn" | "aux" | "nul") {
        return true;
    }
    let bytes = lower.as_bytes();
    bytes.len() == 4
        && (lower.starts_with("com") || lower.starts_with("lpt"))
        && bytes[3].is_ascii_digit()
}

/// Validates that a source name conforms to the allowed character set and length.
///
/// A valid source must:
/// - Be non-empty and at most 64 characters long
/// - Contain only ASCII lowercase letters, digits, hyphens, and underscores
///   (`[a-z0-9_-]`)
///
/// Delegates to [`is_valid_token`], shared by the receive and send sides so
/// the two cannot diverge.
pub fn is_valid_source(source: &str) -> bool {
    is_valid_token(source)
}

/// Maximum allowed length (in bytes) of a window display label.
///
/// The unit is UTF-8 bytes, not display columns: byte length is the only
/// measure the protocol layer can check without a font or locale, and it is
/// the same measure on both sides of the wire.
pub const WINDOW_NAME_MAX_BYTES: usize = 128;

/// Why an error enum rather than `()`: the daemon collapses every reason into
/// a single `invalid_argument` code on the wire, so a client that wants to
/// explain the rejection has to distinguish them before sending, and a unit
/// error type would force it to reimplement the rules.
///
/// "Label" covers both strings this rule guards: the window's display name
/// ([`validate_window_name`]) and its vendor badge
/// ([`validate_window_vendor`]), which the GUI renders side by side.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WindowNameError {
    /// The label is the empty string.
    #[error("window label must not be empty")]
    Empty,
    /// The label exceeds [`WINDOW_NAME_MAX_BYTES`].
    #[error("window label is {actual} bytes, exceeding the {max}-byte limit")]
    TooLong {
        /// The limit that was exceeded ([`WINDOW_NAME_MAX_BYTES`]).
        max: usize,
        /// The requested label's actual length in UTF-8 bytes.
        actual: usize,
    },
    /// The label contains a character that may not appear in a display label.
    ///
    /// The character itself is reported as a code point and never echoed
    /// verbatim in the message, so that a rejected label cannot smuggle
    /// control sequences into a log or a terminal through the error path.
    #[error("window label contains the forbidden character U+{:04X} at byte offset {at}", *ch as u32)]
    ForbiddenChar {
        /// Byte offset of the offending character within the label.
        at: usize,
        /// The offending character.
        ch: char,
    },
    /// The window name consists only of blank characters (whitespace and
    /// U+2800) and the joiners U+200C and U+200D, so it renders as nothing.
    #[error("window name has no visible character")]
    NoVisibleChar,
    /// The window name starts or ends with a blank character, so it renders
    /// like the name without it.
    ///
    /// The character is reported as a code point, as in
    /// [`WindowNameError::ForbiddenChar`].
    #[error("window name must not start or end with a blank character (U+{:04X} at byte offset {at})", *ch as u32)]
    SurroundingBlank {
        /// Byte offset of the blank character within the name.
        at: usize,
        /// The blank character.
        ch: char,
    },
}

/// Whether `ch` renders as a space: Unicode White_Space, or a character the GUI
/// draws as a space inside a name (U+2800 BRAILLE PATTERN BLANK).
///
/// The GUI's write-out rules own the second set; the fixture
/// `tests/fixtures/blank-looking-chars.json` pins it on both sides.
fn is_blank_looking(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{2800}'
}

/// Whether `text` has a character that is neither blank-looking nor one of the
/// glyph-shaping joiners U+200C and U+200D.
fn has_visible_char(text: &str) -> bool {
    text.chars()
        .any(|ch| !is_blank_looking(ch) && !matches!(ch, '\u{200C}' | '\u{200D}'))
}

/// Characters that may not appear in a window display label, nor (apart from
/// the line breaks and tabs each check allows) in the text checks built on
/// this set: handoff, message, chat and multi-line text, and a desktop
/// notice's title and body.
///
/// These either break single-line rendering (controls, newlines, line and
/// paragraph separators), let a label reorder the text around it and
/// impersonate another window (bidirectional embeddings, overrides, isolates
/// and the implicit marks LRM, RLM and ALM), or occupy no width at all, so
/// that two different labels render identically (zero-width space, word
/// joiner, byte-order mark).
///
/// U+200C (ZWNJ) and U+200D (ZWJ) are *not* forbidden even though they are
/// equally invisible: they select which glyph is rendered,
/// so Persian, Urdu and Indic labels and emoji ZWJ sequences are wrong
/// without them. The other invisible characters only steer line breaking or
/// byte-order signalling, neither of which a single-line label needs, so
/// rejecting those costs no legitimate label.
pub fn is_forbidden_label_char(ch: char) -> bool {
    matches!(ch,
        // C0 controls (includes LF and CR) and DEL.
        '\u{0000}'..='\u{001F}' | '\u{007F}'
        // C1 controls.
        | '\u{0080}'..='\u{009F}'
        // Line and paragraph separators.
        | '\u{2028}' | '\u{2029}'
        // Zero-width space and the bidirectional marks (U+200C ZWNJ and
        // U+200D ZWJ sit between them and stay allowed).
        | '\u{200B}' | '\u{200E}' | '\u{200F}'
        // Arabic letter mark, the implicit mark of the same kind as RLM.
        | '\u{061C}'
        // Word joiner and byte-order mark / zero-width no-break space.
        | '\u{2060}' | '\u{FEFF}'
        // Bidirectional embeddings / overrides and isolates.
        | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Validates a window display name: non-empty, at most
/// [`WINDOW_NAME_MAX_BYTES`] UTF-8 bytes, free of the characters listed
/// in [`WindowNameError::ForbiddenChar`]'s documentation and of `"`, which
/// would end a quoted `@"..."` mention early, with at least one visible
/// character, and neither starting nor ending with a blank character
/// (whitespace or U+2800), which would let it pass for the name without it.
///
/// This is the single source of truth for the rule, shared by the daemon
/// (which enforces it at every entry point that stores a name) and by
/// clients (which use it to explain a rejection before sending).
///
/// # Errors
///
/// Returns the first violation found, checked in the order empty ->
/// too long -> forbidden character -> no visible character -> blank edge.
pub fn validate_window_name(name: &str) -> Result<(), WindowNameError> {
    validate_visible_label(name, |ch| is_forbidden_label_char(ch) || ch == '"')
}

/// Settles a saved name for use as a new window name: strips the blank
/// characters (whitespace and U+2800) around it and returns it when the rest
/// passes [`validate_window_name`].
///
/// A name saved under an earlier, looser rule comes back through this before
/// it names a window again, so every window holds a name the current rule
/// accepts.
#[must_use]
pub fn settle_window_name(raw: &str) -> Option<String> {
    let settled = raw.trim_matches(is_blank_looking);
    validate_window_name(settled)
        .ok()
        .map(|()| settled.to_owned())
}

/// Validates a label that is displayed but never written as a window name:
/// the same rule as [`validate_window_name`] except that `"` is allowed,
/// because only a name has to fit inside a quoted `@"..."` mention.
///
/// # Errors
///
/// Same as [`validate_window_name`].
pub fn validate_display_label(label: &str) -> Result<(), WindowNameError> {
    validate_label(label, is_forbidden_label_char)
}

/// Validates a vendor identifier under the very same rule as
/// [`validate_window_name`].
///
/// The vendor is a display label too: the GUI renders it as a badge next to
/// the name in the window list, so a vendor value can reorder or shadow the
/// name it sits beside exactly as a name could. Sharing one implementation
/// rather than restating the rule is what keeps the two from drifting apart
/// and leaving one of the two labels unguarded.
///
/// # Errors
///
/// Same as [`validate_window_name`].
pub fn validate_window_vendor(vendor: &str) -> Result<(), WindowNameError> {
    validate_label(vendor, is_forbidden_label_char)
}

/// Why a plan's ticket reference was rejected.
///
/// The messages name the argument and never repeat the rejected value or any
/// part of it, so a refused reference cannot reach a log or a terminal through
/// the error path.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TicketRefError {
    /// The reference is the empty string.
    #[error("ticket_ref must not be empty")]
    Empty,
    /// The reference exceeds [`WINDOW_NAME_MAX_BYTES`].
    #[error("ticket_ref is {actual} bytes, exceeding the {max}-byte limit")]
    TooLong {
        /// The limit that was exceeded ([`WINDOW_NAME_MAX_BYTES`]).
        max: usize,
        /// The reference's actual length in UTF-8 bytes.
        actual: usize,
    },
    /// The reference contains a character [`is_forbidden_label_char`] names.
    #[error("ticket_ref contains a forbidden character at byte offset {at}")]
    ForbiddenChar {
        /// Byte offset of the offending character within the reference.
        at: usize,
    },
    /// The reference consists only of blank characters and the joiners U+200C
    /// and U+200D, so it renders as nothing.
    #[error("ticket_ref has no visible character")]
    NoVisibleChar,
    /// The reference starts or ends with a blank character, so it renders like
    /// the reference without it.
    #[error("ticket_ref must not start or end with a blank character (at byte offset {at})")]
    SurroundingBlank {
        /// Byte offset of the blank character within the reference.
        at: usize,
    },
}

/// Validates the reference to a plan's external ticket: one opaque string the
/// user's own tracker gives (for example `owner/repo#123`).
///
/// The rule is [`validate_display_label`] plus at least one visible character
/// and no blank character at either end. The daemon enforces it where a plan
/// is created and stores the string unchanged.
///
/// # Errors
///
/// Returns the first violation found, checked in the order empty -> too long
/// -> forbidden character -> no visible character -> blank edge.
///
/// # Examples
///
/// ```
/// use yagura_protocol::{TicketRefError, validate_ticket_ref};
///
/// assert_eq!(validate_ticket_ref("owner/repo#123"), Ok(()));
/// assert_eq!(validate_ticket_ref(""), Err(TicketRefError::Empty));
/// ```
pub fn validate_ticket_ref(reference: &str) -> Result<(), TicketRefError> {
    validate_visible_label(reference, is_forbidden_label_char).map_err(TicketRefError::from)
}

impl From<WindowNameError> for TicketRefError {
    /// Drops the offending character, which a reference's error never carries.
    fn from(error: WindowNameError) -> Self {
        match error {
            WindowNameError::Empty => Self::Empty,
            WindowNameError::TooLong { max, actual } => Self::TooLong { max, actual },
            WindowNameError::ForbiddenChar { at, .. } => Self::ForbiddenChar { at },
            WindowNameError::NoVisibleChar => Self::NoVisibleChar,
            WindowNameError::SurroundingBlank { at, .. } => Self::SurroundingBlank { at },
        }
    }
}

/// Bytes a launch option value may hold; the same bound as a window name.
pub const LAUNCH_OPTION_VALUE_MAX_BYTES: usize = WINDOW_NAME_MAX_BYTES;

/// Why a `model` / `effort` value was rejected. A value becomes one argv
/// element of a launcher that may hand its arguments to a shell (`wsl --`,
/// a `.cmd` shim), so the rule admits only characters no launcher
/// reinterprets, and refuses a leading `-` so a value cannot inject a flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LaunchOptionValueError {
    /// The value is the empty string.
    #[error("launch option value is empty")]
    Empty,
    /// The value exceeds [`LAUNCH_OPTION_VALUE_MAX_BYTES`].
    #[error("launch option value exceeds {max} bytes (got {actual})")]
    TooLong {
        /// The limit that was exceeded ([`LAUNCH_OPTION_VALUE_MAX_BYTES`]).
        max: usize,
        /// The requested value's actual length in UTF-8 bytes.
        actual: usize,
    },
    /// The value contains a character outside the argv token set.
    ///
    /// The character itself is reported as a code point and never echoed
    /// verbatim in the message, for the same reason as
    /// [`WindowNameError::ForbiddenChar`].
    #[error(
        "launch option value contains U+{code:04X} at byte offset {at}; only ASCII letters, digits and . _ - : / + @ are allowed"
    )]
    ForbiddenChar {
        /// Byte offset of the offending character within the value.
        at: usize,
        /// The offending character's Unicode scalar value.
        code: u32,
    },
    /// The value starts with `-`, which a launcher could parse as a flag
    /// rather than the argument it is meant to be.
    #[error("launch option value must not start with '-'")]
    LeadingDash,
}

/// The characters a launch option value may consist of: the ASCII subset no
/// launcher, shell or config parser on the spawn path reinterprets.
fn is_launch_option_value_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'/' | b'+' | b'@')
}

/// Validates a launch option value (`model` / `effort`) against the argv
/// token rule: only ASCII letters, digits and `. _ - : / + @`, no leading
/// `-`, non-empty, at most [`LAUNCH_OPTION_VALUE_MAX_BYTES`] bytes.
///
/// This is a distinct rule and error type from [`validate_window_name`] (the
/// display-label rule): a launch option value ends up inside a process
/// argument that a launcher may hand to a shell (`wsl --`), not on screen, so
/// the two must not share an implementation. The daemon is the authority;
/// clients call this only to explain a rejection before sending.
///
/// # Errors
///
/// Returns the first violation found, checked in the order empty -> too
/// long -> leading dash -> forbidden character.
///
/// # Examples
///
/// ```
/// use yagura_protocol::{LaunchOptionValueError, validate_launch_option_value};
///
/// assert_eq!(validate_launch_option_value("tier-a"), Ok(()));
/// assert_eq!(validate_launch_option_value(""), Err(LaunchOptionValueError::Empty));
/// assert!(matches!(
///     validate_launch_option_value("a;b"),
///     Err(LaunchOptionValueError::ForbiddenChar { at: 1, .. })
/// ));
/// ```
pub fn validate_launch_option_value(value: &str) -> Result<(), LaunchOptionValueError> {
    if value.is_empty() {
        return Err(LaunchOptionValueError::Empty);
    }
    if value.len() > LAUNCH_OPTION_VALUE_MAX_BYTES {
        return Err(LaunchOptionValueError::TooLong {
            max: LAUNCH_OPTION_VALUE_MAX_BYTES,
            actual: value.len(),
        });
    }
    if value.starts_with('-') {
        return Err(LaunchOptionValueError::LeadingDash);
    }
    match value
        .char_indices()
        .find(|&(_, ch)| !ch.is_ascii() || !is_launch_option_value_byte(ch as u8))
    {
        Some((at, ch)) => Err(LaunchOptionValueError::ForbiddenChar {
            at,
            code: ch as u32,
        }),
        None => Ok(()),
    }
}

/// The whole display-label rule, in its order: [`validate_label`], then at
/// least one visible character, then no blank character at either end.
fn validate_visible_label(
    label: &str,
    is_forbidden: fn(char) -> bool,
) -> Result<(), WindowNameError> {
    validate_label(label, is_forbidden)?;
    if !has_visible_char(label) {
        return Err(WindowNameError::NoVisibleChar);
    }
    let first = label.char_indices().next();
    let last = label.char_indices().next_back();
    match [first, last]
        .into_iter()
        .flatten()
        .find(|&(_, ch)| is_blank_looking(ch))
    {
        Some((at, ch)) => Err(WindowNameError::SurroundingBlank { at, ch }),
        None => Ok(()),
    }
}

fn validate_label(label: &str, is_forbidden: fn(char) -> bool) -> Result<(), WindowNameError> {
    if label.is_empty() {
        return Err(WindowNameError::Empty);
    }
    if label.len() > WINDOW_NAME_MAX_BYTES {
        return Err(WindowNameError::TooLong {
            max: WINDOW_NAME_MAX_BYTES,
            actual: label.len(),
        });
    }
    match label.char_indices().find(|&(_, ch)| is_forbidden(ch)) {
        Some((at, ch)) => Err(WindowNameError::ForbiddenChar { at, ch }),
        None => Ok(()),
    }
}

/// Errors rejecting one `argv` element: an empty string (a profile
/// authoring rule) or a NUL byte (a spawn invariant; see
/// [`validate_argv_nul_free`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ArgvElementError {
    /// An element is the empty string.
    #[error("an argv element is empty")]
    Empty,
    /// An element contains a NUL byte.
    #[error("an argv element contains a NUL byte")]
    Nul,
}

/// Validates that no element of `argv` contains a NUL byte: the single
/// implementation of the invariant every spawn path needs, since a NUL byte
/// cannot become part of an OS process argument.
///
/// # Errors
///
/// Returns [`ArgvElementError::Nul`] for the first element containing one.
pub fn validate_argv_nul_free(argv: &[String]) -> Result<(), ArgvElementError> {
    for element in argv {
        if element.contains('\0') {
            return Err(ArgvElementError::Nul);
        }
    }
    Ok(())
}

/// Validates every element of `argv` against a launch profile's authoring
/// rule: no element may be empty (checked first) or contain a NUL byte
/// (delegated to [`validate_argv_nul_free`]). An empty `argv` itself is not
/// rejected here: whether an `argv` may have zero elements at all is a
/// caller-level concern.
///
/// # Errors
///
/// Returns [`ArgvElementError::Empty`] for the first empty element, or
/// [`ArgvElementError::Nul`] for the first element containing a NUL byte.
pub fn validate_argv_elements(argv: &[String]) -> Result<(), ArgvElementError> {
    for element in argv {
        if element.is_empty() {
            return Err(ArgvElementError::Empty);
        }
    }
    validate_argv_nul_free(argv)
}

/// Errors rejecting an `open_window` request's `command` / `profile`
/// mutual-exclusion rule.
///
/// The single implementation shared by the MCP bridge
/// (`yagura_mcp::tools::open_window`) and the Tauri command
/// (`gui/src-tauri/src/commands.rs::open_window`), so the two call sites
/// cannot restate the rule and drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OpenWindowExclusivityError {
    /// `profile` was given as the empty string, distinct from `None`.
    #[error("profile must be a non-empty string")]
    EmptyProfile,
    /// Both `command` and `profile` were provided.
    #[error("command and profile are mutually exclusive")]
    BothProvided,
    /// `role` was provided alongside `command`. An argv window has no profile,
    /// so it declares no way to hand its CLI yagura's MCP bridge, and yagura
    /// cannot promise the role reaches it.
    #[error("command and role are mutually exclusive")]
    RoleWithCommand,
    /// None of `command`, `profile` and `role` was provided.
    #[error("either command, profile or role must be provided")]
    NeitherProvided,
    /// `detection` was provided alongside `profile` or `role`.
    #[error("detection cannot be specified when profile or role is provided")]
    DetectionWithProfile,
    /// `vendor` was provided alongside `profile` or `role`.
    #[error("vendor cannot be specified when profile or role is provided")]
    VendorWithProfile,
    /// A launch option (`model` / `effort`) was provided without `profile`.
    /// Only a profile carries the mapping that turns the value into argv.
    #[error("model and effort can only be specified with profile")]
    LaunchOptionWithoutProfile,
}

/// Validates an `open_window` request's `command` / `profile` / `role`
/// exclusion, checked in this fixed order:
///
/// 1. an empty `profile` string (regardless of `has_command`);
/// 2. `command` together with `profile`;
/// 3. `command` together with `role`;
/// 4. when `profile` or `role` is present: `detection`, then `vendor`, then a
///    launch option with a `role` but no `profile` (the role's row supplies a
///    whole profile, model and effort set, so a lone one is never mixed in);
/// 5. otherwise: no `command` at all, then a launch option without a profile.
///
/// An empty `role` is not refused here; the daemon's role-name rule rejects
/// it. `has_launch_option` is whether `model` or `effort` was supplied.
///
/// # Errors
///
/// Returns the first violation found in the order documented above:
/// [`OpenWindowExclusivityError::EmptyProfile`],
/// [`OpenWindowExclusivityError::BothProvided`],
/// [`OpenWindowExclusivityError::RoleWithCommand`],
/// [`OpenWindowExclusivityError::DetectionWithProfile`],
/// [`OpenWindowExclusivityError::VendorWithProfile`],
/// [`OpenWindowExclusivityError::LaunchOptionWithoutProfile`] or
/// [`OpenWindowExclusivityError::NeitherProvided`].
///
/// # Examples
///
/// ```
/// use yagura_protocol::{OpenWindowExclusivityError, validate_open_window_exclusivity};
///
/// assert_eq!(
///     validate_open_window_exclusivity(false, Some("alpha"), None, None, None, true),
///     Ok(())
/// );
/// assert_eq!(
///     validate_open_window_exclusivity(false, None, Some("reviewer"), None, None, false),
///     Ok(())
/// );
/// assert_eq!(
///     validate_open_window_exclusivity(true, None, None, None, None, true),
///     Err(OpenWindowExclusivityError::LaunchOptionWithoutProfile)
/// );
/// assert_eq!(
///     validate_open_window_exclusivity(true, None, Some("reviewer"), None, None, false),
///     Err(OpenWindowExclusivityError::RoleWithCommand)
/// );
/// ```
pub fn validate_open_window_exclusivity(
    has_command: bool,
    profile: Option<&str>,
    role: Option<&str>,
    detection: Option<&str>,
    vendor: Option<&str>,
    has_launch_option: bool,
) -> Result<(), OpenWindowExclusivityError> {
    if profile == Some("") {
        return Err(OpenWindowExclusivityError::EmptyProfile);
    }
    if has_command && profile.is_some() {
        return Err(OpenWindowExclusivityError::BothProvided);
    }
    if has_command && role.is_some() {
        return Err(OpenWindowExclusivityError::RoleWithCommand);
    }
    if profile.is_some() || role.is_some() {
        if detection.is_some() {
            return Err(OpenWindowExclusivityError::DetectionWithProfile);
        }
        if vendor.is_some() {
            return Err(OpenWindowExclusivityError::VendorWithProfile);
        }
        if profile.is_none() && has_launch_option {
            return Err(OpenWindowExclusivityError::LaunchOptionWithoutProfile);
        }
        return Ok(());
    }
    if !has_command {
        return Err(OpenWindowExclusivityError::NeitherProvided);
    }
    if has_launch_option {
        return Err(OpenWindowExclusivityError::LaunchOptionWithoutProfile);
    }
    Ok(())
}

/// Upper bound (bytes) on the body a request awaiting approval may carry: the
/// `send_message` text, or the `send_handoff` envelope.
///
/// Far below any frame limit, because an approver is shown the body in full
/// and has to read it before deciding, so a body no human can read is refused
/// rather than queued.
pub const APPROVAL_TEXT_MAX_BYTES: usize = 2048;

/// Upper bound (bytes) on a handoff's `reference`: what the receiving window
/// is asked to look at.
pub const HANDOFF_REFERENCE_MAX_BYTES: usize = 512;

/// Upper bound (bytes) on a handoff's `note`: the requester's own words.
pub const HANDOFF_NOTE_MAX_BYTES: usize = 1024;

/// Upper bound (bytes) on a whole handoff envelope, the text written into the
/// receiving window's PTY.
///
/// Shares its value with [`APPROVAL_TEXT_MAX_BYTES`] rather than restating a
/// number: an envelope is exactly what an approver has to read before letting
/// the handoff through, so the two bounds are one requirement.
pub const HANDOFF_ENVELOPE_MAX_BYTES: usize = APPROVAL_TEXT_MAX_BYTES;

/// The most bytes of what a user wants done next in a window that goes on
/// with another's work ([`ClientMessage::ContinueWindow::request`]). It is
/// handed over on a command line, which Windows limits.
pub const CONTINUE_REQUEST_MAX_BYTES: usize = 4096;

/// Upper bound (bytes) on a task report's `summary`: the reporting window's
/// own account of how the work ended.
pub const REPORT_SUMMARY_MAX_BYTES: usize = 1024;

/// Upper bound (bytes) on one `read_attachment` answer's text. The daemon's
/// settings may lower it and cannot raise it.
pub const ATTACHMENT_READ_MAX_BYTES: usize = 16 * 1024;

/// An `attachment_id` is not `a-` followed by 32 lowercase hexadecimal digits.
///
/// The rejected value is not carried, so it cannot reach a log through the
/// error path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("attachment_id must be \"a-\" followed by 32 lowercase hexadecimal digits")]
pub struct AttachmentIdError;

/// Checks the shape of an `attachment_id`, before it is looked up or logged.
/// It does not say whether such an attachment exists.
///
/// # Errors
///
/// [`AttachmentIdError`] when `value` is not `a-` followed by 32 lowercase
/// hexadecimal digits.
///
/// # Examples
///
/// ```
/// use yagura_protocol::validate_attachment_id;
///
/// assert!(validate_attachment_id("a-0123456789abcdef0123456789abcdef").is_ok());
/// assert!(validate_attachment_id("a-0123").is_err());
/// ```
pub fn validate_attachment_id(value: &str) -> Result<(), AttachmentIdError> {
    match value.strip_prefix("a-") {
        Some(hex)
            if hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            Ok(())
        }
        _ => Err(AttachmentIdError),
    }
}

/// Why a handoff's target arguments were rejected.
///
/// The daemon collapses every reason into a single `invalid_argument` code on
/// the wire, so a client that wants to explain the rejection has to
/// distinguish them before sending. Sharing one enum is what keeps the MCP
/// bridge and the daemon from restating the rule and drifting apart.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HandoffArgError {
    /// Neither `window_id` nor `profile` was provided.
    #[error("either window_id or profile must be provided")]
    NeitherProvided,
    /// Both `window_id` and `profile` were provided.
    #[error("window_id and profile are mutually exclusive")]
    BothProvided,
    /// `cwd` was provided alongside `window_id`. A `cwd` only means anything
    /// for a window this handoff is about to open.
    #[error("cwd cannot be specified when window_id is provided")]
    WindowIdWithCwd,
    /// `name` was provided alongside `window_id`. Renaming an existing window
    /// is `rename_window`'s business, not a handoff's.
    #[error("name cannot be specified when window_id is provided")]
    WindowIdWithName,
    /// A launch option (`model` / `effort`) was provided alongside
    /// `window_id`. A running window was launched with whatever options it
    /// was launched with; a value here has nothing to act on.
    #[error("model and effort cannot be specified with window_id")]
    WindowIdWithLaunchOption,
    /// `profile` is not a valid profile identifier ([`is_valid_token`]).
    /// Whether a profile of that name exists is a separate, later question.
    #[error("profile must match the [a-z0-9_-]{{1,64}} identifier rule")]
    Profile,
    /// `name` is not a valid window display label ([`validate_window_name`]).
    #[error("name is not a valid window label: {0}")]
    Name(WindowNameError),
}

/// Why a handoff's `reference` or `note` was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HandoffTextError {
    /// The value is the empty string.
    #[error("handoff text must not be empty")]
    Empty,
    /// The value exceeds the caller-supplied byte limit.
    #[error("handoff text is {actual} bytes, exceeding the {max}-byte limit")]
    TooLong {
        /// The limit that was exceeded.
        max: usize,
        /// The value's actual length in UTF-8 bytes.
        actual: usize,
    },
    /// The value contains a character a handoff text may not carry: the same
    /// characters as [`WindowNameError::ForbiddenChar`], whose documentation
    /// is the single description of that set. A handoff text is written into
    /// a terminal and shown to an approver, so it is held to the rule that
    /// keeps a label on one line and free of text-reordering controls.
    ///
    /// The character itself is reported as a code point and never echoed
    /// verbatim in the message, so that a rejected value cannot smuggle
    /// control sequences into a log or a terminal through the error path.
    #[error("handoff text contains the forbidden character U+{:04X} at byte offset {at}", *ch as u32)]
    ForbiddenChar {
        /// Byte offset of the offending character within the value.
        at: usize,
        /// The offending character.
        ch: char,
    },
}

/// Validates a handoff's target arguments: exactly one of `window_id` and
/// `profile`, with `cwd`, `name` and the launch options reserved for the
/// `profile` form, and `name` held to the same rule as any other window
/// display label.
///
/// Checked in this fixed order: neither provided -> both provided ->
/// `window_id` with `cwd` -> `window_id` with `name` -> `window_id` with a
/// launch option -> `profile`'s identifier rule -> `name`'s label rule.
///
/// `has_launch_option` is whether `model` or `effort` was supplied.
///
/// # Errors
///
/// Returns the first violation found in the order documented above:
/// [`HandoffArgError::NeitherProvided`], [`HandoffArgError::BothProvided`],
/// [`HandoffArgError::WindowIdWithCwd`], [`HandoffArgError::WindowIdWithName`],
/// [`HandoffArgError::WindowIdWithLaunchOption`], [`HandoffArgError::Profile`]
/// or [`HandoffArgError::Name`].
///
/// # Examples
///
/// ```
/// use yagura_protocol::{HandoffArgError, validate_handoff_target};
///
/// assert_eq!(validate_handoff_target(Some("w1"), None, None, None, false), Ok(()));
/// assert_eq!(
///     validate_handoff_target(None, Some("alpha"), Some("/work"), Some("reviewer"), true),
///     Ok(())
/// );
/// assert_eq!(
///     validate_handoff_target(Some("w1"), Some("alpha"), None, None, false),
///     Err(HandoffArgError::BothProvided)
/// );
/// assert_eq!(
///     validate_handoff_target(Some("w1"), None, Some("/work"), None, false),
///     Err(HandoffArgError::WindowIdWithCwd)
/// );
/// assert_eq!(
///     validate_handoff_target(Some("w1"), None, None, None, true),
///     Err(HandoffArgError::WindowIdWithLaunchOption)
/// );
/// ```
pub fn validate_handoff_target(
    window_id: Option<&str>,
    profile: Option<&str>,
    cwd: Option<&str>,
    name: Option<&str>,
    has_launch_option: bool,
) -> Result<(), HandoffArgError> {
    if window_id.is_none() && profile.is_none() {
        return Err(HandoffArgError::NeitherProvided);
    }
    if window_id.is_some() && profile.is_some() {
        return Err(HandoffArgError::BothProvided);
    }
    if window_id.is_some() {
        if cwd.is_some() {
            return Err(HandoffArgError::WindowIdWithCwd);
        }
        if name.is_some() {
            return Err(HandoffArgError::WindowIdWithName);
        }
        if has_launch_option {
            return Err(HandoffArgError::WindowIdWithLaunchOption);
        }
    }
    if profile.is_some_and(|profile| !is_valid_token(profile)) {
        return Err(HandoffArgError::Profile);
    }
    if let Some(name) = name {
        validate_window_name(name).map_err(HandoffArgError::Name)?;
    }
    Ok(())
}

/// Validates one of a handoff's two free-text fields: non-empty, at most
/// `max_bytes` UTF-8 bytes, and free of the characters listed in
/// [`HandoffTextError::ForbiddenChar`]'s documentation.
///
/// `max_bytes` is the caller's, because the two fields carry different
/// budgets ([`HANDOFF_REFERENCE_MAX_BYTES`] and [`HANDOFF_NOTE_MAX_BYTES`])
/// under one rule.
///
/// # Errors
///
/// Returns the first violation found, checked in the order empty ->
/// too long -> forbidden character: [`HandoffTextError::Empty`],
/// [`HandoffTextError::TooLong`] or [`HandoffTextError::ForbiddenChar`].
///
/// # Examples
///
/// ```
/// use yagura_protocol::{HANDOFF_NOTE_MAX_BYTES, HandoffTextError, validate_handoff_text};
///
/// assert_eq!(
///     validate_handoff_text("look at src/foo.rs:42 (the error path)", HANDOFF_NOTE_MAX_BYTES),
///     Ok(())
/// );
/// assert_eq!(
///     validate_handoff_text("", HANDOFF_NOTE_MAX_BYTES),
///     Err(HandoffTextError::Empty)
/// );
/// assert!(matches!(
///     validate_handoff_text("one\ntwo", HANDOFF_NOTE_MAX_BYTES),
///     Err(HandoffTextError::ForbiddenChar { at: 3, .. })
/// ));
/// ```
pub fn validate_handoff_text(value: &str, max_bytes: usize) -> Result<(), HandoffTextError> {
    if value.is_empty() {
        return Err(HandoffTextError::Empty);
    }
    if value.len() > max_bytes {
        return Err(HandoffTextError::TooLong {
            max: max_bytes,
            actual: value.len(),
        });
    }
    match value
        .char_indices()
        .find(|&(_, ch)| is_forbidden_label_char(ch))
    {
        Some((at, ch)) => Err(HandoffTextError::ForbiddenChar { at, ch }),
        None => Ok(()),
    }
}

/// Upper bound (bytes) on a plan task's `instruction`.
///
/// The value is returned only through `get_plan`'s JSON reply, never written
/// into a window's PTY, so it is held to neither the input-box budget
/// ([`APPROVAL_TEXT_MAX_BYTES`]) nor a launcher argument's; the limit exists
/// only to keep one task's request, and a plan's total reply size
/// (`MAX_PLAN_TASKS` tasks each near this bound), well inside
/// [`MAX_FRAME_BODY_LEN`].
pub const TASK_INSTRUCTION_MAX_BYTES: usize = 16 * 1024;

/// The most bytes one role's prompt file may hold, measured on its UTF-8
/// text after [`normalize_to_lf`] and after a leading byte-order mark is
/// removed.
pub const ROLE_PROMPT_MAX_BYTES: usize = 16 * 1024;

/// Why a plan task's `instruction` was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TaskInstructionError {
    /// The value is the empty string.
    #[error("task instruction must not be empty")]
    Empty,
    /// The value exceeds [`TASK_INSTRUCTION_MAX_BYTES`].
    #[error("task instruction is {len} bytes, exceeding the {max}-byte limit")]
    TooLong {
        /// The requested value's actual length in UTF-8 bytes.
        len: usize,
        /// The limit that was exceeded ([`TASK_INSTRUCTION_MAX_BYTES`]).
        max: usize,
    },
    /// The value contains a character an instruction may not carry: the same
    /// set [`WindowNameError::ForbiddenChar`]'s documentation lists, except
    /// `\n` and `\t` (see [`is_forbidden_instruction_char`]). Unlike
    /// [`validate_message_text`], `\r` stays forbidden here: a caller
    /// normalizes `\r` to `\n` before this validator ever sees the value.
    ///
    /// The character itself is reported as a code point and never echoed
    /// verbatim in the message, so that a rejected instruction cannot
    /// smuggle control sequences into a log through the error path.
    #[error("task instruction contains the forbidden character U+{:04X} at byte offset {at}", *ch as u32)]
    ForbiddenChar {
        /// Byte offset of the offending character within the value.
        at: usize,
        /// The offending character.
        ch: char,
    },
}

/// Same set as [`is_forbidden_label_char`], except `\n` and `\t`: an
/// instruction is prose with its own line structure, which needs both to
/// stay readable.
fn is_forbidden_instruction_char(ch: char) -> bool {
    !matches!(ch, '\n' | '\t') && is_forbidden_label_char(ch)
}

/// Validates a plan task's `instruction`: non-empty, at most
/// [`TASK_INSTRUCTION_MAX_BYTES`] UTF-8 bytes, and free of the characters
/// listed in [`TaskInstructionError::ForbiddenChar`]'s documentation.
///
/// # Errors
///
/// Returns the first violation found, checked in the order empty -> too
/// long -> forbidden character: [`TaskInstructionError::Empty`],
/// [`TaskInstructionError::TooLong`] or [`TaskInstructionError::ForbiddenChar`].
///
/// # Examples
///
/// ```
/// use yagura_protocol::{TaskInstructionError, validate_task_instruction};
///
/// assert_eq!(
///     validate_task_instruction("read src/foo.rs, then write a test for it"),
///     Ok(())
/// );
/// assert_eq!(validate_task_instruction(""), Err(TaskInstructionError::Empty));
/// assert!(matches!(
///     validate_task_instruction("one\rtwo"),
///     Err(TaskInstructionError::ForbiddenChar { at: 3, .. })
/// ));
/// ```
pub fn validate_task_instruction(value: &str) -> Result<(), TaskInstructionError> {
    validate_multiline_text(value, TASK_INSTRUCTION_MAX_BYTES).map_err(TaskInstructionError::from)
}

impl From<MultilineTextError> for TaskInstructionError {
    fn from(err: MultilineTextError) -> Self {
        match err {
            MultilineTextError::Empty => Self::Empty,
            MultilineTextError::TooLong { len, max } => Self::TooLong { len, max },
            MultilineTextError::ForbiddenChar { at, ch } => Self::ForbiddenChar { at, ch },
        }
    }
}

/// Why a multi-line text value (a plan task's instruction) was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MultilineTextError {
    /// The value is the empty string.
    #[error("text must not be empty")]
    Empty,
    /// The value exceeds the byte limit it was checked against.
    #[error("text is {len} bytes, exceeding the {max}-byte limit")]
    TooLong {
        /// The value's actual length in UTF-8 bytes.
        len: usize,
        /// The limit that was exceeded.
        max: usize,
    },
    /// The value contains a character [`TaskInstructionError::ForbiddenChar`]
    /// documents. The character is reported as a code point, never echoed.
    #[error("text contains the forbidden character U+{:04X} at byte offset {at}", *ch as u32)]
    ForbiddenChar {
        /// Byte offset of the offending character within the value.
        at: usize,
        /// The offending character.
        ch: char,
    },
}

/// Validates multi-line text: non-empty, at most `max_bytes` UTF-8 bytes, and
/// free of every control and bidirectional-control character except `\n`
/// and `\t`. The rule behind [`validate_task_instruction`].
///
/// # Errors
///
/// Returns the first violation found, checked in the order empty -> too
/// long -> forbidden character.
///
/// # Examples
///
/// ```
/// use yagura_protocol::{MultilineTextError, TASK_INSTRUCTION_MAX_BYTES, validate_multiline_text};
///
/// assert_eq!(validate_multiline_text("merged\n\tas abc123", TASK_INSTRUCTION_MAX_BYTES), Ok(()));
/// assert_eq!(validate_multiline_text("", TASK_INSTRUCTION_MAX_BYTES), Err(MultilineTextError::Empty));
/// ```
pub fn validate_multiline_text(value: &str, max_bytes: usize) -> Result<(), MultilineTextError> {
    if value.is_empty() {
        return Err(MultilineTextError::Empty);
    }
    if value.len() > max_bytes {
        return Err(MultilineTextError::TooLong {
            len: value.len(),
            max: max_bytes,
        });
    }
    match value
        .char_indices()
        .find(|&(_, ch)| is_forbidden_instruction_char(ch))
    {
        Some((at, ch)) => Err(MultilineTextError::ForbiddenChar { at, ch }),
        None => Ok(()),
    }
}

/// Rewrites CRLF and a lone CR to LF. [`validate_multiline_text`] forbids a
/// bare `\r`, so text written on Windows must be normalized first rather than
/// refused for its line endings alone.
#[must_use]
pub fn normalize_to_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Same set as [`is_forbidden_label_char`], except `\n` and `\r`: a
/// `send_message` text goes into an envelope rather than being typed, so it
/// may run over several lines.
fn is_forbidden_send_text_char(ch: char) -> bool {
    !matches!(ch, '\n' | '\r') && is_forbidden_label_char(ch)
}

/// Why a `send_message` text was rejected.
///
/// A distinct type from [`HandoffTextError`] because the two rules differ:
/// a `send_message` text's size budget is the daemon's own `send_text` limit
/// rather than one of this crate's text-field byte budgets, and an empty
/// text is a valid send, so this type carries only the violation the two
/// rules share.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SendTextError {
    /// The value contains a character forbidden in a `send_message` body:
    /// the same set [`HandoffTextError::ForbiddenChar`] documents, except
    /// `\n` and `\r` (see [`is_forbidden_send_text_char`]).
    ///
    /// The character itself is reported as a code point and never echoed
    /// verbatim in the message, for the same reason as
    /// [`HandoffTextError::ForbiddenChar`].
    #[error("send_message text contains the forbidden character U+{:04X} at byte offset {at}", *ch as u32)]
    ForbiddenChar {
        /// Byte offset of the offending character within the value.
        at: usize,
        /// The offending character.
        ch: char,
    },
}

/// The most bytes one [`ClientMessage::Text`] may carry. Committed text is
/// what one keystroke or one IME commit produces, far below this.
pub const MAX_TEXT_INPUT_BYTES: usize = 4096;

/// The most bytes one [`ClientMessage::Paste`] may carry. One mebibyte stays
/// well inside the frame limit even after JSON escaping.
pub const MAX_PASTE_BYTES: usize = 1024 * 1024;

/// The most lines one [`ClientMessage::Wheel`] may move, either way.
pub const MAX_WHEEL_LINES: u16 = 100;

/// Checks `msg` against the size bounds of structured input, the one check
/// every sender and the daemon make. Messages that are not sized input pass:
/// whether a message is input at all is the caller's to decide.
///
/// # Errors
///
/// The reason the input is refused: a [`ClientMessage::Text`] past
/// [`MAX_TEXT_INPUT_BYTES`], a [`ClientMessage::Paste`] past
/// [`MAX_PASTE_BYTES`], or a [`ClientMessage::Wheel`] past
/// [`MAX_WHEEL_LINES`] either way.
pub fn check_input_bounds(msg: &ClientMessage) -> Result<(), &'static str> {
    match msg {
        ClientMessage::Text { text } if text.len() > MAX_TEXT_INPUT_BYTES => {
            Err("text exceeds the input limit")
        }
        ClientMessage::Paste { text } if text.len() > MAX_PASTE_BYTES => {
            Err("paste exceeds the paste limit")
        }
        ClientMessage::Wheel(wheel) if wheel.delta.unsigned_abs() > u32::from(MAX_WHEEL_LINES) => {
            Err("wheel delta exceeds the line limit")
        }
        _ => Ok(()),
    }
}

/// The modifier keys held during an input event. Meta is not carried: a
/// terminal writes nothing of its own for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifiers {
    /// Shift is held.
    #[serde(default)]
    pub shift: bool,
    /// Alt (Option) is held.
    #[serde(default)]
    pub alt: bool,
    /// Ctrl is held.
    #[serde(default)]
    pub ctrl: bool,
}

/// A key that prints nothing by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NamedKey {
    Enter,
    Tab,
    Backspace,
    Escape,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

/// The key of a [`KeyInput`]: a named key, or one character with Shift
/// already applied (Shift+a is `'A'`), as a keyboard layout produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    /// A key that prints nothing by itself.
    Named(NamedKey),
    /// A character key.
    Char(char),
}

/// One key press: [`ClientMessage::Key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyInput {
    /// The key pressed.
    pub key: Key,
    /// The modifiers held.
    #[serde(default)]
    pub mods: Modifiers,
}

/// A cell of the visible screen, counted from 0 at the top-left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellPosition {
    /// The column.
    pub col: u16,
    /// The row.
    pub row: u16,
}

/// What a pointer did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerKind {
    /// A button went down.
    Down,
    /// A button went up.
    Up,
    /// The pointer moved to another cell.
    Move,
}

/// The pointer button of an event: the one pressed or released, or the one
/// held while moving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    Left,
    Middle,
    Right,
    /// No button (a move with nothing held).
    None,
}

/// One pointer event: [`ClientMessage::Pointer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerInput {
    /// What the pointer did.
    pub kind: PointerKind,
    /// The button involved.
    pub button: PointerButton,
    /// The cell under the pointer.
    pub cell: CellPosition,
    /// The modifiers held.
    #[serde(default)]
    pub mods: Modifiers,
    /// The click count of a press (2 for a double click).
    #[serde(default = "single_click")]
    pub clicks: u8,
}

fn single_click() -> u8 {
    1
}

/// One wheel event: [`ClientMessage::Wheel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WheelInput {
    /// Lines to move; negative is up. At most [`MAX_WHEEL_LINES`] either way.
    pub delta: i32,
    /// The cell under the pointer.
    pub cell: CellPosition,
    /// The modifiers held.
    #[serde(default)]
    pub mods: Modifiers,
}

/// Validates the text of a `send_message` envelope against the same
/// forbidden-character rule as [`validate_handoff_text`], except that `\n` and
/// `\r` are allowed anywhere (see [`is_forbidden_send_text_char`]): the text
/// is put in an envelope rather than typed, so it may run over several lines,
/// while its other control characters (in particular `ESC`) could still
/// redraw a human approver's view of it.
///
/// # Errors
///
/// Returns [`SendTextError::ForbiddenChar`] for the first character outside
/// the allowed set.
///
/// # Examples
///
/// ```
/// use yagura_protocol::{SendTextError, validate_message_text};
///
/// assert_eq!(validate_message_text("first line\nsecond line\n"), Ok(()));
/// assert!(matches!(
///     validate_message_text("first line\n\x1b[2Jerased"),
///     Err(SendTextError::ForbiddenChar { at: 11, .. })
/// ));
/// ```
pub fn validate_message_text(value: &str) -> Result<(), SendTextError> {
    match value
        .char_indices()
        .find(|&(_, ch)| is_forbidden_send_text_char(ch))
    {
        Some((at, ch)) => Err(SendTextError::ForbiddenChar { at, ch }),
        None => Ok(()),
    }
}

/// Maximum allowed length (in bytes) of a single frame body.
///
/// A declared length prefix exactly equal to this value is accepted (the body
/// is simply awaited); only a declared length *exceeding* this value is
/// rejected with [`FrameError::TooLarge`].
pub const MAX_FRAME_BODY_LEN: usize = 16 * 1024 * 1024;

/// The daemon boot a [`WindowInfo::status_rev`] (or a
/// [`DaemonMessage::StatusChanged`] generation) was counted in.
///
/// Within one `origin`, `seq` grows by one with each daemon start of the
/// instance and never goes down, so a reader orders two observations of a
/// window by the pair `(status_boot, status_rev)` compared lexicographically.
/// Two different origins carry no order between them. Both values are at most
/// 2^53 − 1, so a JavaScript number holds them exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusBoot {
    /// Names the series of boots `seq` counts in: drawn at random when the
    /// series starts, kept for as long as the instance keeps its count.
    pub origin: u64,
    /// The daemon start this boot is within its `origin`, starting at 1.
    pub seq: u64,
}

/// The daemon's fact about a plan task window's latest report to its plan's
/// owner, as of the moment the message carrying it was built.
///
/// Ordered on its own key, not by the status pair: within one
/// [`StatusBoot`], a larger `seq` is newer, and for the same `seq` `state`
/// only ever moves from [`ReportState::Standing`] to
/// [`ReportState::NoReader`] or [`ReportState::Instruction`], and from
/// `NoReader` to `Instruction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskReportMark {
    /// The window's report count in this daemon boot, starting at 1.
    pub seq: u64,
    /// Where the report stands. A body without the key (a revision 35 mark)
    /// decodes as [`ReportState::Unknown`].
    #[serde(default)]
    pub state: ReportState,
}

/// Where a plan task window's latest report stands ([`TaskReportMark`]).
///
/// An unrecognized wire value decodes as [`ReportState::Unknown`] rather than
/// failing the frame. This build never sends `Unknown`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportState {
    /// The report was delivered to an owner that is still alive, and no new
    /// instruction has reached the window's CLI since.
    Standing,
    /// A new instruction reached the window's CLI after the report, or the
    /// report was sent while an instruction typed ahead was still unread.
    Instruction,
    /// The report has no reader: no owner was alive when it was sent, its
    /// owner is no longer alive, or the window is no longer the plan's task.
    NoReader,
    /// A state this build does not know.
    #[default]
    #[serde(other)]
    Unknown,
}

/// What a window's CLI said about the status the window is in.
///
/// Only what the CLI's own hooks said is carried, cut to one line; nothing is
/// read off the screen or worked out from the status. Ordered with the status
/// pair: for the same `(status_boot, status_rev)`, a larger `seq` is newer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusDetail {
    /// Grows with every change of the window's detail in one daemon boot.
    pub seq: u64,
    /// What `text` is.
    pub kind: StatusDetailKind,
    /// One line without control characters, at most
    /// [`STATUS_DETAIL_MAX_CHARS`] characters. Written by the CLI, so a reader
    /// treats it as untrusted. Present exactly when `kind` is `asks` or `does`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// When what the detail tells began, in milliseconds since the Unix epoch
    /// by the daemon's clock: when the CLI asked this question, named this
    /// work, or was last known to say nothing. It moves while the status stays
    /// when one question follows another, so while the window waits it is this
    /// time, not `status_at_ms`, that says since when. A hook's words can come
    /// a moment before the status they were said with is confirmed.
    ///
    /// When several agents of one window ask at once, the detail is the
    /// question asked last: the hooks do not say which dialog shows. A
    /// question is not carried over an interruption the daemon cannot see
    /// across: a window that is `unknown` in between (a lost screen, for one),
    /// or a daemon that restarts, has no words and a new time until the CLI
    /// says something again.
    ///
    /// The clock can be set back, so a reader takes a time after its own as no
    /// time passed. `None` when the clock could not be read. Omitted from the
    /// wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
    /// Whether the CLI's own hook said that the window, whose status is
    /// `waiting_approval`, waits for the answer to a question and not for a
    /// permission. `false` when it said it waits for a permission, when no hook
    /// said which, and when the daemon predates this field: a reader takes all
    /// three for a permission. Independent of `kind`, since a hook can tell a
    /// question without its words. Omitted from the wire when `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wants_answer: bool,
}

/// What a [`StatusDetail`] tells.
///
/// An unrecognized wire value decodes as [`StatusDetailKind::Unknown`] rather
/// than failing the frame. This build never sends `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusDetailKind {
    /// The CLI said nothing about this status.
    None,
    /// What the CLI is asking the user.
    Asks,
    /// What the CLI is doing.
    Does,
    /// A kind this build does not know.
    #[serde(other)]
    Unknown,
}

/// The most characters a [`StatusDetail::text`] has.
pub const STATUS_DETAIL_MAX_CHARS: usize = 200;

/// `text` as one line of at most [`STATUS_DETAIL_MAX_CHARS`] characters: every
/// run of blanks and control characters becomes one space, and a longer line
/// ends in `…`. `None` when nothing is left.
///
/// ```
/// use yagura_protocol::status_detail_line;
///
/// assert_eq!(status_detail_line(" cargo test\n  --locked").as_deref(), Some("cargo test --locked"));
/// assert_eq!(status_detail_line("\u{1b}\n"), None);
/// ```
#[must_use]
pub fn status_detail_line(text: &str) -> Option<String> {
    let mut line = String::new();
    let mut length = 0;
    let words = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty());
    for word in words {
        let gap = (length > 0).then_some(' ');
        for c in gap.into_iter().chain(word.chars()) {
            if length == STATUS_DETAIL_MAX_CHARS {
                line.pop();
                line.push('…');
                return Some(line);
            }
            line.push(c);
            length += 1;
        }
    }
    (!line.is_empty()).then_some(line)
}

/// The mark the GUI draws for a window: a 5×5 left-right symmetric pattern and
/// a hue, both derived from the window ID alone by [`window_mark`].
///
/// A child process cannot choose its window ID, and the name it can choose is
/// never drawn where the mark is, so the mark tells windows apart where a name
/// can pass for another window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowMark {
    /// The 15 free cells: bit `r * 3 + c` is the cell in row `r` (0 to 4) and
    /// column `c` (0 to 2); columns 3 and 4 mirror columns 1 and 0. Always
    /// below `1 << 15`.
    pub cells: u16,
    /// One of 12 hue steps (0 to 11). Colour only supplements the shape.
    pub hue: u8,
}

/// The number of cells a [`WindowMark`] varies.
const WINDOW_MARK_CELLS: u32 = 15;

/// The number of hue steps a [`WindowMark`] takes.
const WINDOW_MARK_HUES: u64 = 12;

impl WindowMark {
    /// Whether the mark fills 4 to 11 of its 15 cells: a nearly empty or nearly
    /// full pattern reads like the markless icon or a solid block.
    #[must_use]
    pub fn is_drawable(&self) -> bool {
        (4..=11).contains(&self.cells.count_ones())
    }
}

/// The mark of the window `window_id`.
///
/// The derivation is part of the contract and never changes between versions,
/// so a window taken back after a daemon update keeps its mark: FNV-1a 64 over
/// the ID's UTF-8 bytes, mixed by the splitmix64 finalizer; `cells` is the low
/// 15 bits, `hue` the bits from 16 up modulo 12.
#[must_use]
pub fn window_mark(window_id: &str) -> WindowMark {
    // `std`'s `DefaultHasher` may change between Rust releases, so the hash is
    // spelled out here.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in window_id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut mixed = hash;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^= mixed >> 31;
    let cells = u16::try_from(mixed & ((1 << WINDOW_MARK_CELLS) - 1)).unwrap_or(0);
    let hue = u8::try_from((mixed >> 16) % WINDOW_MARK_HUES).unwrap_or(0);
    WindowMark { cells, hue }
}

/// Whether the shapes of `a` and `b` differ in at least `min_distance` cells.
///
/// The hue is not counted: two marks told apart by colour alone are not apart.
#[must_use]
pub fn window_marks_apart(a: WindowMark, b: WindowMark, min_distance: u32) -> bool {
    (a.cells ^ b.cells).count_ones() >= min_distance
}

/// Window metadata shared across wire protocol responses (multi-window v2).
///
/// The single source of truth for window information transmitted in responses
/// like `WindowList` and other window queries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    /// Unique identifier for this window. A window keeps its id across
    /// daemon restarts while its holder runs: the next daemon of the instance
    /// takes the window back under the same id.
    pub window_id: String,
    /// User-provided or auto-derived name for the window.
    pub name: String,
    /// Optional vendor identifier (e.g., `"claude-code"`, `"codex"`).
    /// Vendors are transmitted as data values, not type variants.
    pub vendor: Option<String>,
    /// Absolute path to the working directory (always resolved, never relative).
    pub cwd: String,
    /// Current status of the child process.
    pub status: WindowStatus,
    /// The exit code when `status` is `Exited`. `None` for any other status,
    /// or when the code could not be determined.
    pub exit_code: Option<i32>,
    /// The window's presentation layout, as the opaque JSON string the GUI
    /// last reported through [`ClientMessage::UpdateWindowLayout`]. Omitted
    /// from the wire when absent, so a peer predating this field still
    /// decodes (and produces) a valid `WindowInfo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_json: Option<String>,
    /// The room this window belongs to, filled in only by `WindowRegistry::list`
    /// (a single lookup by id carries `None`). `None` for a window whose
    /// status is `Exited`. Omitted from the wire when absent, so a peer
    /// predating this field still decodes (and produces) a valid `WindowInfo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomRef>,
    /// Why `status` is `Unknown`, if it is. `None` when `status` is not
    /// `Unknown`, or when the daemon predates this field. Omitted from the
    /// wire when `None`, so a peer predating this field still decodes (and
    /// produces) a valid `WindowInfo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_reason: Option<UnknownReason>,
    /// English reason text carried alongside `unknown_reason` when the window
    /// runs no detection definition: one failed to load, or no definition
    /// layer is configured at all (the same text
    /// [`DaemonMessage::WindowOpened::detection_warning`] reports at open
    /// time). `None` when a definition loaded. Omitted from the wire when
    /// `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detection_warning: Option<String>,
    /// The generation of the status pair this record reports: a counter the
    /// daemon increases once per confirmed transition of this window, so a
    /// reader whose registry this record updates can discard an observation
    /// older than one it already applied. Never reused within one
    /// [`Self::status_boot`] and never compared across windows: a reader
    /// compares the pair `(status_boot, status_rev)` lexicographically. `None`
    /// when the daemon predates this field, which a reader treats as "always
    /// apply". Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_rev: Option<u64>,
    /// The daemon boot [`Self::status_rev`] was counted in (see
    /// [`StatusBoot`]). `None` when the daemon could not hold a boot count or
    /// predates this field; a reader then does not order by the pair. Omitted
    /// from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_boot: Option<StatusBoot>,
    /// Whether an MCP bridge has identified itself as this window over a
    /// connection that is still open. `None` when the daemon does not report
    /// this fact, which a reader must not read as "not connected". Omitted
    /// from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_connected: Option<bool>,
    /// Whether this window's CLI is expected to report its turns but the
    /// screen has shown a running turn for a grace time without one. `None`
    /// when the daemon does not report this fact, which a reader must not
    /// read as "reports arriving". Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_reports_missing: Option<bool>,
    /// How many parcels wait in the window's inbox to be read: the ones a
    /// door or a push carries are not counted. `None` when the daemon does
    /// not report this fact. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued_count: Option<u64>,
    /// The window's latest report as a plan task (see [`TaskReportMark`]).
    /// `None` when the window has not reported as a task in this daemon boot,
    /// or the daemon predates this field; a reader treats both as "no report
    /// stands". Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_report: Option<TaskReportMark>,
    /// The window's mark ([`window_mark`] of [`Self::window_id`]). The daemon
    /// always sends it to the GUI and leaves it out of the MCP `list_windows`
    /// answer. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<WindowMark>,
    /// When the window entered `status`, in milliseconds since the Unix epoch
    /// by the daemon's clock: the same value for as long as the status lasts,
    /// whoever asks. A window that is `unknown` for a moment enters `status`
    /// anew, and a daemon that takes a window back after a restart counts
    /// from when it judged the window itself. `None` when the clock could not
    /// be read or the daemon predates this field. The daemon leaves it out of
    /// the MCP `list_windows` answer. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_at_ms: Option<u64>,
    /// What the window's CLI said about `status` (see [`StatusDetail`]), a
    /// CLI that said nothing included. `None` only when the daemon predates
    /// this field. The daemon leaves it out of the MCP `list_windows` answer.
    /// Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_detail: Option<StatusDetail>,
    /// Whether the daemon knows where the window's CLI keeps the transcript
    /// of its conversation. Only whether: the place is told to an approver
    /// that asks for it ([`ClientMessage::GetTranscriptPlace`]).
    /// `None` when the daemon predates this field. The daemon leaves it out
    /// of the MCP `list_windows` answer. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_known: Option<bool>,
    /// Whether the window's CLI is one that tells where it keeps the
    /// transcript, once a turn of it has run: its profile names a hook that
    /// carries the place, and the CLI runs the daemon's hooks. `None` when the
    /// daemon predates this field. The daemon leaves it out of the MCP
    /// `list_windows` answer. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_expected: Option<bool>,
    /// The window whose work this one was opened to go on with. `None` for
    /// any other window. The daemon leaves it out of the MCP `list_windows`
    /// answer. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues: Option<Continuation>,
}

/// What a window opened by [`ClientMessage::ContinueWindow`] goes on with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continuation {
    /// The window whose work it is. It may be gone by now.
    pub window_id: String,
    /// That window's name when the work was handed over.
    pub name: String,
    /// Whether a hook of the receiving CLI said that it started to work. A
    /// window that merely opened has not.
    pub started: bool,
}

/// Where the transcript of a window's conversation is, as an approver is told
/// it ([`DaemonMessage::TranscriptPlaceTold`]) and as it says what its user
/// saw ([`ClientMessage::ContinueWindow::seen`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptPlace {
    /// The path, character for character as the window's CLI wrote it.
    pub path: String,
    /// Where `path` leads when it, or a folder on the way, is a link. Omitted
    /// from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real_path: Option<String>,
    /// The path the receiving CLI is given, when that is not `path` itself:
    /// where its links lead, in the names the receiving CLI reads files by.
    /// Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed_path: Option<String>,
    /// Whether the file is where the window's CLI usually keeps them.
    pub usual: TranscriptUsual,
    /// Where the usual folder that holds the file leads, for
    /// [`TranscriptUsual::Linked`]. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usual_leads_to: Option<String>,
    /// The name of the environment the path is of (a WSL distribution), for a
    /// CLI that does not run on the daemon's own host. Omitted from the wire
    /// when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
}

/// Whether a transcript is where its CLI usually keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptUsual {
    /// Under a folder the CLI's profile names.
    Inside,
    /// Under a folder the CLI's profile names that is a link, or is reached
    /// through one below the home folder.
    Linked,
    /// Outside every such folder.
    Outside,
    /// The profile names no such folder, or it cannot be told. Also what a
    /// value this build does not know reads as (R3).
    #[serde(other)]
    Unknown,
}

/// Why a window's transcript cannot be handed to another CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptBlock {
    /// There is no file at the place.
    Missing,
    /// What is there is a folder, a device or anything else but a file.
    NotAFile,
    /// The place is, or may be, on another computer.
    OnNetwork,
    /// Which environment the place is of cannot be told.
    EnvironmentUnknown,
    /// The place has no name in the receiving CLI's environment that is sure
    /// to be the same file.
    NotConvertible,
    /// The daemon could not tell it in the time a check may take.
    TimedOut,
    /// The place could not be looked at. Also what a value this build does
    /// not know reads as (R3).
    #[serde(other)]
    Unreadable,
}

/// One restore candidate: a window whose holder ended without the window being
/// closed and that the daemon still offers, as read back from the daemon's
/// session store. Reading it marks it, and the next daemon start removes it.
///
/// Vendor-neutral by construction (the vendor is a data value, never a type
/// variant) and **untrusted**: the store is a file another process running as
/// the same user can write, so a client must validate these values before
/// acting on them and sanitize them before display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreCandidate {
    /// 0-based position within the stored configuration, ascending in the
    /// order the windows were opened. Also the order the restore UI presents
    /// the candidates in.
    pub position: i64,
    /// Argument vector the window was spawned with.
    pub command: Vec<String>,
    /// Working directory, as resolved when the window was opened.
    pub cwd: String,
    /// Display name.
    pub name: String,
    /// Vendor label, or `None` when the window had none.
    pub vendor: Option<String>,
    /// Detection definition name, verbatim from the original open request.
    pub detection: Option<String>,
    /// The candidate's presentation layout, opaque to the daemon. `None`
    /// when the window had no layout saved, or when the stored value could
    /// not be read back as text (the row itself survives that degradation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_json: Option<String>,
    /// The launch profile the window was opened from. `None` when it was
    /// opened from a raw argv, or when the daemon predates this field.
    /// Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The `model` launch option the window was opened with, as passed to
    /// the profile. `None` when none was given. Omitted from the wire when
    /// `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The `effort` launch option the window was opened with, as passed to
    /// the profile. `None` when none was given. Omitted from the wire when
    /// `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The role the window was opened with. `None` when none was chosen.
    /// Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// Upper bound (bytes) on one window's layout_json, shared by the daemon's
/// store enforcement and the GUI-side pre-send validation.
pub const MAX_LAYOUT_JSON_BYTES: usize = 16_384;

/// One value of a profile as the daemon uses it, with the layer it comes
/// from. Carried by [`DaemonMessage::ProfileDetail`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileDetailEntry {
    /// The key path, outermost table first (`["model", "aliases", "fast"]`).
    pub path: Vec<String>,
    /// The value in use. A table is never a value: its keys are entries of
    /// their own, while an array is one value.
    pub value: serde_json::Value,
    /// The shipped profile's value at this path. Absent when the shipped
    /// profile has none, or when there is no shipped profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shipped: Option<serde_json::Value>,
    /// Whether the user's own file sets this value.
    pub changed: bool,
}

/// The argv a profile launches on the daemon's host, with the layer it comes
/// from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileCommandDetail {
    /// The unresolved argv in use, as [`ProfileInfo::command`] carries it.
    pub argv: Vec<String>,
    /// The shipped profile's argv on this host. Absent when there is no
    /// shipped profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shipped: Option<Vec<String>>,
    /// Whether the user's own file has a `[command]` table.
    pub changed: bool,
}

/// One launch profile, as reported by [`ClientMessage::ListProfiles`].
///
/// A 1:1 wire mirror of `yagura_daemon::profile::ProfileEntry`: `cwd` is
/// carried as a `String` here rather than the daemon's `PathBuf`, which has
/// no portable wire representation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileInfo {
    /// The profile identifier: the TOML file's name stem.
    pub id: String,
    /// The profile's declared display name.
    pub display_name: String,
    /// The detection definition this profile names, if any. `None` selects
    /// the daemon's configured default.
    pub detection: Option<String>,
    /// English reason text when this entry's detection cannot be counted on:
    /// the name breaks the naming rule, no definition layer is configured at
    /// all, the name is absent from an inventory that was read, or that
    /// inventory could not be read. `None` when the name is present in the
    /// inventory, and when `detection` is `None` unless no layer is configured
    /// at all.
    pub detection_warning: Option<String>,
    /// The profile's own default working directory, if it declared one.
    pub cwd: Option<String>,
    /// The unresolved argv a launch of this profile would carry, with the
    /// operating-system selection already applied. Empty when the profile
    /// omits `[command]` while no default shell was resolved. Carried even when
    /// empty, so the key is always present on the wire.
    pub command: Vec<String>,
    /// Whether the profile currently resolves to something launchable.
    /// `true` does not guarantee a launch will succeed.
    pub available: bool,
    /// English reason text when `available` is `false`. `None` when
    /// `available` is `true`.
    pub unavailable_reason: Option<String>,
    /// The `model` launch option this profile maps, `None` (`null` on the
    /// wire) when the profile accepts no `model`. Absent from a frame written
    /// before the field existed, which decodes as `None`.
    #[serde(default)]
    pub model: Option<LaunchOptionInfo>,
    /// The `effort` launch option this profile maps, with the same absence
    /// semantics as `model`.
    #[serde(default)]
    pub effort: Option<LaunchOptionInfo>,
    /// Whether the user lets this profile be launched. Always written.
    ///
    /// Absence decodes as `true`, an exception to R2: a daemon without this
    /// field has no disabled state and every profile it lists can be opened,
    /// so reading absence as enabled states a fact about that older peer.
    #[serde(default = "enabled_when_absent")]
    pub enabled: bool,
    /// The kind of reason [`ProfileInfo::unavailable_reason`] gives, decided
    /// together with that text. `None` when `available` is `true`, and when
    /// the peer does not carry the field.
    #[serde(default)]
    pub unavailable_kind: Option<ProfileUnavailableKind>,
    /// The profile's own guidance for a
    /// [`ProfileUnavailableKind::NeedsNativeProgram`] reason, carried apart
    /// from the reason text it is also appended to. `None` for every other
    /// kind, when the profile declares none, and when the peer does not carry
    /// the field.
    #[serde(default)]
    pub unavailable_guidance: Option<ProfileGuidance>,
    /// What the profile cannot do on this host although it is launchable;
    /// independent of `available`. Empty when nothing is limited and when the
    /// peer does not carry the field.
    #[serde(default)]
    pub limits: Vec<ProfileLimit>,
    /// Whether, on this host, the profile declares a way to hand its CLI the
    /// daemon's MCP bridge: this OS's `[mcp]` table, or a registration that
    /// registers the bridge. A window reads its own role only through that
    /// bridge. Decided from the profile alone: a launch may still drop the
    /// bridge, and a registration may not have been made yet. Absence decodes
    /// as `false`.
    #[serde(default)]
    pub takes_role: bool,
    /// Whether the profile declares a way to hand its CLI a first request when
    /// it starts. What this host keeps from working is in `limits`
    /// ([`ProfileCapability::LaunchPrompt`]). Absence decodes as `false`.
    #[serde(default)]
    pub takes_launch_prompt: bool,
    /// The argv elements the profile adds after `command` when a window starts
    /// and in no other command, in the order they are added. What yagura adds
    /// of its own, such as its bridge, is not among them. Left out when empty;
    /// absence decodes as empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch_args: Vec<String>,
}

fn enabled_when_absent() -> bool {
    true
}

/// One capability a launchable profile cannot offer on this host, as
/// [`ProfileInfo::limits`] reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileLimit {
    /// The capability that does not work.
    pub capability: ProfileCapability,
    /// English reason text.
    pub reason: String,
    /// The profile's own guidance for the limit. `None` when the profile
    /// declares none or the peer does not carry the field.
    #[serde(default)]
    pub guidance: Option<ProfileGuidance>,
}

/// A capability of a launch profile that [`ProfileLimit`] can name.
///
/// Carries a catch-all (R3) so a client built before a new capability still
/// reads the whole profile list. This build never sends `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileCapability {
    /// The `model` launch option.
    Model,
    /// The `effort` launch option.
    Effort,
    /// Launching the CLI with a first prompt.
    LaunchPrompt,
    /// Launching the CLI with the room's introduction and the note naming
    /// the window's role.
    LaunchContext,
    /// A capability this build does not know.
    #[serde(other)]
    Unknown,
}

/// What a launch profile tells its user to do about a reason it cannot be
/// used, in the parts a client shows apart: the explanation, a command to copy
/// and a page to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileGuidance {
    /// The explanation, a single line.
    pub text: String,
    /// A command the user can copy and run, if the profile names one.
    pub command: Option<String>,
    /// An `https` page that says more, if the profile names one.
    pub url: Option<String>,
}

/// Why a profile is not launchable right now, as [`ProfileInfo`] reports it.
///
/// Being switched off by the user is not a kind: [`ProfileInfo::enabled`]
/// carries that. An unrecognized wire value decodes as
/// [`ProfileUnavailableKind::Unknown`] rather than failing the frame, so a
/// peer built against a newer protocol that adds a kind stays interoperable.
/// This build never sends `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileUnavailableKind {
    /// The executable the profile names could not be found.
    NotFound,
    /// The command interpreter would reinterpret part of the command line.
    Metacharacter,
    /// The profile names no command for this operating system.
    NoCommand,
    /// The profile means the default shell, but none was resolved when the
    /// daemon started.
    NoDefaultShell,
    /// The profile wakes its CLI by running its program with the text as an
    /// argument, and that program is a Windows `.cmd` / `.bat` file.
    NeedsNativeProgram,
    /// The profile names a detection definition by a name the naming rule
    /// refuses.
    InvalidDetection,
    /// A kind this build does not know.
    #[serde(other)]
    Unknown,
}

/// One launch option a profile accepts, as [`ClientMessage::ListProfiles`]
/// reports it. The argv template the profile maps the value through is the
/// author's concern and is not carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchOptionInfo {
    /// Alias -> value pairs in the profile file's order; empty when the
    /// profile maps the option but declares no alias.
    pub aliases: Vec<LaunchOptionAlias>,
}

/// One alias a launch option declares: the short name a caller may supply
/// and the value the profile turns it into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchOptionAlias {
    /// The name a caller supplies.
    pub alias: String,
    /// The value the alias stands for.
    pub value: String,
}

/// Where a profile's list of selectable models comes from, as
/// [`DaemonMessage::ModelChoices`] reports it.
///
/// Carries no catch-all variant: a `kind` outside this set fails to decode
/// rather than turning into a guessed source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModelChoiceSource {
    /// The profile lists the models itself.
    Values,
    /// The daemon ran a command to list the models.
    Command {
        /// The command's argv as the profile declares it, before the daemon
        /// resolves the program.
        argv: Vec<String>,
    },
}

/// One model a caller may pick as an alias's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelChoice {
    /// The value passed to the launch option.
    pub id: String,
    /// A display name for the model. Omitted from the wire (rather than sent
    /// as `null`) when the source offers none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// One pending approval request: delivered to every registered approver
/// connection when submitted, and to the client the settled decision
/// concerned.
///
/// `target.status` is a snapshot taken at submit time, not a live value: an
/// approver reasoning about it later may be looking at a window whose status
/// has since changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    /// This request's identifier, unique within this daemon boot.
    pub request_id: String,
    /// The gated operation's external name (`"open_window"`,
    /// `"close_window"`, `"interrupt_window"`, `"send_message"`,
    /// `"send_handoff"`, `"send_chat"` or `"broadcast_chat"`).
    pub tool: String,
    /// Who asked.
    pub requester: ApprovalRequester,
    /// The window the operation would act on. `None` for a chat post
    /// (`send_chat` / `broadcast_chat`), which is not addressed to any one
    /// window, and for `open_window` and a `send_handoff` that opens a window
    /// from a profile, whose window does not exist yet; omitted from the wire
    /// (rather than sent as `null`) in those cases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ApprovalTarget>,
    /// The body a human must see before deciding: the `send_message` text,
    /// the `send_handoff` / chat envelope or, for `open_window`, the lines
    /// naming what would be started (`command:` or `profile:`, `cwd:` and,
    /// when known, `for:`); a `send_handoff` that opens a window carries
    /// those lines followed by its envelope. Omitted from the wire (rather than
    /// sent as `null`) for `close_window` and `interrupt_window`, which carry
    /// no body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The chat room a post would go to. `Some` only for `send_chat` /
    /// `broadcast_chat`; omitted from the wire (rather than sent as `null`)
    /// for every other tool, so a client built before this field existed
    /// keeps decoding every request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomRef>,
    /// How many milliseconds were left before the daemon denies the request by
    /// itself, when it handed this value over. A length rather than a time of
    /// day, so the two sides' clocks need not agree. `None` from a daemon that
    /// does not say, and omitted from the wire then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_ms: Option<u64>,
}

/// A room's identifier and the display name it resolved to against the room
/// list current at the moment this value was produced. Never a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomRef {
    /// The room's identifier.
    pub room_id: String,
    /// The room's display name, resolved against the rooms that existed at
    /// this value's construction time.
    pub name: String,
}

/// What kind of party a pending [`ApprovalRequest`] came from.
///
/// An unrecognized wire value decodes as [`ApprovalRequesterKind::Unknown`]
/// rather than failing the frame, so a peer built against a newer protocol
/// that adds a kind stays interoperable. This build never sends `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalRequesterKind {
    /// A client that has not claimed a window.
    External,
    /// A client that identified itself as a window.
    Window,
    /// A kind this build does not know.
    #[serde(other)]
    Unknown,
}

/// Who a pending [`ApprovalRequest`] came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequester {
    /// Which kind of party asked.
    pub kind: ApprovalRequesterKind,
    /// The requesting window's id. `Some` only for
    /// [`ApprovalRequesterKind::Window`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<String>,
    /// The requesting window's display name. `Some` only for
    /// [`ApprovalRequesterKind::Window`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The requesting window's mark ([`window_mark`] of its id). `Some` only
    /// for [`ApprovalRequesterKind::Window`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<WindowMark>,
    /// The requesting window's status when the request was submitted. `Some`
    /// only for [`ApprovalRequesterKind::Window`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<WindowStatus>,
    /// Whether `status` is a wait for the answer to a question; see
    /// [`StatusDetail::wants_answer`]. Omitted from the wire when `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wants_answer: bool,
    /// The launch profile the requesting window was opened from: a fact the
    /// daemon decided, never what the window claims. `None` for a window
    /// opened from a raw argv, and for any other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// The window a pending [`ApprovalRequest`] would act on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalTarget {
    /// The target window's id.
    pub window_id: String,
    /// The target window's display name.
    pub name: String,
    /// The target window's status at the moment the request was submitted.
    pub status: WindowStatus,
    /// Whether `status` is a wait for the answer to a question; see
    /// [`StatusDetail::wants_answer`]. Omitted from the wire when `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wants_answer: bool,
    /// The target window's mark ([`window_mark`] of [`Self::window_id`]).
    pub mark: WindowMark,
    /// The launch profile the target window was opened from. `None` for a
    /// window opened from a raw argv, or one the daemon no longer held when
    /// the request was submitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// Why a pending [`ApprovalRequest`] ended without a decision from the
/// approver being told about it.
///
/// An unrecognized wire value decodes as [`WithdrawReason::Unknown`] rather
/// than failing the frame, so a peer built against a newer protocol that adds
/// a reason stays interoperable. This build never sends `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WithdrawReason {
    /// Another approver decided first.
    Resolved,
    /// The approval deadline elapsed.
    Timeout,
    /// The requester's connection closed.
    RequesterDisconnected,
    /// An AI interrupted the window that made the request, which ends what
    /// that window was waiting for.
    RequesterInterrupted,
    /// A reason this build does not know.
    #[serde(other)]
    Unknown,
}

/// What an `interrupt_window` did ([`DaemonMessage::WindowInterrupted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptOutcome {
    /// The window's interrupt keys were written to its PTY.
    Interrupted,
    /// The window's open turn is marked to stop: its CLI's next stop event
    /// is answered with a stop, and what the window was waiting for ended.
    StopRequested,
    /// As [`InterruptOutcome::StopRequested`], for a window no main hook has
    /// reached yet: its CLI may have no hooks, so it may not stop.
    StopRequestedUnconfirmed,
    /// The window's last hook ended its turn: there is no turn to stop, and
    /// nothing was done.
    NoOpenTurn,
}

/// What became of an envelope a sender asked to withdraw
/// ([`ClientMessage::WithdrawMessage`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WithdrawOutcome {
    /// It was waiting and is out of the inbox: it never reaches the CLI.
    Withdrawn,
    /// A door or a push carries it now. It waits again if they end without
    /// handing it over, and can then be withdrawn.
    UnderWay,
    /// No live window's inbox holds an envelope of that id that the caller
    /// sent: the CLI was handed it, it was withdrawn, the id is not the
    /// caller's, or its window or the daemon ended.
    NotWaiting,
}

/// What became of an envelope a sender put in a window's inbox
/// (`send_message`, `send_handoff`, `send_report`).
///
/// `delivered` is an input handoff: the envelope reached an input the CLI
/// itself offers. It is not proof that the model read it or acted on it, and
/// the daemon cannot tell whether the CLI dropped it afterwards.
///
/// # Examples
///
/// ```
/// use yagura_protocol::DeliveryState;
///
/// let encoded = serde_json::to_string(&DeliveryState::Queued)
///     .expect("a plain enum always encodes");
/// assert_eq!(encoded, "\"queued\"");
/// assert!(serde_json::from_str::<DeliveryState>("\"bogus\"").is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryState {
    /// The CLI was handed the envelope: one of its doors printed it, its own
    /// wake command took it, or the window a handoff opened was started with
    /// it as its launch prompt.
    Delivered,
    /// The envelope waits in the window's inbox, or a door is still carrying
    /// it; the answer's note says when it is handed over.
    Queued,
    /// The window declares no way to deliver it: it was not opened from a
    /// profile that declares delivery, or its hooks were left out at launch.
    /// Nothing was put in its inbox.
    UndeliveredNoDelivery,
}

/// A 24-bit color as `[red, green, blue]`.
pub type Rgb = [u8; 3];

/// A color of a cell as the terminal model holds it. The GUI resolves it
/// against its theme; named colors 0-15 arrive as `Indexed`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CellColor {
    /// The theme's default foreground or background.
    #[default]
    Default,
    /// A palette entry, 0-255 (0-15 are what SGR 30-37/90-97/40-47/100-107 name).
    Indexed(u8),
    /// A 24-bit color.
    Rgb(Rgb),
}

/// A flag of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellFlag {
    /// SGR 1.
    Bold,
    /// SGR 2.
    Dim,
    /// SGR 3.
    Italic,
    /// SGR 4 in any of its forms.
    Underline,
    /// SGR 9.
    Strikeout,
    /// SGR 7.
    Inverse,
    /// SGR 8.
    Hidden,
    /// The cell is inside the window's selection.
    Selected,
}

/// What a run of cells looks like.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CellAttr {
    /// Foreground.
    #[serde(default)]
    pub fg: CellColor,
    /// Background.
    #[serde(default)]
    pub bg: CellColor,
    /// Flags, in `CellFlag` declaration order.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub flags: BTreeSet<CellFlag>,
}

/// Consecutive cells sharing one attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRun {
    /// Index into [`Frame::attrs`].
    pub attr: u16,
    /// One string per cell: the base character plus any combining characters
    /// the model holds in that cell. A wide cell appears once; its spacer is
    /// not listed.
    pub cells: Vec<String>,
    /// Indices (into `cells`, ascending) of the cells that are two columns wide.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wide: Vec<u16>,
}

/// One screen row of a frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameLine {
    /// The row, from 0 at the top of the view.
    pub row: u16,
    /// The line goes on in the next row (the model wrapped it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrapped: bool,
    /// The cells from column 0 on. Columns after the last run are blank cells
    /// with the default attribute.
    pub runs: Vec<FrameRun>,
}

/// The shape of the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    /// A filled block.
    Block,
    /// A line under the cell.
    Underline,
    /// A vertical bar before the cell.
    Bar,
    /// An outlined block.
    HollowBlock,
}

/// The cursor in the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorState {
    /// The row in the view.
    pub row: u16,
    /// The column; `cols` while a character waits to wrap.
    pub col: u16,
    /// Whether the program shows the cursor (`CSI ? 25 h`). The renderer draws
    /// no cursor while `ViewState::display_offset` is not 0.
    pub visible: bool,
    /// The shape the program asked for.
    pub shape: CursorShape,
}

/// What the view shows besides cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewState {
    /// How many rows the view is scrolled back from the live screen (0 = live).
    pub display_offset: u32,
    /// How many rows of history exist above the live screen.
    pub history_rows: u32,
    /// The program asked to receive mouse reports.
    pub mouse_reporting: bool,
    /// The alternate screen is up.
    pub alt_screen: bool,
}

/// A color slot a program can change with OSC 4/10/11/12.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaletteSlot {
    /// The default foreground (OSC 10).
    Foreground,
    /// The default background (OSC 11).
    Background,
    /// The cursor color (OSC 12).
    Cursor,
    /// A palette entry (OSC 4).
    Indexed(u8),
}

/// A color a program set over the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorOverride {
    /// The slot.
    pub slot: PaletteSlot,
    /// Its color.
    pub rgb: Rgb,
}

/// The theme colors the GUI draws with: [`ClientMessage::SetPalette`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    /// Default foreground.
    pub foreground: Rgb,
    /// Default background.
    pub background: Rgb,
    /// Cursor color.
    pub cursor: Rgb,
    /// Colors 0-15.
    pub ansi: Vec<Rgb>,
}

/// The colors the GUI would draw a new window with, before any view of that
/// window sends its own: [`ClientMessage::SetDefaultPalettes`].
///
/// A window takes the palette its vendor is a key of, else `app`. A key that
/// [`validate_window_vendor`] refuses can name no window, so the daemon drops
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultPalettes {
    /// The palette of a window whose vendor has none of its own.
    pub app: Palette,
    /// Palettes by window vendor.
    #[serde(default)]
    pub vendors: BTreeMap<String, Palette>,
}

const BUILT_IN_PALETTES_JSON: &str = include_str!("../built-in-palettes.json");

/// Which palette token each terminal color is read from, shared with the GUI.
const TERMINAL_TOKENS_JSON: &str = include_str!("../terminal-tokens.json");

/// `terminal-tokens.json`: the token of each terminal color, and the ANSI
/// colors 0-15 in order.
#[derive(Debug, Default, Deserialize)]
struct TerminalTokens {
    tokens: BTreeMap<String, String>,
    ansi: Vec<String>,
}

/// `built-in-palettes.json`: the default theme and the built-in palettes.
#[derive(Debug, Default, Deserialize)]
struct BuiltInPalettes {
    default_selection: String,
    palettes: BTreeMap<String, BTreeMap<String, String>>,
}

/// The palette the daemon answers color queries with before the GUI has sent
/// any [`DefaultPalettes`]. It is the GUI's default theme except when that
/// follows the OS (`system`), which the daemon cannot see: then it is dark.
///
/// Read from the same files the GUI draws its built-in themes with, by the
/// rule of [`default_palette_of`].
#[must_use]
pub fn built_in_default_palette() -> Palette {
    default_palette_of(BUILT_IN_PALETTES_JSON)
}

/// The palette that `default_selection` of a palettes file (the shape of
/// `built-in-palettes.json`) names. `light` selects the light palette; `dark`,
/// `system` (the daemon does not know the OS preference) and any other value
/// select the dark one.
///
/// Never fails: a file that cannot be read, or a palette or terminal token
/// that lacks a color, yields black for that color.
#[must_use]
pub fn default_palette_of(palettes_json: &str) -> Palette {
    let file: BuiltInPalettes = serde_json::from_str(palettes_json).unwrap_or_default();
    let name = if file.default_selection == "light" {
        "light"
    } else {
        "dark"
    };
    let mut palettes = file.palettes;
    let palette = palettes.remove(name).unwrap_or_default();
    let terminal: TerminalTokens = serde_json::from_str(TERMINAL_TOKENS_JSON).unwrap_or_default();
    let color = |key: &str| {
        terminal
            .tokens
            .get(key)
            .and_then(|token| palette.get(token))
            .and_then(|value| parse_hex_rgb(value))
            .unwrap_or([0, 0, 0])
    };
    Palette {
        foreground: color("foreground"),
        background: color("background"),
        cursor: color("cursor"),
        ansi: terminal.ansi.iter().map(|key| color(key)).collect(),
    }
}

/// `#rrggbb` as an [`Rgb`].
fn parse_hex_rgb(value: &str) -> Option<Rgb> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// One part of a frame: [`DaemonMessage::Frame`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    /// The frame number; every part of one frame carries the same value.
    pub seq: u64,
    /// Columns of the view.
    pub cols: u16,
    /// Rows of the view.
    pub rows: u16,
    /// Blank a `cols` x `rows` grid before applying `lines`. Only the first
    /// part of a frame can set it.
    pub reset: bool,
    /// This is the last part of frame `seq`; only it is acknowledged.
    pub last: bool,
    /// The attributes `lines` refer to.
    pub attrs: Vec<CellAttr>,
    /// The rows this part replaces.
    pub lines: Vec<FrameLine>,
    /// The cursor.
    pub cursor: CursorState,
    /// The view's state.
    pub view: ViewState,
    /// Every color the program has set over the theme (the whole table).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<ColorOverride>,
}

/// A terminal size in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalSize {
    /// Number of columns.
    pub cols: u16,
    /// Number of rows.
    pub rows: u16,
}

/// What the daemon does with an open request whose name a running window
/// already carries (compared by the chat mention rule) or that is reserved
/// for chat mentions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnNameTaken {
    /// Refuse the open with the `name_taken` error. The default, so a name a
    /// caller chose is never silently changed.
    #[default]
    Refuse,
    /// Open the window under `<name> <n>`, the smallest free `n` from 2.
    Number,
}

impl OnNameTaken {
    /// Whether this is the default, which is left off the wire.
    #[must_use]
    pub fn is_refuse(&self) -> bool {
        matches!(self, Self::Refuse)
    }
}

/// A message sent from the client (GUI) to the daemon.
///
/// Serialized with an internal tag (`"type"`, `snake_case`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Request to attach to a specific window session, at the size the caller
    /// will draw it at. The daemon resizes the window to `size` (when given
    /// and different), answers with [`DaemonMessage::Attached`] and then
    /// sends a [`DaemonMessage::Frame`] of every row, whatever frame is
    /// unacknowledged or held. Attaching again starts the view over.
    AttachView {
        /// The window ID to attach to (must be known to the daemon).
        window_id: String,
        /// The size to draw at, within [`MIN_WINDOW_COLS`]`..=`
        /// [`MAX_WINDOW_DIMENSION`] columns and [`MIN_WINDOW_ROWS`]`..=`
        /// [`MAX_WINDOW_DIMENSION`] rows; outside it the daemon refuses with
        /// `invalid_argument` and changes nothing. `None` keeps the window's
        /// size. A window whose child has exited keeps its size either way.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<TerminalSize>,
    },
    /// The client applied the last part of frame `seq`. The daemon sends no
    /// frame while one is unacknowledged.
    FrameAck {
        /// The frame number of the acknowledged frame.
        seq: u64,
    },
    /// The theme colors the client draws with. The daemon answers the
    /// attached window's color queries (OSC 4/10/11/12) with them; before it
    /// receives one it answers them with the palette the window took from the
    /// [`DefaultPalettes`] when it opened.
    SetPalette(Palette),
    /// The colors a window opened from now on answers its color queries with
    /// until a view sends it its own ([`ClientMessage::SetPalette`]). Each one
    /// replaces the last as a whole, and the daemon keeps it across restarts.
    /// Needs no attached view and is not answered; one with a palette that
    /// does not hold 16 ANSI colors, or with more than
    /// [`DEFAULT_PALETTES_MAX_VENDORS`] vendors, is refused as
    /// `invalid_argument` and changes nothing.
    SetDefaultPalettes(DefaultPalettes),
    /// Whether the client shows the attached window. While it does not, the
    /// daemon builds no frames for it; once it does, the next frame carries
    /// every row. A view starts shown.
    SetVisible {
        /// `true` when the window is on screen.
        visible: bool,
    },
    /// Asks for the attached window's selected text, answered by
    /// [`DaemonMessage::SelectionText`].
    CopySelection,
    /// Clears the attached window's selection; the next frame no longer marks
    /// its cells. Nothing is answered.
    ClearSelection,
    /// Moves the attached window's view `lines` rows; positive goes back into
    /// the history. The daemon keeps the view within the history.
    ScrollView {
        /// Rows to move.
        lines: i32,
    },
    /// A key press for the attached window. The daemon writes the bytes the
    /// window's terminal modes call for, or nothing.
    Key(KeyInput),
    /// Committed text (typed or from an IME) for the attached window, at most
    /// [`MAX_TEXT_INPUT_BYTES`] bytes.
    Text {
        /// The text, written as UTF-8 unchanged.
        text: String,
    },
    /// A paste into the attached window, at most [`MAX_PASTE_BYTES`] bytes.
    /// The daemon turns line breaks into CR and brackets it when the window
    /// asked for bracketed paste.
    Paste {
        /// The pasted text.
        text: String,
    },
    /// A pointer event in the attached window. Reported to the child when it
    /// tracks the mouse; otherwise not written.
    Pointer(PointerInput),
    /// A wheel event in the attached window.
    Wheel(WheelInput),
    /// The attached window's view gained or lost the focus. The child, when
    /// it asked for focus reports, is told this and, while the daemon types
    /// into the window, that it has the focus; it is told only a change.
    Focus {
        /// `true` when the window gained the focus.
        focused: bool,
    },
    /// Request to resize the PTY.
    Resize {
        /// New column count, within
        /// [`MIN_WINDOW_COLS`]`..=`[`MAX_WINDOW_DIMENSION`] (checked by the
        /// daemon, not this crate).
        cols: u16,
        /// New row count, within
        /// [`MIN_WINDOW_ROWS`]`..=`[`MAX_WINDOW_DIMENSION`] (checked the same
        /// way).
        rows: u16,
    },
    /// Liveness check; the daemon replies with [`DaemonMessage::Pong`].
    ///
    /// The `pong` is queued after the replies to every request this
    /// connection sent before the `ping`. While the connection is attached to
    /// a window, it is also queued after the frames for everything the
    /// window's feeder (the daemon thread that turns its output into frames)
    /// had received when it reached the `ping`: the output the holder had sent
    /// it, and this connection's acknowledgements, visibility,
    /// selection, scrolling, resizing and the writes that end a synchronized
    /// update. Output the child wrote that has not yet reached the feeder
    /// (still in the holder, or unread on the holder's connection) is not
    /// covered; wait for what it changes in the model instead.
    Ping,
    /// Request the daemon to terminate the child process tree and exit.
    Shutdown,
    /// Report the current or desired status of the child process (structured source).
    StatusEvent {
        /// Identifier of the process or source reporting the status (e.g., `"cli"`,
        /// `"claude-code"`, `"hook_source"`). Must match `[a-z0-9_-]{1,64}`.
        source: String,
        /// The reported status.
        status: WindowStatus,
        /// Target window ID. The daemon refuses an event without one as
        /// `invalid_argument`; it stays optional on decode so that such an
        /// event is answered with that error instead of failing the frame.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_id: Option<String>,
        /// Per-boot authentication token. Required: the pre-token
        /// wire form is rejected outright (fail-closed) rather than decoded
        /// into an unauthenticated event.
        token: String,
    },
    /// Open a new window with the given command and optional configuration.
    OpenWindow {
        /// Command and arguments to execute (required, non-empty).
        command: Vec<String>,
        /// Optional working directory (absolute or resolved by daemon).
        cwd: Option<String>,
        /// Optional display name for the window.
        name: Option<String>,
        /// Optional vendor identifier. Displayed beside the name, so it must
        /// satisfy [`validate_window_vendor`].
        vendor: Option<String>,
        /// Optional detection definition name (defaults to daemon's configured default).
        detection: Option<String>,
        /// What to do when `name` is taken. Omitted means
        /// [`OnNameTaken::Refuse`]. A request without `name` always gets a
        /// numbered default name.
        #[serde(default, skip_serializing_if = "OnNameTaken::is_refuse")]
        on_name_taken: OnNameTaken,
    },
    /// List all windows currently managed by the daemon.
    ListWindows,
    /// Query the status of a specific window.
    GetWindowStatus {
        /// The window ID to query (must be known to the daemon).
        window_id: String,
    },
    /// Send text input to a specific window without requiring an active attachment.
    SendText {
        /// The window ID to send text to.
        window_id: String,
        /// The text to put in the window's inbox as a `[yagura message]`
        /// envelope; it is never typed into the window's input.
        text: String,
    },
    /// Takes back an envelope the caller sent with `send_text` or
    /// `send_handoff`, while it still waits in its window's inbox. Only its
    /// sender may: the window that sent it, or, for a caller that is no
    /// window, the same caller that was answered with its id (an MCP session
    /// for as long as its connection to the daemon lasts, or an IPC
    /// connection). Answered with [`DaemonMessage::MessageWithdrawn`].
    WithdrawMessage {
        /// The envelope's id, as the send's answer named it.
        id: String,
    },
    /// Request to interrupt the child process (write the configured interrupt
    /// byte sequence to the PTY).
    InterruptWindow {
        /// The window ID to interrupt.
        window_id: String,
    },
    /// Request to close the window and terminate its process tree.
    CloseWindow {
        /// The window ID to close.
        window_id: String,
        /// When `true`, skip the graceful termination grace period and
        /// terminate the Job Object immediately. Defaults to `false` when
        /// omitted on the wire.
        force: Option<bool>,
    },
    /// Wait until the window reaches (or is confirmed to not be able to
    /// reach) the given status, or until the timeout elapses.
    WaitForStatus {
        /// The window ID to wait on.
        window_id: String,
        /// The status to wait for. `Unknown` is a well-formed value at the
        /// protocol layer; rejecting it as a wait target is an IPC-layer
        /// concern.
        target_status: WindowStatus,
        /// Maximum time to wait, in seconds.
        timeout_sec: u64,
    },
    /// Change a window's display name. A label change only;
    /// it never touches the child process, so an exited window can still be
    /// renamed. Only the registered approver may rename: any other connection,
    /// an identified window included, is refused as `auth_failed` before the
    /// daemon says whether the window exists.
    RenameWindow {
        /// The window ID to rename.
        window_id: String,
        /// The requested display name. Must satisfy [`validate_window_name`];
        /// every rejection reason collapses into one `invalid_argument`
        /// error on the wire.
        name: String,
    },
    /// Read the tail of the window's text as the window shows it, in logical
    /// lines (a row the window wrapped joins the next).
    ReadOutput {
        /// The window ID to read output from.
        window_id: String,
        /// Number of trailing lines to return. When omitted, the daemon
        /// applies its default (100).
        lines: Option<u32>,
    },
    /// Requests the list of detection definition names the daemon can serve:
    /// the union of its bundled definitions and its resolved detection
    /// directory, where a directory definition hides a bundled one of the
    /// same name.
    ListDetections,
    /// Requests the windows whose holder ended without the window being
    /// closed, for the restore UI. The daemon marks the candidates it returns
    /// as offered and removes them at its next start, so a candidate is
    /// offered for one start of the daemon.
    ListRestoreCandidates,
    /// Reports a window's presentation layout as an opaque JSON string the GUI
    /// owns. The daemon stores it verbatim (bounded by a byte limit the IPC
    /// layer enforces) and never interprets it.
    UpdateWindowLayout {
        /// The window ID whose layout is being reported.
        window_id: String,
        /// The layout, as a JSON string whose schema belongs to the client.
        layout_json: String,
    },
    /// Requests the list of launch profiles found under the daemon's
    /// resolved profiles directory. Always answered, even when no directory
    /// is configured (an empty list, with a warning explaining why).
    ListProfiles,
    /// Opens a new window from a launch profile or a role rather than an
    /// explicit command. At least one of `profile` and `role` is required;
    /// the caller's entry point (the Tauri command / MCP tool) enforces that
    /// and rejects a command alongside either, as this message itself carries
    /// no command field to conflict with.
    OpenWindowFromProfile {
        /// The profile identifier: a TOML file's name stem under the
        /// resolved profiles directory. With a `role` and no profile, the
        /// role's row supplies the profile.
        #[serde(default)]
        profile: Option<String>,
        /// The role the window opens as. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
        /// Optional working directory, overriding the profile's own
        /// default.
        cwd: Option<String>,
        /// Optional display name, overriding the profile's `display_name`.
        name: Option<String>,
        /// Optional `model` launch option, mapped through the profile.
        /// Defaulted so a frame written before the field existed decodes.
        #[serde(default)]
        model: Option<String>,
        /// Optional `effort` launch option, mapped through the profile.
        #[serde(default)]
        effort: Option<String>,
        /// What to do when `name` is taken. Omitted means
        /// [`OnNameTaken::Refuse`]. A request without `name` always gets a
        /// numbered default name.
        #[serde(default, skip_serializing_if = "OnNameTaken::is_refuse")]
        on_name_taken: OnNameTaken,
    },
    /// Claims this connection's origin as a specific window, proven by that
    /// window's per-boot status token. Distinct connections identify
    /// independently, and the outcome only ever widens what the connection
    /// may act on without a human in the loop (`External -> Window(id)`).
    Identify {
        /// The window ID claiming this connection.
        window_id: String,
        /// The window's per-boot status token.
        token: String,
        /// What the claimant states about itself. A window whose hooks the
        /// daemon arranged is claimed only by one declaring that window's
        /// profile; absent declares nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        declaration: Option<Declaration>,
    },
    /// Claims this connection as an approver: a party allowed to decide every
    /// pending [`ApprovalRequest`], and to act on any window without going
    /// through the approval gate itself.
    RegisterApprover,
    /// Hands work to another window: an existing one (`window_id`) or a new
    /// one opened from a launch profile (`profile`). Exactly one of the two,
    /// as [`validate_handoff_target`] decides.
    SendHandoff {
        /// The window to hand the work to. Mutually exclusive with
        /// `profile`.
        window_id: Option<String>,
        /// The launch profile to open a new window from. Mutually exclusive
        /// with `window_id`.
        profile: Option<String>,
        /// Only with `profile`; overrides the requester's cwd / the profile
        /// default.
        cwd: Option<String>,
        /// Only with `profile`; overrides the profile's `display_name`.
        name: Option<String>,
        /// Only with `profile`; the `model` launch option mapped through it.
        /// Defaulted so a frame written before the field existed decodes.
        #[serde(default)]
        model: Option<String>,
        /// Only with `profile`; the `effort` launch option mapped through it.
        #[serde(default)]
        effort: Option<String>,
        /// What to look at (path, git range, URL...). Opaque to the daemon,
        /// bounded by [`HANDOFF_REFERENCE_MAX_BYTES`].
        reference: String,
        /// The requester's own words. Opaque to the daemon, bounded by
        /// [`HANDOFF_NOTE_MAX_BYTES`].
        note: String,
        /// A text left with the daemon that the receiver is to read; see
        /// [`validate_attachment_id`].
        #[serde(default)]
        attachment_id: Option<String>,
    },
    /// Asks where the transcript of a window's conversation is, and whether it
    /// can be handed to the CLI of `profile`. Answered with
    /// [`DaemonMessage::TranscriptPlaceTold`]; nothing is opened or handed
    /// over. Only accepted from an approver.
    ///
    /// The connection is served meanwhile, so the answer may come after those
    /// to later requests. A later one of these, or a
    /// [`ClientMessage::ContinueWindow`], ends it with the error
    /// `transcript_check_replaced`.
    GetTranscriptPlace {
        /// The window whose transcript it is.
        window_id: String,
        /// The launch profile of the CLI that would receive it. `None` asks
        /// for the place alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    /// Opens a new window from `profile` whose CLI is handed, as its first
    /// request, the place of `window_id`'s transcript and what to do next.
    /// Only accepted from an approver.
    ///
    /// The place is the one the daemon holds: the request cannot name one.
    /// `seen` is only compared with it. Answered with
    /// [`DaemonMessage::WindowOpened`], or with the error
    /// `transcript_changed` when the place is no longer the one seen or cannot
    /// be handed over: nothing was opened, and
    /// [`ClientMessage::GetTranscriptPlace`] tells what it is now. The
    /// connection is served meanwhile, as it is for that one.
    ContinueWindow {
        /// The window whose work goes on. It is left as it is.
        window_id: String,
        /// The launch profile of the receiving CLI.
        profile: String,
        /// The folder the new window starts in. `None` starts it in the
        /// window's own.
        #[serde(default)]
        cwd: Option<String>,
        /// What the user wants done next, at most
        /// [`CONTINUE_REQUEST_MAX_BYTES`] bytes.
        request: String,
        /// The place the user was shown.
        seen: TranscriptPlace,
    },
    /// Settles one pending [`ApprovalRequest`]. Only accepted from a
    /// connection that has sent `register_approver`.
    ApprovalDecision {
        /// The request being settled.
        request_id: String,
        /// `true` to approve, `false` to deny.
        approved: bool,
    },
    /// Posts a message to one chat room, addressed to the window(s) its `@`
    /// mentions resolve to (or nobody, if it names none).
    SendChat {
        /// The room to post to. `None` selects the caller's own workspace
        /// room, and `"main"` the room every caller may reach; which other
        /// rooms a caller may name is the daemon's decision.
        room_id: Option<String>,
        /// The message body, at most [`CHAT_BODY_MAX_BYTES`] bytes.
        body: String,
    },
    /// Posts a message to every participant in the room but the poster.
    BroadcastChat {
        /// Same as [`ClientMessage::SendChat::room_id`].
        room_id: Option<String>,
        /// Same as [`ClientMessage::SendChat::body`].
        body: String,
    },
    /// Reads a page of the room's message history.
    ReadChat {
        /// Same as [`ClientMessage::SendChat::room_id`].
        room_id: Option<String>,
        /// Return only messages posted after this sequence number. See
        /// [`DaemonMessage::ChatMessages::next_after_seq`] for how to page
        /// forward, and the daemon's own rule for what an omitted value
        /// defaults to per caller kind.
        after_seq: Option<u64>,
        /// Maximum number of messages to return, at most
        /// [`CHAT_READ_LIMIT_MAX`]. Defaults to 50 when omitted.
        limit: Option<u32>,
    },
    /// Requests every chat room this daemon knows of. Approver-only: the
    /// listing names the workspaces windows are open in, which no other
    /// kind of connection is told about.
    ListChatRooms,
    /// Removes every message and delivery of a chat room and lifts its halt
    /// and `needs_user`; the room itself stays. Approver-only. Answered with
    /// [`DaemonMessage::ChatRoomCleared`]; an unknown room is
    /// `invalid_argument`.
    ClearChatRoom {
        /// The room to empty; `"main"` is allowed.
        room_id: String,
    },
    /// Removes a chat room altogether. Approver-only. Answered with
    /// [`DaemonMessage::ChatRoomDeleted`]. `"main"` and an unknown room are
    /// `invalid_argument`; a room a window that has not exited belongs to is
    /// `room_in_use`.
    DeleteChatRoom {
        /// The room to remove.
        room_id: String,
    },
    /// Asks which wire revision the daemon implements; answered with
    /// [`DaemonMessage::ProtocolRevision`]. A daemon built before this type
    /// existed refuses it by name.
    GetProtocolRevision,
    /// Asks what keeps this daemon from doing its job; answered with
    /// [`DaemonMessage::DaemonHealth`]. Needs no permission: the answer names
    /// no window, path or user data.
    GetDaemonHealth,
    /// A door before revision 34 asks for the window's start-up context;
    /// answered with a [`DaemonMessage::Delivery`] that holds nothing to print,
    /// since such a door prints after taking and would lose what it took.
    /// Authenticated like a status event. Revision 34's door sends
    /// [`ClientMessage::DoorRead`].
    DeliverContext {
        /// The window the hook runs in.
        window_id: String,
        /// That window's own token.
        token: String,
        /// Whether the door confirms with [`ClientMessage::DeliverDone`]
        /// before it prints; absent means `false`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        held: bool,
    },
    /// A door before revision 34 takes the parcels waiting in the window's
    /// inbox; answered with a [`DaemonMessage::Delivery`] that holds nothing to
    /// print. Revision 34's door sends [`ClientMessage::DoorRead`].
    DeliverTake {
        /// The window the hook runs in.
        window_id: String,
        /// That window's own token.
        token: String,
        /// Whether the door confirms with [`ClientMessage::DeliverDone`]
        /// before it prints; absent means `false`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        held: bool,
    },
    /// A door before revision 34 waits for a parcel; answered at once with a
    /// [`DaemonMessage::Delivery`] that holds nothing to print, and no wait is
    /// registered. Revision 34's door sends [`ClientMessage::DoorRead`].
    DeliverWait {
        /// The window the hook runs in.
        window_id: String,
        /// That window's own token.
        token: String,
        /// Whether the door confirms with [`ClientMessage::DeliverDone`]
        /// before it prints; absent means `false`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        held: bool,
    },
    /// A door before revision 34 confirms its read before it prints; answered
    /// with [`DaemonMessage::DeliverConfirmed`] saying `withdrawn`, which ends
    /// such a door without printing. Revision 34's door sends
    /// [`ClientMessage::DeliverPrinted`] after it printed.
    DeliverDone,
    /// A CLI's hook tells the daemon its session identifier; answered with
    /// [`DaemonMessage::SessionRecorded`].
    ReportSession {
        /// The window the hook runs in.
        window_id: String,
        /// That window's own token.
        token: String,
        /// The identifier the hook read from the CLI's input.
        session: String,
    },
    /// Records a new plan owned by the calling window; answered with
    /// [`DaemonMessage::PlanDetail`].
    CreatePlan {
        /// The plan's display title.
        title: String,
        /// Every task of the plan, in the caller's order.
        tasks: Vec<PlanTaskSpec>,
        /// The reference to the external ticket the plan is made from: one
        /// opaque string, checked by [`validate_ticket_ref`]. `None`, and
        /// left off the wire, for a plan made from no ticket.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticket_ref: Option<String>,
    },
    /// Replaces every task of an existing plan (and optionally its title);
    /// answered with [`DaemonMessage::PlanDetail`].
    UpdatePlan {
        /// The plan to replace.
        plan_id: String,
        /// The new title. `None` keeps the stored one.
        title: Option<String>,
        /// The full replacement task list, not a delta.
        tasks: Vec<PlanTaskSpec>,
    },
    /// Reads one plan; answered with [`DaemonMessage::PlanDetail`].
    GetPlan {
        /// The plan to read.
        plan_id: String,
    },
    /// Lists the plans the caller may see; answered with
    /// [`DaemonMessage::PlanList`].
    ListPlans,
    /// Deletes one plan; answered with [`DaemonMessage::PlanDeleted`].
    DeletePlan {
        /// The plan to delete.
        plan_id: String,
    },
    /// Reads the role-to-assignment table; answered with
    /// [`DaemonMessage::RoleList`].
    ListRoles,
    /// Replaces the whole role-to-assignment table; answered with
    /// [`DaemonMessage::RoleList`].
    SaveRoles {
        /// The full replacement table.
        roles: Vec<RoleEntry>,
        /// The role name to fall back on for a task that names no role, or
        /// names one the table has no row for. `None` clears it. Defaulted
        /// so a frame written before the field existed decodes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_role: Option<String>,
        /// Prompt files that follow a renamed row: each pair says the prompt
        /// that belonged to `from` before this save belongs to `to` after
        /// it. Omitted from the wire when empty, so an older daemon still
        /// reads the frame.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        carry_prompts: Vec<PromptCarry>,
    },
    /// Reads one role's row and prompt; answered with
    /// [`DaemonMessage::RoleDetail`].
    ///
    /// A named read is for any identified connection; an unnamed one reads
    /// the role of the calling window and is for a window only.
    GetRole {
        /// The role to read. `None` is the calling window's own role.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Writes or deletes one role's prompt file; answered with
    /// [`DaemonMessage::RoleDetail`] holding the state after the write.
    /// Approver only.
    SaveRolePrompt {
        /// The role whose prompt to write. It must be a row of the table.
        name: String,
        /// The prompt text. `None` deletes the prompt file. Defaulted so a
        /// frame with the key left out reads as a delete.
        #[serde(default)]
        text: Option<String>,
        /// The prompt text the sender last saw for this role. `None` means it
        /// saw no prompt. Omitted from the wire when `None`. Not capped by
        /// the wire.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen_text: Option<String>,
    },
    /// Sets the user's assignment override for one task; answered with
    /// [`DaemonMessage::PlanDetail`].
    SetTaskAssignment {
        /// The plan holding the task.
        plan_id: String,
        /// The task to override.
        task_id: String,
        /// The assignment that takes precedence over every other source.
        assignment: TaskAssignment,
    },
    /// Removes the user's assignment override from one task; answered with
    /// [`DaemonMessage::PlanDetail`].
    ClearTaskAssignment {
        /// The plan holding the task.
        plan_id: String,
        /// The task whose override is removed.
        task_id: String,
    },
    /// Names a window as a plan's owner; answered with
    /// [`DaemonMessage::PlanDetail`].
    SetPlanOwner {
        /// The plan whose owner changes.
        plan_id: String,
        /// The window that becomes the owner.
        window_id: String,
    },
    /// Opens a window for one task with the task's resolved assignment;
    /// answered with [`DaemonMessage::TaskWindowOpened`].
    OpenTaskWindow {
        /// The plan holding the task.
        plan_id: String,
        /// The task to open a window for.
        task_id: String,
        /// Optional display name for the new window.
        name: Option<String>,
    },
    /// Settles a [`PlanReview::Pending`] plan to [`PlanReview::Approved`],
    /// provided `version` matches the plan's current
    /// [`PlanInfo::version`]; answered with [`DaemonMessage::PlanDetail`].
    /// Approver-only, like every other message this variant's doc links to.
    ApprovePlan {
        /// The plan to approve.
        plan_id: String,
        /// The version the caller last read, so a concurrent
        /// `replace_tasks` between read and approve is rejected rather than
        /// approving tasks the caller never saw.
        version: u64,
    },
    /// Clears every [`PlanTaskInfo::review_mark`] of the plan, provided
    /// `version` matches its current [`PlanInfo::version`]; answered with
    /// [`DaemonMessage::PlanDetail`]. Approver-only.
    MarkPlanSeen {
        /// The plan whose marks are cleared.
        plan_id: String,
        /// Same role as [`ClientMessage::ApprovePlan::version`].
        version: u64,
    },
    /// Reports how the work handed to the calling window ended; answered
    /// with [`DaemonMessage::ReportSent`].
    SendReport {
        /// Whether the work succeeded.
        outcome: ReportOutcome,
        /// The reporting window's account, bounded by
        /// [`REPORT_SUMMARY_MAX_BYTES`].
        summary: String,
        /// A text left with the daemon that carries a longer result; see
        /// [`validate_attachment_id`].
        #[serde(default)]
        attachment_id: Option<String>,
    },
    /// Takes every report waiting for the calling window, waiting up to
    /// `timeout_sec` for one when none is waiting; answered with
    /// [`DaemonMessage::Reports`].
    WaitForReport {
        /// How long to wait for a report, in seconds. `0` returns at once.
        timeout_sec: u64,
    },
    /// Leaves a long text with the daemon, or adds to one; answered with
    /// [`DaemonMessage::AttachmentWritten`]. Only a window may send it.
    WriteAttachment {
        /// The text. Its size limit is a daemon setting.
        text: String,
        /// The attachment to add `text` to the end of, instead of making a
        /// new one. Only its writer may, and only until a report or a plan
        /// task points at it or a handoff names it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        append_to: Option<String>,
    },
    /// Reads part of an attachment; answered with
    /// [`DaemonMessage::AttachmentRead`]. Positions are bytes of the text's
    /// UTF-8.
    ReadAttachment {
        /// The attachment to read.
        attachment_id: String,
        /// Where the part starts, on a character boundary. Absent means the
        /// start.
        #[serde(default)]
        offset: Option<u64>,
        /// How many bytes to return. Absent means the daemon's default.
        #[serde(default)]
        length: Option<u64>,
    },
    /// Removes an attachment; answered with
    /// [`DaemonMessage::AttachmentDeleted`].
    DeleteAttachment {
        /// The attachment to remove.
        attachment_id: String,
    },
    /// Asks for the models a profile's `model` launch option can take;
    /// answered at once with [`DaemonMessage::ModelChoicesRequested`], and
    /// later with [`DaemonMessage::ModelChoices`] carrying the list.
    ///
    /// A newer request for the same profile on the same connection cancels
    /// this one: a listing not yet started never starts, and one already
    /// running finishes but its push is not sent (a push racing the newer
    /// request may still arrive, so match it by `request_id`).
    ListModelChoices {
        /// The profile whose models are listed.
        profile: String,
        /// Chosen by the requester; the daemon copies it verbatim into both
        /// the immediate answer and the later push, so the requester can pair
        /// them regardless of the order they arrive in.
        request_id: u64,
    },
    /// Replaces the aliases of a profile's `model` launch option; answered
    /// with [`DaemonMessage::ModelAliasesSaved`]. Approver-only.
    SaveModelAliases {
        /// The profile whose aliases are replaced.
        profile: String,
        /// The aliases to store, in the order to store them.
        aliases: Vec<LaunchOptionAlias>,
    },
    /// Turns a profile's launching on or off; answered with
    /// [`DaemonMessage::ProfileEnabledSet`]. Approver-only.
    SetProfileEnabled {
        /// The profile to turn on or off.
        profile: String,
        /// `true` lets the profile be launched, `false` refuses its launches.
        enabled: bool,
    },
    /// Reads every value of a profile as the daemon uses it, with the layer
    /// each comes from; answered with [`DaemonMessage::ProfileDetail`].
    /// Approver-only: the values include the profile's environment.
    GetProfileDetail {
        /// The profile to read.
        profile: String,
    },
    /// Sets the argv a profile launches on the daemon's host, or puts the
    /// shipped one back; answered with [`DaemonMessage::ProfileCommandSet`].
    /// Approver-only.
    SetProfileCommand {
        /// The profile to change.
        profile: String,
        /// The argv to launch, or `None` to remove the user's own
        /// `[command]` and use the shipped one.
        argv: Option<Vec<String>>,
    },
    /// Reads the daemon's current approval settings; answered with
    /// [`DaemonMessage::ApprovalSettings`]. Approver-only.
    GetApprovalSettings {},
    /// Turns automatic approval of one destructive tool on or off; answered
    /// with [`DaemonMessage::AutoApproveSet`]. Approver-only.
    SetAutoApprove {
        /// The tool to change (an unrecognized name is refused by the
        /// daemon, not by this crate).
        tool: String,
        /// `true` lets the tool proceed without approval, `false` requires
        /// it.
        auto_approve: bool,
    },
    /// Turns the plan review gate on or off; answered with
    /// [`DaemonMessage::PlanApprovalRequiredSet`]. Approver-only.
    SetPlanApprovalRequired {
        /// `true` requires review before a new plan is created, `false`
        /// skips it.
        required: bool,
    },
    /// Lists the profiles that describe how to register the MCP bridge with
    /// their CLI; answered with [`DaemonMessage::McpRegistrationsListed`],
    /// followed by one [`DaemonMessage::McpRegistrationStatus`] push per row.
    /// Approver-only.
    ///
    /// A newer request on the same connection cancels this one: a row read
    /// not yet started never starts, and one already running finishes but its
    /// push is not sent (a push racing the newer request may still arrive, so
    /// match it by `request_id`).
    ListMcpRegistrations {
        /// Echoed by the answer and every push it causes.
        request_id: u64,
    },
    /// Registers, updates or removes the MCP bridge with one profile's CLI;
    /// answered with [`DaemonMessage::McpRegistrationRequested`]. The outcome
    /// is pushed as a [`DaemonMessage::McpRegistrationResult`] to every
    /// registered approver, not only this connection, and may be sent again
    /// once as a copy to an approver that registers later. Approver-only.
    RunMcpRegistration {
        /// The profile whose registration is changed.
        profile: String,
        /// What to do.
        action: McpRegistrationAction,
        /// Echoed by the answer and the push it causes.
        request_id: u64,
    },
    /// A door before revision 34 runs one event of a profile's `[hook_events]`;
    /// answered with [`DaemonMessage::HookInputWanted`] when `input` is `None`
    /// and the event reads values from the hook's input, and otherwise with a
    /// [`DaemonMessage::Delivery`] that holds nothing to print: the event's
    /// status and session are still recorded. Authenticated like a status
    /// event. Revision 34's door sends [`ClientMessage::DoorRead`].
    RunHook {
        /// The window the hook runs in.
        window_id: String,
        /// That window's own token.
        token: String,
        /// The id of the profile whose `[hook_events]` names the event.
        profile: String,
        /// The event's name.
        name: String,
        /// What the hook read at the pointers the daemon asked for, in order;
        /// `None` on the first request.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<Vec<HookInputValue>>,
        /// Whether the door confirms with [`ClientMessage::DeliverDone`]
        /// before it prints; absent means `false`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        held: bool,
    },
    /// A door's read: what the door of a CLI's hook is to print. The daemon
    /// keeps what it took until the door sends [`ClientMessage::DeliverPrinted`]
    /// on the same connection; a connection that ends first gives it back.
    /// Answered with [`DaemonMessage::Delivery`], or, for a hook event that
    /// reads values from the hook's input and was sent without `input`, with
    /// [`DaemonMessage::HookInputWanted`], after which the door reads again
    /// with `input`. Authenticated like a status event.
    DoorRead {
        /// The window the hook runs in.
        window_id: String,
        /// That window's own token.
        token: String,
        /// Which door reads.
        door: Door,
    },
    /// The door printed what its [`ClientMessage::DoorRead`] was answered with.
    /// Never answered: the door ends without waiting. Only the connection that
    /// was answered can say it.
    DeliverPrinted,
    /// The launch overlay of a window whose CLI runs in another environment,
    /// made from what that environment holds: the window's launch runs its
    /// overlay door before the CLI starts. Answered with
    /// [`DaemonMessage::LaunchOverlay`], after which the window's credentials
    /// speak for it; refused with an error, after which they still do not.
    /// Authenticated like a status event.
    BuildLaunchOverlay {
        /// The window being launched.
        window_id: String,
        /// That window's own token.
        token: String,
        /// The values of the variables the window's profile names for its
        /// overlay, as the other environment holds them.
        env: BTreeMap<String, String>,
        /// The text of each file the window's profile names for its overlay
        /// that the other environment holds, by the name the profile gives it.
        files: BTreeMap<String, String>,
    },
}

/// The door a [`ClientMessage::DoorRead`] reads for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Door {
    /// The window's start-up context: the introduction and what its inbox holds.
    Context,
    /// What the window's inbox holds, at the start of a turn.
    Take,
    /// A wait for a parcel, answered when one can be pushed.
    Wait,
    /// One event of a profile's `[hook_events]`.
    Hook {
        /// The id of the profile whose `[hook_events]` names the event.
        profile: String,
        /// The event's name.
        name: String,
        /// What the hook read at the pointers the daemon asked for, in order;
        /// absent on the first read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<Vec<HookInputValue>>,
        /// Whether the door can answer [`HookPointerKind::Text`]; sent on both
        /// reads. Absent means `false`: a door that predates it cannot decode
        /// that kind, so it is never asked for it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reads_text: bool,
        /// Whether the door can answer [`HookPointerKind::Path`]; sent and
        /// read as `reads_text` is.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reads_path: bool,
    },
}

/// What a hook's input holds at one pointer, as [`Door::Hook`]
/// reports it. Carries no catch-all variant: the daemon asked for a kind and
/// gets exactly that kind back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookInputValue {
    /// There is no value at the pointer.
    Absent,
    /// There is a value at the pointer; its content is not sent.
    Present,
    /// The value at the pointer is a string of the shape of a session
    /// identifier.
    Session(String),
    /// Whether the value at the pointer equals [`HookPointer::value`]. The
    /// door compares; the value itself is not sent.
    Equal(bool),
    /// The string at the pointer as one line ([`status_detail_line`]).
    Text(String),
    /// The path at the pointer, whole and as the CLI wrote it.
    Path(String),
}

/// What the daemon wants to know about a hook's input at one pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookPointerKind {
    /// Whether a value exists.
    Presence,
    /// The value, when it is a session identifier.
    Session,
    /// Whether the value equals [`HookPointer::value`].
    Equals,
    /// The value, when it is a string, as one line. Asked only of a door that
    /// sent `reads_text` ([`Door::Hook`]).
    Text,
    /// The value, when it is an absolute path the daemon would keep; any
    /// other value is answered as absent, never cut or changed. Asked only of
    /// a door that sent `reads_path` ([`Door::Hook`]).
    Path,
}

/// One value of a hook's input the daemon asks for in
/// [`DaemonMessage::HookInputWanted`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookPointer {
    /// A JSON pointer into the hook's input.
    pub pointer: String,
    /// What to report about the value there.
    pub kind: HookPointerKind,
    /// The value an [`HookPointerKind::Equals`] compares with; absent for the
    /// other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

/// A message sent from the daemon to the client (GUI).
///
/// Serialized with an internal tag (`"type"`, `snake_case`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonMessage {
    /// Response to [`ClientMessage::AttachView`]: the child process status.
    /// A [`DaemonMessage::Frame`] of every row follows it.
    Attached {
        /// Whether the child process has already exited.
        child_exited: bool,
        /// Exit code of the child process if it has exited. `None` while it
        /// runs, or when the code could not be determined.
        exit_code: Option<i32>,
    },
    /// One part of a frame of the attached window's view.
    Frame(Frame),
    /// Response to [`ClientMessage::CopySelection`].
    SelectionText {
        /// The selected text; `None` when nothing is selected.
        text: Option<String>,
    },
    /// Response to [`ClientMessage::Ping`] (no fields).
    Pong,
    /// An error response. The connection may or may not be closed depending
    /// on `code` .
    Error {
        /// Machine-readable error code (e.g. `"frame_too_large"`,
        /// `"invalid_json"`, `"unknown_type"`, `"invalid_argument"`,
        /// `"child_exited"`, `"superseded"`, `"internal"`, `"window_not_found"`,
        /// `"spawn_failed"`, `"resource_exhausted"`, `"unsupported"`,
        /// `"name_taken"`, `"room_in_use"`).
        code: String,
        /// Human-readable, English message. Must never contain frame bodies
        /// or raw PTY data.
        message: String,
        /// The name of the request argument this rejection points at (for
        /// example `"cwd"`), when it points at one the caller itself sent.
        /// A name, never a value: this carries no path, file content or
        /// secret. `None` when no single argument is at fault, or when the
        /// daemon predates this field. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rejected_argument: Option<String>,
    },
    /// Status change notification: the detected or reported status has changed,
    /// or only what the window's CLI said about it (`status_detail`).
    ///
    /// Sent only to the attached client. Includes the window ID to identify
    /// which window's status changed.
    StatusChanged {
        /// The window ID whose status changed.
        window_id: String,
        /// The new (confirmed) status of the child process.
        status: WindowStatus,
        /// Why `status` is `Unknown`, if it is. Omitted from the wire when
        /// `None`, so a peer predating this field still decodes (and
        /// produces) a valid `StatusChanged`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unknown_reason: Option<UnknownReason>,
        /// The generation of the status pair this push reports, carrying the
        /// same meaning as [`WindowInfo::status_rev`]: the reader applies it
        /// only when it is at least as new as the generation it already
        /// holds. `None` when the daemon predates this field. Omitted from
        /// the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status_rev: Option<u64>,
        /// The daemon boot `status_rev` was counted in, carrying the same
        /// meaning as [`WindowInfo::status_boot`]. Omitted from the wire when
        /// `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status_boot: Option<StatusBoot>,
        /// The window's latest report as a plan task, carrying the same
        /// meaning as [`WindowInfo::task_report`] as of when this push was
        /// built. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task_report: Option<TaskReportMark>,
        /// The exit code when `status` is `Exited`. `None` for any other
        /// status, when the code could not be determined, or when the daemon
        /// predates this field. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        /// When the window entered `status`, as [`WindowInfo::status_at_ms`].
        /// Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status_at_ms: Option<u64>,
        /// What the window's CLI said about `status`, as
        /// [`WindowInfo::status_detail`]. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status_detail: Option<StatusDetail>,
    },
    /// Response to [`ClientMessage::OpenWindow`]: the window was opened successfully.
    WindowOpened {
        /// The assigned window ID for the newly opened window.
        window_id: String,
        /// English reason text when the window runs no detection definition:
        /// one failed to load, or no definition layer is configured at all
        /// (see the branch table on `load_definition_for`). The window is open
        /// and its status stays `Unknown`. `None` when the definition loaded,
        /// or the daemon predates this field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detection_warning: Option<String>,
        /// The name the window was given, which differs from the requested
        /// one when it was numbered. `None` when the daemon predates this
        /// field. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Response to [`ClientMessage::GetTranscriptPlace`].
    TranscriptPlaceTold {
        /// The window whose transcript it is.
        window_id: String,
        /// Where it is now.
        place: TranscriptPlace,
        /// Why it cannot be handed over. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        block: Option<TranscriptBlock>,
    },
    /// Response to [`ClientMessage::ListWindows`]: list of all managed windows.
    WindowList {
        /// Array of window metadata.
        windows: Vec<WindowInfo>,
    },
    /// Response to [`ClientMessage::GetWindowStatus`]: status of a specific window.
    WindowStatus {
        /// The window ID being queried.
        window_id: String,
        /// Current status of the window.
        status: WindowStatus,
        /// Milliseconds since the last status change. Always present (non-null).
        since_ms: u64,
        /// The last characters of the text the window's screen shows, its
        /// wrapped rows joined as `read_output` reads them. `None` if the
        /// screen shows no text.
        last_output_summary: Option<String>,
        /// The exit code when `status` is `Exited`. `None` for any other
        /// status, or when the code could not be determined.
        exit_code: Option<i32>,
        /// Why `status` is `Unknown`, if it is. Omitted from the wire when
        /// `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unknown_reason: Option<UnknownReason>,
        /// English reason text carried alongside `unknown_reason` when the
        /// window runs no detection definition: one failed to load, or no
        /// definition layer is configured at all. `None` when a definition
        /// loaded. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detection_warning: Option<String>,
        /// Whether an MCP bridge has identified itself as this window over a
        /// connection that is still open; see [`WindowInfo::mcp_connected`].
        /// Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mcp_connected: Option<bool>,
        /// How many envelopes and other parcels wait in the window's inbox
        /// to be read; see [`WindowInfo::queued_count`]. Omitted from the
        /// wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queued_count: Option<u64>,
        /// The ids of the envelopes the caller sent that wait in this
        /// window's inbox: its own window's, or, for a caller that is no
        /// window, its own (an MCP session, or an IPC connection). Omitted
        /// from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queued_ids: Option<Vec<String>>,
    },
    /// Response to [`ClientMessage::SendText`]: what became of the envelope
    /// the text was put in. Nothing is written to the window's PTY: the
    /// envelope waits in the window's inbox for its CLI's own doors.
    TextSent {
        /// The window ID the text was sent to.
        window_id: String,
        /// The envelope's id, which the envelope itself carries.
        id: String,
        /// What became of the envelope.
        state: DeliveryState,
        /// When a waiting envelope is handed over, and what could lose it.
        /// `None` when there is nothing to say. Omitted from the wire when
        /// `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// Response to [`ClientMessage::WithdrawMessage`]: what became of the
    /// envelope.
    MessageWithdrawn {
        /// The envelope's id, as the request named it.
        id: String,
        /// What became of the envelope.
        outcome: WithdrawOutcome,
    },
    /// Response to [`ClientMessage::InterruptWindow`]: what the daemon did to
    /// stop the target window's CLI.
    WindowInterrupted {
        /// The window ID that was interrupted.
        window_id: String,
        /// What was done there.
        outcome: InterruptOutcome,
    },
    /// Response to [`ClientMessage::CloseWindow`]: the window's process tree
    /// was terminated (idempotently, if the child had already exited).
    WindowClosed {
        /// The window ID that was closed.
        window_id: String,
    },
    /// Response to [`ClientMessage::WaitForStatus`]. A timeout is a normal
    /// (non-error) outcome: `status` always reflects the status observed at
    /// response-generation time and is not guaranteed to equal the wait
    /// target even when `outcome` is `"reached"`.
    WaitResult {
        /// The window ID that was waited on.
        window_id: String,
        /// Either `"reached"` or `"timeout"`.
        outcome: String,
        /// The status observed at the time this response was produced.
        status: WindowStatus,
    },
    /// Response to [`ClientMessage::RenameWindow`]: the window's display
    /// name was changed.
    WindowRenamed {
        /// The window ID that was renamed.
        window_id: String,
        /// The name as stored, re-read under the daemon's lock rather than
        /// echoed back from the request, so that concurrent renames converge
        /// on one last-writer-wins value.
        name: String,
    },
    /// Response to [`ClientMessage::ReadOutput`]: the tail of the window's
    /// text as the window shows it.
    WindowOutput {
        /// The window ID the output was read from.
        window_id: String,
        /// The text, its logical lines joined with `\n`.
        text: String,
        /// Whether the returned text was truncated (by line count or byte
        /// budget).
        truncated: bool,
    },
    /// The detection definition names available for `open_window`'s
    /// `detection` argument, sorted in byte order.
    DetectionList {
        /// The union of `bundled_names` and `directory_names`. Empty when
        /// neither layer contributes a definition: no detection directory is
        /// resolved (or it holds no valid definition, or could not be read)
        /// and the bundled layer is off.
        names: Vec<String>,
        /// The names the daemon's bundled definitions supply: a subset of
        /// `names`, empty when the bundled layer is off (an explicitly
        /// configured detection directory answers alone).
        #[serde(default)]
        bundled_names: Vec<String>,
        /// The names the resolved detection directory supplies: a subset of
        /// `names`. A name in both layers is served from the directory.
        #[serde(default)]
        directory_names: Vec<String>,
        /// English reason text when the resolved detection directory could not
        /// be enumerated (`read_dir` failure). `None` when enumeration
        /// succeeded (an empty `names` with `None` genuinely means "no
        /// definitions") or when no directory is resolved.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    /// Response to [`ClientMessage::ListRestoreCandidates`].
    RestoreCandidateList {
        /// The windows whose holder ended without the window being closed
        /// and that the daemon still offers, in ascending `position` order, the
        /// most recently opened when the response budget cannot hold them all.
        /// Empty when none was stored, when persistence is disabled, or when
        /// the response budget left no room.
        windows: Vec<RestoreCandidate>,
        /// When that configuration was recorded, in Unix epoch seconds.
        /// `None` when the store never recorded it or the recorded value
        /// could not be read back as an integer. Always present on the wire
        /// (as `null` when absent), so the field's shape does not change with
        /// its value.
        taken_at_epoch_s: Option<i64>,
    },
    /// Response to [`ClientMessage::UpdateWindowLayout`].
    WindowLayoutUpdated {
        /// The window ID whose layout was stored.
        window_id: String,
    },
    /// Response to [`ClientMessage::ListProfiles`].
    ProfileList {
        /// Every profile the resolved directory currently holds.
        profiles: Vec<ProfileInfo>,
        /// One line per excluded file, plus -- when nothing could be
        /// enumerated at all (no directory configured, a missing directory,
        /// or a path that is not a directory) -- one line explaining why.
        warnings: Vec<String>,
    },
    /// Response to [`ClientMessage::Identify`]: the connection's origin is
    /// now the named window.
    Identified {
        /// The window ID this connection identified as.
        window_id: String,
    },
    /// Response to [`ClientMessage::RegisterApprover`]: the connection is now
    /// an approver. `pending` is every request awaiting a decision at the
    /// moment of registration, so a reconnecting approver's queue is
    /// restored rather than left silently empty.
    ApproverRegistered {
        /// Every currently pending request.
        pending: Vec<ApprovalRequest>,
    },
    /// Sent to every registered approver when a destructive operation needs a
    /// human decision.
    ApprovalRequested {
        /// The request awaiting a decision.
        request: ApprovalRequest,
    },
    /// Sent to every approver other than the one who decided (or to all of
    /// them, when the request ends without a decision): the dialog is no
    /// longer actionable.
    ApprovalWithdrawn {
        /// The request that is no longer pending.
        request_id: String,
        /// Why the request ended.
        reason: WithdrawReason,
    },
    /// Response to [`ClientMessage::ApprovalDecision`]: the request was
    /// settled.
    ApprovalResolved {
        /// The request that was settled.
        request_id: String,
    },
    /// Response to [`ClientMessage::SendHandoff`]: what became of the
    /// envelope. The answer waits only for an attempt to hand it over that
    /// the request itself started.
    HandoffSent {
        /// The window that received the envelope (the newly opened one when
        /// `opened` is `true`).
        window_id: String,
        /// Whether this handoff opened the target window from a profile.
        opened: bool,
        /// The envelope's id, which the envelope itself carries.
        id: String,
        /// What became of the envelope.
        state: DeliveryState,
        /// When a waiting envelope is handed over, and what could lose it.
        /// `None` when there is nothing to say. Omitted from the wire when
        /// `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// The name of the window that received the envelope. `None` when
        /// the daemon predates this field. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Response to [`ClientMessage::SendChat`] / [`ClientMessage::BroadcastChat`]:
    /// the message was recorded (and, unless the room is halted, handed to a
    /// delivery task for each of `targets`).
    ChatPosted {
        /// The room the message was posted to.
        room_id: String,
        /// The message's sequence number within the room.
        seq: u64,
        /// The resolved window ids this message was addressed to.
        targets: Vec<String>,
        /// Whether this post's `@user` mention (or its poster) counts as the
        /// human user.
        user: bool,
        /// Raw mention text that did not resolve to exactly one participant.
        unresolved: Vec<String>,
        /// Whether the room is halted as of this post (whether or not this
        /// post is what halted it).
        halted: bool,
    },
    /// Response to [`ClientMessage::ReadChat`].
    ChatMessages {
        /// The room read from.
        room_id: String,
        /// The messages found, ascending by `seq`.
        messages: Vec<ChatMessage>,
        /// The cursor to pass as `after_seq` on the next call.
        next_after_seq: u64,
        /// The room's current halt, if any.
        halted: Option<ChatHalt>,
        /// Whether the room currently needs a human's attention.
        needs_user: bool,
        /// The room's current participants (never includes the user).
        roster: Vec<ChatParticipant>,
    },
    /// Sent to every registered approver connection when the room's
    /// `needs_user` state changes to `true`.
    ChatChanged {
        /// The room whose state changed.
        room_id: String,
        /// The sequence number of the message that triggered the change.
        seq: u64,
        /// The room's `needs_user` state at the moment of this push.
        needs_user: bool,
    },
    /// Sent to every registered approver connection when a chat room appears
    /// or the participants of one change (a window opened, ended or renamed).
    /// A `list_chat_rooms` or `read_chat` made on receiving it reflects the
    /// change.
    ChatParticipantsChanged,
    /// Sent to every registered approver connection after a room's history
    /// was cleared or the room was deleted. A GUI drops what it holds for
    /// the room and re-reads the listing.
    ChatHistoryCleared {
        /// The room that was cleared or deleted.
        room_id: String,
    },
    /// Response to [`ClientMessage::ClearChatRoom`].
    ChatRoomCleared {
        /// The room that was emptied.
        room_id: String,
    },
    /// Response to [`ClientMessage::DeleteChatRoom`].
    ChatRoomDeleted {
        /// The room that was removed.
        room_id: String,
    },
    /// Response to [`ClientMessage::ListChatRooms`].
    ChatRooms {
        /// Every room the daemon knows of: `"main"` first, then the rest by
        /// most recent activity.
        rooms: Vec<ChatRoomInfo>,
    },
    /// Response to [`ClientMessage::GetProtocolRevision`]: this build's wire
    /// revision, and the daemon start the answer comes from.
    ProtocolRevision {
        /// The wire revision the answering daemon implements -- its own
        /// build's [`PROTOCOL_REVISION`], which is not necessarily the
        /// caller's.
        revision: u32,
        /// The boot the answering daemon runs in, so a client can tell that it
        /// reached a different daemon start. `None` from a daemon built before
        /// this field, or one that could not establish its boot.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        boot: Option<StatusBoot>,
    },
    /// Response to [`ClientMessage::GetDaemonHealth`].
    DaemonHealth {
        /// Every problem the daemon has right now; empty when it has none.
        problems: Vec<DaemonProblem>,
    },
    /// Response to [`ClientMessage::DoorRead`] (and to the reads of doors
    /// before revision 34): what the hook prints and how it ends.
    Delivery {
        /// The text for the hook to print; empty when there is nothing to
        /// say.
        output: String,
        /// The stream the hook prints `output` on.
        stream: DeliveryStream,
        /// The exit code the hook ends with.
        exit_code: u8,
        /// The whole seconds the CLI gives the hook, which the door measures
        /// its own end against. Absent: the window's CLI was given no time the
        /// daemon knows; the door prints without measuring.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hook_timeout_sec: Option<u64>,
    },
    /// Response to [`ClientMessage::DeliverDone`], sent to a door before
    /// revision 34 only. `withdrawn` means the door prints nothing.
    DeliverConfirmed {
        /// Whether the held read was withdrawn instead of settled.
        withdrawn: bool,
    },
    /// Response to [`ClientMessage::BuildLaunchOverlay`]: the window's
    /// launch overlay, for the launch to hand its CLI. Sent once the window
    /// keeps that its overlay was made.
    LaunchOverlay {
        /// The overlay, as the text the CLI reads it from.
        overlay: String,
    },
    /// Response to [`ClientMessage::ReportSession`].
    SessionRecorded {
        /// Whether the daemon now holds the reported identifier. `false` for
        /// a value of a shape the daemon does not keep.
        held: bool,
    },
    /// Response carrying one whole plan: to [`ClientMessage::CreatePlan`],
    /// [`ClientMessage::UpdatePlan`], [`ClientMessage::GetPlan`],
    /// [`ClientMessage::SetTaskAssignment`],
    /// [`ClientMessage::ClearTaskAssignment`] and
    /// [`ClientMessage::SetPlanOwner`].
    PlanDetail {
        /// The plan as stored after the request.
        plan: PlanInfo,
    },
    /// Response to [`ClientMessage::ListPlans`].
    PlanList {
        /// Every plan the caller may see, in the order they were made, the
        /// oldest first.
        plans: Vec<PlanSummary>,
    },
    /// Response to [`ClientMessage::DeletePlan`].
    PlanDeleted {
        /// The plan that was deleted.
        plan_id: String,
    },
    /// Response to [`ClientMessage::ListRoles`] and
    /// [`ClientMessage::SaveRoles`]: the table as stored.
    RoleList {
        /// Every row of the role-to-assignment table, each with the state of
        /// its prompt file.
        roles: Vec<RoleListEntry>,
        /// Mirrors [`ClientMessage::SaveRoles::default_role`]: the table as
        /// stored.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_role: Option<String>,
    },
    /// Response to [`ClientMessage::GetRole`] and
    /// [`ClientMessage::SaveRolePrompt`]: one row and its prompt. Not a push.
    RoleDetail {
        /// The role's row.
        role: RoleEntry,
        /// The state of the role's prompt file, with its text when readable.
        prompt: RolePromptDetail,
        /// True when the save set aside a prompt the sender had not seen.
        /// Omitted from the wire when false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        moved_aside: bool,
    },
    /// Response to [`ClientMessage::OpenTaskWindow`].
    TaskWindowOpened {
        /// The plan holding the task.
        plan_id: String,
        /// The task the window was opened for.
        task_id: String,
        /// The newly opened window.
        window_id: String,
        /// The name the window was given. `None` when the daemon predates
        /// this field. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The assignment the window was launched with, and where it came
        /// from.
        assignment: ResolvedAssignment,
    },
    /// Sent to every registered approver when a plan's stored content
    /// changes, so a displayed copy can be read again.
    PlanChanged {
        /// The plan that changed.
        plan_id: String,
    },
    /// Response to [`ClientMessage::SendReport`].
    ReportSent {
        /// The window the report was delivered to. Always present on the
        /// wire, as `null` when no window received it.
        delivered_to: Option<String>,
        /// The plan task the report was recorded against. Always present on
        /// the wire, as `null` when the reporting window runs no plan task.
        task: Option<ReportTaskRef>,
        /// `delivered` when a waiting `wait_for_report` of the parent took
        /// the report; `queued` otherwise.
        state: DeliveryState,
        /// When a waiting report reaches its parent. `None` when there is
        /// nothing to say. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// Response to [`ClientMessage::WaitForReport`]: every report taken, in
    /// arrival order; empty when none arrived in time, or when the wait
    /// returned for `window_events`.
    Reports {
        /// The reports taken from the calling window's inbox.
        reports: Vec<ReceivedReport>,
        /// The windows that would report to the caller and have not exited,
        /// so a caller that received nothing can tell who it is waiting on.
        /// `None` when the daemon does not report this, which is not the
        /// same as waiting on no window. Omitted from the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        awaiting: Option<Vec<AwaitingWindow>>,
        /// What happened to the windows that would report to the caller, each
        /// told once, here or as a notice in the caller's inbox; empty when
        /// `reports` is not. `None` when the daemon does not report this,
        /// which is not the same as nothing having happened. Omitted from the
        /// wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_events: Option<Vec<WindowEvent>>,
    },
    /// Response to [`ClientMessage::WriteAttachment`].
    AttachmentWritten {
        /// The id of the attachment written to.
        attachment_id: String,
        /// The size of the whole stored text in bytes.
        total_bytes: u64,
    },
    /// Response to [`ClientMessage::ReadAttachment`].
    AttachmentRead {
        /// Where `text` starts, in bytes.
        offset: u64,
        /// The offset to read next. Always present on the wire, as `null` when
        /// `text` reaches the end.
        next_offset: Option<u64>,
        /// The size of the whole text in bytes.
        total_bytes: u64,
        /// The part read.
        text: String,
    },
    /// Response to [`ClientMessage::DeleteAttachment`].
    AttachmentDeleted {
        /// The attachment removed.
        attachment_id: String,
    },
    /// Immediate answer to [`ClientMessage::ListModelChoices`]: the request
    /// was accepted, and [`DaemonMessage::ModelChoices`] follows.
    ModelChoicesRequested {
        /// The request's [`ClientMessage::ListModelChoices::request_id`].
        request_id: u64,
        /// The profile whose models are being listed.
        profile: String,
    },
    /// Sent to the requesting connection when the list asked for by
    /// [`ClientMessage::ListModelChoices`] is ready or could not be taken.
    ModelChoices {
        /// The request's [`ClientMessage::ListModelChoices::request_id`].
        request_id: u64,
        /// The profile whose models were listed.
        profile: String,
        /// Where the list came from. `None` when the profile declares no
        /// source; omitted from the wire (rather than sent as `null`) then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<ModelChoiceSource>,
        /// The models found, in the source's order; empty when none were.
        choices: Vec<ModelChoice>,
        /// A one-line account of why the list could not be taken. Omitted
        /// from the wire (rather than sent as `null`) on success.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Response to [`ClientMessage::SaveModelAliases`]: the aliases as
    /// stored.
    ModelAliasesSaved {
        /// The profile whose aliases were replaced.
        profile: String,
        /// The aliases as stored.
        aliases: Vec<LaunchOptionAlias>,
    },
    /// Response to [`ClientMessage::SetProfileEnabled`]: the setting as
    /// stored.
    ProfileEnabledSet {
        /// The profile whose setting was stored.
        profile: String,
        /// The stored setting.
        enabled: bool,
    },
    /// Response to [`ClientMessage::GetProfileDetail`].
    ProfileDetail {
        /// The profile read.
        profile: String,
        /// Whether the profile is laid over a shipped profile. When `false`
        /// every value is the user's own.
        shipped_base: bool,
        /// The argv in use on the daemon's host.
        command: ProfileCommandDetail,
        /// Every value in use, in the profile's own key order.
        entries: Vec<ProfileDetailEntry>,
    },
    /// Response to [`ClientMessage::SetProfileCommand`]: the argv in use
    /// after the change.
    ProfileCommandSet {
        /// The profile changed.
        profile: String,
        /// The argv now in use.
        command: ProfileCommandDetail,
    },
    /// Response to [`ClientMessage::GetApprovalSettings`]: the daemon's
    /// current approval settings.
    ApprovalSettings {
        /// The settings read.
        settings: ApprovalSettingsInfo,
    },
    /// Response to [`ClientMessage::SetAutoApprove`]: the settings after the
    /// change.
    AutoApproveSet {
        /// The settings as stored.
        settings: ApprovalSettingsInfo,
    },
    /// Response to [`ClientMessage::SetPlanApprovalRequired`]: the settings
    /// after the change.
    PlanApprovalRequiredSet {
        /// The settings as stored.
        settings: ApprovalSettingsInfo,
    },
    /// Response to [`ClientMessage::ListMcpRegistrations`]: one row per
    /// profile that describes its registration. Each row's state follows as a
    /// [`DaemonMessage::McpRegistrationStatus`] push.
    McpRegistrationsListed {
        /// The request this answers.
        request_id: u64,
        /// The bridge executable a registration points the CLI at. `None`
        /// when the daemon found none beside itself; no row's state is read
        /// then.
        #[serde(default)]
        bridge: Option<String>,
        /// The rows, in the profile list's order.
        rows: Vec<McpRegistrationRow>,
        /// The change running when this answer was made, if any. Rows pushed
        /// afterwards do not carry it. Absent from a peer that does not send
        /// it, which reads as `None`.
        #[serde(default)]
        running: Option<McpRunningChange>,
    },
    /// Push: one row's registration state, read on behalf of a
    /// [`ClientMessage::ListMcpRegistrations`].
    McpRegistrationStatus {
        /// The request that caused this read.
        request_id: u64,
        /// The state read.
        status: McpRegistrationStatusInfo,
    },
    /// Response to [`ClientMessage::RunMcpRegistration`]: the operation was
    /// accepted and runs; its outcome follows as a
    /// [`DaemonMessage::McpRegistrationResult`] push.
    McpRegistrationRequested {
        /// The request this answers.
        request_id: u64,
        /// The profile being changed.
        profile: String,
        /// The action accepted.
        action: McpRegistrationAction,
    },
    /// Push: the outcome of a [`ClientMessage::RunMcpRegistration`], sent to
    /// every registered approver. It can also arrive as a copy (see `replay`)
    /// each time an approver registers while a last result is held.
    McpRegistrationResult {
        /// The request that caused this operation.
        request_id: u64,
        /// The profile that was changed.
        profile: String,
        /// The action that ran.
        action: McpRegistrationAction,
        /// The steps that ran, in order. The step that failed the operation is
        /// the last one; a delete step and the read that checks it never fail
        /// the operation, so steps may follow one whose exit code is not 0.
        steps: Vec<McpRegistrationStep>,
        /// Fixed English text naming why the operation failed. `None` when it
        /// succeeded or the peer does not carry the field.
        #[serde(default)]
        error: Option<String>,
        /// The registration state read after the operation.
        status: McpRegistrationStatusInfo,
        /// `true` for the copy of the last result the daemon sends to a
        /// connection only, right after it registers as an approver. It is
        /// not the completion of a live change. Absent reads as `false`.
        #[serde(default)]
        replay: bool,
    },
    /// Response to [`ClientMessage::RunHook`] without `input`, for an event
    /// that reads values from the hook's input: what to report, in order.
    HookInputWanted {
        /// The values to read, in the order `input` must answer them.
        pointers: Vec<HookPointer>,
    },
}

impl DaemonMessage {
    /// Whether this kind is one no request asks for: it is sent without a
    /// `correlation_id` whichever side sends it. Every such kind is also a
    /// [`DaemonPush`] variant. [`DaemonMessage::Error`] is not one: an error
    /// about the connection itself is made only as
    /// [`DaemonPush::ConnectionError`].
    #[must_use]
    pub fn is_push_kind(&self) -> bool {
        match self {
            Self::Frame(_)
            | Self::StatusChanged { .. }
            | Self::ApprovalRequested { .. }
            | Self::ApprovalWithdrawn { .. }
            | Self::ChatChanged { .. }
            | Self::ChatParticipantsChanged
            | Self::ChatHistoryCleared { .. }
            | Self::PlanChanged { .. }
            | Self::McpRegistrationStatus { .. }
            | Self::McpRegistrationResult { .. }
            | Self::ModelChoices { .. } => true,
            Self::Attached { .. }
            | Self::SelectionText { .. }
            | Self::Pong
            | Self::Error { .. }
            | Self::WindowOpened { .. }
            | Self::TranscriptPlaceTold { .. }
            | Self::WindowList { .. }
            | Self::WindowStatus { .. }
            | Self::TextSent { .. }
            | Self::MessageWithdrawn { .. }
            | Self::WindowInterrupted { .. }
            | Self::WindowClosed { .. }
            | Self::WaitResult { .. }
            | Self::WindowRenamed { .. }
            | Self::WindowOutput { .. }
            | Self::DetectionList { .. }
            | Self::RestoreCandidateList { .. }
            | Self::WindowLayoutUpdated { .. }
            | Self::ProfileList { .. }
            | Self::Identified { .. }
            | Self::ApproverRegistered { .. }
            | Self::ApprovalResolved { .. }
            | Self::HandoffSent { .. }
            | Self::ChatPosted { .. }
            | Self::ChatMessages { .. }
            | Self::ChatRoomCleared { .. }
            | Self::ChatRoomDeleted { .. }
            | Self::ChatRooms { .. }
            | Self::ProtocolRevision { .. }
            | Self::DaemonHealth { .. }
            | Self::Delivery { .. }
            | Self::DeliverConfirmed { .. }
            | Self::LaunchOverlay { .. }
            | Self::SessionRecorded { .. }
            | Self::PlanDetail { .. }
            | Self::PlanList { .. }
            | Self::PlanDeleted { .. }
            | Self::RoleList { .. }
            | Self::RoleDetail { .. }
            | Self::TaskWindowOpened { .. }
            | Self::ReportSent { .. }
            | Self::Reports { .. }
            | Self::AttachmentWritten { .. }
            | Self::AttachmentRead { .. }
            | Self::AttachmentDeleted { .. }
            | Self::ModelChoicesRequested { .. }
            | Self::ModelAliasesSaved { .. }
            | Self::ProfileEnabledSet { .. }
            | Self::ProfileDetail { .. }
            | Self::ProfileCommandSet { .. }
            | Self::ApprovalSettings { .. }
            | Self::AutoApproveSet { .. }
            | Self::PlanApprovalRequiredSet { .. }
            | Self::McpRegistrationsListed { .. }
            | Self::McpRegistrationRequested { .. }
            | Self::HookInputWanted { .. } => false,
        }
    }
}

/// Why the daemon is ending a connection on its own: the code a
/// [`DaemonPush::ConnectionError`] carries as the `code` of a
/// [`DaemonMessage::Error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionErrorCode {
    /// Another connection attached to the window this one viewed.
    Superseded,
    /// The peer sent a frame whose body exceeds the size the daemon reads.
    FrameTooLarge,
}

impl ConnectionErrorCode {
    /// The code as the wire spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Superseded => "superseded",
            Self::FrameTooLarge => "frame_too_large",
        }
    }
}

/// A frame the daemon sends that no request asked for. Each variant has the
/// fields of the [`DaemonMessage`] variant of the same name, and is put on
/// the wire as that variant ([`DaemonMessage::from`]), never with a
/// `correlation_id`.
#[derive(Debug, Clone, PartialEq)]
pub enum DaemonPush {
    /// See [`DaemonMessage::Frame`].
    Frame(Frame),
    /// See [`DaemonMessage::StatusChanged`].
    StatusChanged {
        /// See [`DaemonMessage::StatusChanged`].
        window_id: String,
        /// See [`DaemonMessage::StatusChanged`].
        status: WindowStatus,
        /// See [`DaemonMessage::StatusChanged`].
        unknown_reason: Option<UnknownReason>,
        /// See [`DaemonMessage::StatusChanged`].
        status_rev: Option<u64>,
        /// See [`DaemonMessage::StatusChanged`].
        status_boot: Option<StatusBoot>,
        /// See [`DaemonMessage::StatusChanged`].
        task_report: Option<TaskReportMark>,
        /// See [`DaemonMessage::StatusChanged`].
        exit_code: Option<i32>,
        /// See [`DaemonMessage::StatusChanged`].
        status_at_ms: Option<u64>,
        /// See [`DaemonMessage::StatusChanged`].
        status_detail: Option<StatusDetail>,
    },
    /// See [`DaemonMessage::ApprovalRequested`].
    ApprovalRequested {
        /// See [`DaemonMessage::ApprovalRequested`].
        request: ApprovalRequest,
    },
    /// See [`DaemonMessage::ApprovalWithdrawn`].
    ApprovalWithdrawn {
        /// See [`DaemonMessage::ApprovalWithdrawn`].
        request_id: String,
        /// See [`DaemonMessage::ApprovalWithdrawn`].
        reason: WithdrawReason,
    },
    /// See [`DaemonMessage::ChatChanged`].
    ChatChanged {
        /// See [`DaemonMessage::ChatChanged`].
        room_id: String,
        /// See [`DaemonMessage::ChatChanged`].
        seq: u64,
        /// See [`DaemonMessage::ChatChanged`].
        needs_user: bool,
    },
    /// See [`DaemonMessage::ChatParticipantsChanged`].
    ChatParticipantsChanged,
    /// See [`DaemonMessage::ChatHistoryCleared`].
    ChatHistoryCleared {
        /// See [`DaemonMessage::ChatHistoryCleared`].
        room_id: String,
    },
    /// See [`DaemonMessage::PlanChanged`].
    PlanChanged {
        /// See [`DaemonMessage::PlanChanged`].
        plan_id: String,
    },
    /// See [`DaemonMessage::McpRegistrationStatus`].
    McpRegistrationStatus {
        /// See [`DaemonMessage::McpRegistrationStatus`].
        request_id: u64,
        /// See [`DaemonMessage::McpRegistrationStatus`].
        status: McpRegistrationStatusInfo,
    },
    /// See [`DaemonMessage::McpRegistrationResult`].
    McpRegistrationResult {
        /// See [`DaemonMessage::McpRegistrationResult`].
        request_id: u64,
        /// See [`DaemonMessage::McpRegistrationResult`].
        profile: String,
        /// See [`DaemonMessage::McpRegistrationResult`].
        action: McpRegistrationAction,
        /// See [`DaemonMessage::McpRegistrationResult`].
        steps: Vec<McpRegistrationStep>,
        /// See [`DaemonMessage::McpRegistrationResult`].
        error: Option<String>,
        /// See [`DaemonMessage::McpRegistrationResult`].
        status: McpRegistrationStatusInfo,
        /// See [`DaemonMessage::McpRegistrationResult`].
        replay: bool,
    },
    /// See [`DaemonMessage::ModelChoices`].
    ModelChoices {
        /// See [`DaemonMessage::ModelChoices`].
        request_id: u64,
        /// See [`DaemonMessage::ModelChoices`].
        profile: String,
        /// See [`DaemonMessage::ModelChoices`].
        source: Option<ModelChoiceSource>,
        /// See [`DaemonMessage::ModelChoices`].
        choices: Vec<ModelChoice>,
        /// See [`DaemonMessage::ModelChoices`].
        error: Option<String>,
    },
    /// An error about the connection itself, sent as [`DaemonMessage::Error`]
    /// with the code's wire spelling and no `rejected_argument`.
    ConnectionError {
        /// Why the connection ends.
        code: ConnectionErrorCode,
        /// Human-readable, English message. Must never contain frame bodies
        /// or raw PTY data.
        message: String,
    },
}

impl From<DaemonPush> for DaemonMessage {
    fn from(push: DaemonPush) -> Self {
        match push {
            DaemonPush::Frame(frame) => Self::Frame(frame),
            DaemonPush::StatusChanged {
                window_id,
                status,
                unknown_reason,
                status_rev,
                status_boot,
                task_report,
                exit_code,
                status_at_ms,
                status_detail,
            } => Self::StatusChanged {
                window_id,
                status,
                unknown_reason,
                status_rev,
                status_boot,
                task_report,
                exit_code,
                status_at_ms,
                status_detail,
            },
            DaemonPush::ApprovalRequested { request } => Self::ApprovalRequested { request },
            DaemonPush::ApprovalWithdrawn { request_id, reason } => {
                Self::ApprovalWithdrawn { request_id, reason }
            }
            DaemonPush::ChatChanged {
                room_id,
                seq,
                needs_user,
            } => Self::ChatChanged {
                room_id,
                seq,
                needs_user,
            },
            DaemonPush::ChatParticipantsChanged => Self::ChatParticipantsChanged,
            DaemonPush::ChatHistoryCleared { room_id } => Self::ChatHistoryCleared { room_id },
            DaemonPush::PlanChanged { plan_id } => Self::PlanChanged { plan_id },
            DaemonPush::McpRegistrationStatus { request_id, status } => {
                Self::McpRegistrationStatus { request_id, status }
            }
            DaemonPush::McpRegistrationResult {
                request_id,
                profile,
                action,
                steps,
                error,
                status,
                replay,
            } => Self::McpRegistrationResult {
                request_id,
                profile,
                action,
                steps,
                error,
                status,
                replay,
            },
            DaemonPush::ModelChoices {
                request_id,
                profile,
                source,
                choices,
                error,
            } => Self::ModelChoices {
                request_id,
                profile,
                source,
                choices,
                error,
            },
            DaemonPush::ConnectionError { code, message } => Self::Error {
                code: code.as_str().to_owned(),
                message,
                rejected_argument: None,
            },
        }
    }
}

/// The stream a hook prints a [`DaemonMessage::Delivery`] on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

/// Why a daemon cannot do its job, as [`DaemonProblem::kind`] names it.
///
/// Carries no catch-all variant: a client that does not know a kind shows
/// nothing for it, and a new kind comes with a new wire revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DaemonProblemKind {
    /// The pseudoconsole bundled with the daemon is missing or altered, so no
    /// window can be opened.
    WindowsUnavailable,
}

/// One problem listed by [`DaemonMessage::DaemonHealth`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonProblem {
    /// What kind of problem this is.
    pub kind: DaemonProblemKind,
    /// The daemon's own English description of the cause, for a log.
    pub detail: String,
}

/// What [`ClientMessage::RunMcpRegistration`] does.
///
/// Carries no catch-all variant: it names the caller's intent, which must not
/// be filled in with a default, and the daemon only echoes a value it received.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpRegistrationAction {
    /// Adds the registration.
    Register,
    /// Removes the registration and adds it again.
    Update,
    /// Removes the registration.
    Remove,
}

/// One profile's registration state, as [`McpRegistrationStatusInfo::state`]
/// reports it.
///
/// `Unknown` is a serde catch-all (R3): an older client must not lose an
/// entire status frame merely because a newer daemon reports a state it
/// predates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpRegistrationState {
    /// Registered and pointing at the expected bridge and settings.
    Registered,
    /// Registered, but at least one observed value differs from the expected
    /// one (see [`McpRegistrationStatusInfo::differs_in`]).
    Differs,
    /// The CLI is installed and has no such registration.
    NotRegistered,
    /// The CLI is not installed.
    NotInstalled,
    /// The state could not be read, or is a value this build does not
    /// recognize.
    #[serde(other)]
    Unknown,
}

/// A command as the daemon would run it, for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistrationCommand {
    /// The whole argv, including any launcher in front of the CLI.
    pub argv: Vec<String>,
    /// The index in `argv` at which the CLI's own executable starts.
    pub program_at: u32,
}

/// One key a registration writes into a CLI's TOML settings file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistrationTomlValue {
    /// The key within the table.
    pub key: String,
    /// The value, written in TOML notation.
    pub value: String,
}

/// The settings a registration writes into a CLI's TOML settings file after
/// the CLI's own registration command, for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistrationTomlSet {
    /// The file, relative to the home directory.
    pub file: String,
    /// The path of the table the values are written into.
    pub table: Vec<String>,
    /// The values written.
    pub values: Vec<McpRegistrationTomlValue>,
}

/// The registration change running when a
/// [`DaemonMessage::McpRegistrationsListed`] was answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRunningChange {
    /// The `request_id` of the [`ClientMessage::RunMcpRegistration`] that
    /// started it.
    pub request_id: u64,
    /// The profile being changed.
    pub profile: String,
    /// The action running.
    pub action: McpRegistrationAction,
}

/// One row of [`DaemonMessage::McpRegistrationsListed`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistrationRow {
    /// The profile identifier.
    pub profile: String,
    /// The profile's display name.
    pub display_name: String,
    /// The group the profile's registration belongs to. `None` when the
    /// profile names none or the peer does not carry the field.
    #[serde(default)]
    pub group: Option<String>,
    /// The command that adds the registration. Where the bridge path is not
    /// yet known, the element carrying it is still a placeholder. `None`,
    /// with the key left out, when the registration only writes files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<McpRegistrationCommand>,
    /// The command that removes the registration, with the same absence
    /// semantics as `add`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove: Option<McpRegistrationCommand>,
    /// The settings written after `add`. `None` when the profile writes none
    /// or the peer does not carry the field.
    #[serde(default)]
    pub toml_set: Option<McpRegistrationTomlSet>,
    /// The entries registration writes into the CLI's files, for display.
    /// Empty when the profile writes none or the peer does not carry the
    /// field.
    #[serde(default)]
    pub entries: Vec<McpRegistrationEntry>,
    /// One line the profile asks to be shown with the row, as the profile
    /// wrote it. `None` when the profile writes none or the peer does not
    /// carry the field.
    #[serde(default)]
    pub notice: Option<String>,
}

/// One entry a registration writes into a CLI's file, for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistrationEntry {
    /// The file, relative to the home directory.
    pub file: String,
    /// The entry's name within the file.
    pub name: String,
    /// The entry's value, in the file's own notation.
    pub content: String,
}

/// One profile's registration state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistrationStatusInfo {
    /// The profile identifier.
    pub profile: String,
    /// The state read.
    pub state: McpRegistrationState,
    /// The keys whose observed value differs from the expected one; empty
    /// unless `state` is [`McpRegistrationState::Differs`].
    pub differs_in: Vec<String>,
    /// Fixed English text explaining the state. `None` when there is nothing
    /// to explain or the peer does not carry the field.
    #[serde(default)]
    pub reason: Option<String>,
    /// The resolved add command. `None` when it could not be resolved or the
    /// peer does not carry the field.
    #[serde(default)]
    pub add: Option<McpRegistrationCommand>,
    /// The resolved remove command, with the same absence semantics as
    /// `add`.
    #[serde(default)]
    pub remove: Option<McpRegistrationCommand>,
    /// The pointer of the claim whose value differs from the one
    /// registration would write, so Register and Update refuse. `None` when
    /// nothing refuses or the peer does not carry the field.
    #[serde(default)]
    pub refused_by_claim: Option<String>,
}

/// One step of a [`DaemonMessage::McpRegistrationResult`].
///
/// A step that reads or writes a file rather than running a command carries
/// an empty `argv`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRegistrationStep {
    /// The argv the step ran; empty for a file step.
    pub argv: Vec<String>,
    /// The index in `argv` at which the CLI's own executable starts.
    pub program_at: u32,
    /// The exit code. `None` when the step ran no command, the command did
    /// not exit with a code, or the peer does not carry the field.
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// The step's sanitized output, or a fixed description of a file step.
    pub output: String,
}

/// Whether the daemon's playbook (the source of its approval policy) is
/// loaded, and if not, why.
///
/// `Unknown` is a serde catch-all (R3): an older build of the caller must not
/// lose an entire [`ApprovalSettingsInfo`] frame merely because a newer
/// daemon reports a playbook state it predates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybookState {
    /// The playbook file was found and parsed; its `[approval]` / `[plans]`
    /// sections are in effect.
    Loaded,
    /// No playbook path is configured.
    NotConfigured,
    /// A playbook path is configured, but the file could not be read or
    /// parsed.
    Failed,
    /// A value this build does not recognize.
    #[serde(other)]
    Unknown,
}

/// One destructive tool's automatic-approval setting, as carried by
/// [`ApprovalSettingsInfo::tools`].
///
/// `tool` is a plain string rather than an enum: it travels from the daemon
/// (which owns the closed set of destructive tool names) to a client that may
/// predate a tool the daemon now knows about, and a plain string lets that
/// client display the setting instead of failing to decode the whole frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolAutoApprove {
    /// The tool's name (see `DestructiveTool::as_tool_name` in the daemon
    /// crate, which owns the closed set this string is drawn from).
    pub tool: String,
    /// `true` when the tool proceeds without approval.
    pub auto_approve: bool,
}

/// The daemon's approval settings, as read by [`ClientMessage::GetApprovalSettings`]
/// and echoed by every settings-changing answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalSettingsInfo {
    /// Whether the playbook backing these settings is loaded.
    pub playbook: PlaybookState,
    /// One entry per destructive tool the daemon knows about.
    pub tools: Vec<ToolAutoApprove>,
    /// `true` when a newly created plan requires review before work begins.
    pub plans_require_approval: bool,
}

/// How the work behind a task report ended.
///
/// Carries no catch-all variant: a string outside this set fails to decode
/// rather than turning into a guessed outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportOutcome {
    /// The work was completed.
    Succeeded,
    /// The work could not be completed.
    Failed,
}

/// The plan task a report was recorded against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportTaskRef {
    /// The plan holding the task.
    pub plan_id: String,
    /// The task within that plan.
    pub task_id: String,
}

/// One report as delivered to the window it was addressed to.
///
/// Every field is always present on the wire; an absent optional value is
/// `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceivedReport {
    /// The reporting window's id.
    pub from_window_id: String,
    /// The reporting window's display name.
    pub from_name: String,
    /// Whether the work succeeded.
    pub outcome: ReportOutcome,
    /// The reporting window's account.
    pub summary: String,
    /// The attachment carrying a longer result, if the reporter named one.
    #[serde(default)]
    pub attachment_id: Option<String>,
    /// The plan task the report was recorded against, if any.
    pub task: Option<ReportTaskRef>,
    /// When the report was received, in Unix epoch milliseconds.
    pub at_ms: u64,
}

/// One window a caller of [`ClientMessage::WaitForReport`] is still waiting
/// on, as listed in [`DaemonMessage::Reports::awaiting`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwaitingWindow {
    /// The window's id.
    pub window_id: String,
    /// The window's display name.
    pub name: String,
    /// The window's current status.
    pub status: WindowStatus,
    /// Whether the window's MCP bridge is identified; see
    /// [`WindowInfo::mcp_connected`]. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_connected: Option<bool>,
}

/// Something that happened to a window which would report to the caller of
/// [`ClientMessage::WaitForReport`], as listed in
/// [`DaemonMessage::Reports::window_events`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowEvent {
    /// The window's id.
    pub window_id: String,
    /// What happened to it.
    pub event: WindowEventKind,
}

/// What a [`WindowEvent`] tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowEventKind {
    /// The window's CLI has been waiting for its user's approval.
    WaitingApproval,
    /// The window exited with no report of its latest work.
    Exited,
}

/// The latest report recorded against a plan task.
///
/// Every field is always present on the wire; an absent `attachment_id` is
/// `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskReport {
    /// Whether the work succeeded.
    pub outcome: ReportOutcome,
    /// The reporting window's account.
    pub summary: String,
    /// The attachment carrying a longer result, if the reporter named one.
    pub attachment_id: Option<String>,
    /// When the report was recorded, in Unix epoch seconds.
    pub reported_at: u64,
}

/// One task of a plan as the planning window writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTaskSpec {
    /// The task's identifier, unique within its plan.
    pub task_id: String,
    /// The task's display title.
    pub title: String,
    /// The role whose row in the role table supplies an assignment.
    pub role: Option<String>,
    /// The launch profile the planning window proposes. `model` and
    /// `effort` are only meaningful together with it.
    pub profile: Option<String>,
    /// The `model` launch option the planning window proposes.
    pub model: Option<String>,
    /// The `effort` launch option the planning window proposes.
    pub effort: Option<String>,
    /// The tasks that must finish before this one starts.
    pub depends_on: Vec<String>,
    /// The paths this task is expected to write.
    pub writes: Vec<String>,
    /// A request for the window opened for this task to receive, read back
    /// through `get_plan` rather than written into the window's PTY (see
    /// [`validate_task_instruction`]). `None` when the task carries none.
    /// Omitted from the wire when `None`, so a daemon predating this field
    /// still decodes (and produces) a valid `PlanTaskSpec`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    /// An attachment holding the request, for one too long for `instruction`.
    /// Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_attachment_id: Option<String>,
}

/// A launch profile together with the launch options passed through it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskAssignment {
    /// The launch profile a task's window opens from.
    pub profile: String,
    /// The `model` launch option, mapped through the profile.
    pub model: Option<String>,
    /// The `effort` launch option, mapped through the profile.
    pub effort: Option<String>,
}

/// Where a task's resolved assignment came from.
///
/// Carries no catch-all variant: a string outside this set fails to decode
/// rather than turning into a guessed source.
///
/// # Examples
///
/// ```
/// use yagura_protocol::AssignmentSource;
///
/// let encoded = serde_json::to_string(&AssignmentSource::Unassigned)
///     .expect("a plain enum always encodes");
/// assert_eq!(encoded, "\"unassigned\"");
/// assert!(serde_json::from_str::<AssignmentSource>("\"bogus\"").is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssignmentSource {
    /// The user's override, set from the GUI.
    User,
    /// The planning window's own proposal.
    Parent,
    /// The row of the role table named by the task's role.
    Role,
    /// The role table's `default_role` row, used when the task names no
    /// role or names one the table has no row for.
    Default,
    /// No source supplied an assignment.
    Unassigned,
}

/// A task's effective assignment and the source it was taken from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedAssignment {
    /// Which source won.
    pub source: AssignmentSource,
    /// The winning assignment. `None` exactly when `source` is
    /// [`AssignmentSource::Unassigned`].
    pub assignment: Option<TaskAssignment>,
}

/// One task of a stored plan, as reported back to a reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTaskInfo {
    /// The task's identifier, unique within its plan.
    pub task_id: String,
    /// The task's display title.
    pub title: String,
    /// The role the task names, if any.
    pub role: Option<String>,
    /// The tasks that must finish before this one starts.
    pub depends_on: Vec<String>,
    /// The paths this task is expected to write.
    pub writes: Vec<String>,
    /// The index of the wave the task belongs to, counted from zero.
    pub wave: u32,
    /// The planning window's proposal, if it made one.
    pub parent: Option<TaskAssignment>,
    /// The user's override, if one is set.
    pub user: Option<TaskAssignment>,
    /// The assignment a window for this task would be opened with.
    pub resolved: ResolvedAssignment,
    /// The window last opened for this task, kept as stored even after that
    /// window closes; whether it is still alive is the reader's question.
    pub window_id: Option<String>,
    /// Whether a window was ever opened for this task. It stays `true` when a
    /// daemon start clears `window_id` because that window is gone. Always
    /// present on the wire; a daemon predating this field reports `false`.
    #[serde(default)]
    pub window_opened: bool,
    /// The latest report recorded against this task. Unlike this struct's
    /// other optional fields, omitted from the wire when `None`, so a daemon
    /// that records no reports and one that has none for this task look
    /// alike: both mean "no report is known".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<TaskReport>,
    /// The task's stored request, mirroring [`PlanTaskSpec::instruction`].
    /// `None` when the task carries none, or when the daemon predates this
    /// field. Omitted from the wire when `None`, so a peer predating this
    /// field still decodes (and produces) a valid `PlanTaskInfo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    /// Mirrors [`PlanTaskSpec::instruction_attachment_id`]. Omitted from the
    /// wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_attachment_id: Option<String>,
    /// Where delivering the task's `instruction` to its window stands.
    /// `None` when there is nothing to deliver, or when the daemon predates
    /// this field; omitted from the wire when `None`, so both read alike as
    /// "no delivery state is known".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_notice: Option<InstructionNotice>,
    /// Whether this task is new or changed since the plan's owning
    /// [`PlanInfo`] was last [`PlanReview::Approved`], as recorded by
    /// `replace_tasks`. `None` when the task carries no mark (unchanged, or
    /// the plan has never been reviewed), or when the daemon predates this
    /// field. Omitted from the wire when `None`, so both read alike as "no
    /// mark is known".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_mark: Option<ReviewMark>,
}

/// The delivery state of a plan task's `instruction` notice.
///
/// Both fields are always present on the wire; an absent `at` is `null`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstructionNotice {
    /// Where the delivery stands.
    pub state: InstructionNoticeState,
    /// When `state` was reached, in Unix epoch seconds. `None` while the
    /// notice is [`InstructionNoticeState::Pending`].
    pub at: Option<u64>,
}

/// How far delivering a plan task's `instruction` notice has come.
///
/// Carries no catch-all variant: a string outside this set fails to decode
/// rather than turning into a guessed state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstructionNoticeState {
    /// The notice has not been written to the task's window yet.
    Pending,
    /// The notice was written to the task's window.
    Delivered,
    /// The task's window closed before the notice was written.
    WindowClosed,
}

/// One stored plan in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanInfo {
    /// The plan's identifier.
    pub plan_id: String,
    /// The plan's display title.
    pub title: String,
    /// The working directory the plan's task windows open in.
    pub cwd: String,
    /// The owning window, kept as stored even after that window closes.
    /// `None` when the plan has no owner.
    pub owner_window: Option<String>,
    /// The task identifiers grouped by wave, in wave order.
    pub waves: Vec<Vec<String>>,
    /// Every task of the plan.
    pub tasks: Vec<PlanTaskInfo>,
    /// English reason text when the role table could not be read, so role
    /// rows took no part in resolving assignments.
    pub roles_warning: Option<String>,
    /// Where the plan stands in the review gate. `None` when the daemon's
    /// `plan_approval_required` policy was off when the plan was created, or
    /// when the daemon predates this field. Omitted from the wire when
    /// `None`, so both read alike as "no review is in force".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<PlanReview>,
    /// A counter `replace_tasks` increases by one on every call, starting
    /// at `0` for a plan that has never had its tasks replaced. Always
    /// present on the wire so a caller of `approve_plan` / `mark_plan_seen`
    /// can read the version to send back without a prior migration step; a
    /// daemon predating this field reports `0`.
    #[serde(default)]
    pub version: u64,
    /// The reference to the external ticket the plan was made from, as
    /// [`ClientMessage::CreatePlan::ticket_ref`] gave it. `None`, and left off
    /// the wire, for a plan made from no ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_ref: Option<String>,
}

/// One plan in a [`DaemonMessage::PlanList`] listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanSummary {
    /// The plan's identifier.
    pub plan_id: String,
    /// The plan's display title.
    pub title: String,
    /// The owning window, kept as stored even after that window closes.
    pub owner_window: Option<String>,
    /// How many tasks the plan holds.
    pub task_count: u32,
    /// Mirrors [`PlanInfo::review`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<PlanReview>,
    /// Whether any of the plan's tasks carry a [`PlanTaskInfo::review_mark`]
    /// the caller has not yet acknowledged through `mark_plan_seen`. Always
    /// present on the wire; a daemon predating this field reports `false`.
    #[serde(default)]
    pub unseen_changes: bool,
    /// Mirrors [`PlanInfo::ticket_ref`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_ref: Option<String>,
}

/// Where a plan stands in the review gate that `plan_approval_required`
/// turns on: a newly created plan starts [`PlanReview::Pending`] and an
/// approver settles it to [`PlanReview::Approved`] with `approve_plan`.
///
/// Carries no catch-all variant: a string outside this set fails to decode
/// rather than turning into a guessed state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanReview {
    /// Waiting for an approver's `approve_plan`. `open_task_window` is
    /// refused for this plan's tasks while it stands here.
    Pending,
    /// Settled by an approver's `approve_plan`.
    Approved,
}

/// Whether a plan task is new or changed since the plan was last approved,
/// as [`PlanTaskInfo::review_mark`] reports it.
///
/// Carries no catch-all variant: a string outside this set fails to decode
/// rather than turning into a guessed mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewMark {
    /// The task did not exist in the plan's previously approved tasks.
    New,
    /// The task existed before, but one of its reviewed fields differs.
    Changed,
}

/// One row of the role-to-assignment table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleEntry {
    /// The role's name, as tasks refer to it.
    pub name: String,
    /// The launch profile the role's tasks open from.
    pub profile: String,
    /// The `model` launch option, mapped through the profile.
    pub model: Option<String>,
    /// The `effort` launch option, mapped through the profile.
    pub effort: Option<String>,
}

/// Why a role's prompt file could not be read.
///
/// Carries no text of the file and no value from it: the reason is all a
/// reader of the wire learns about an unreadable file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RolePromptUnreadableReason {
    /// The file could not be opened or read (including a directory in its
    /// place).
    Io,
    /// The file is larger than the daemon reads, or its text exceeds
    /// [`ROLE_PROMPT_MAX_BYTES`] after normalization.
    TooLarge,
    /// The file is not valid UTF-8.
    NotUtf8,
    /// The file holds no text once a byte-order mark is removed.
    Empty,
    /// The text holds a character [`validate_multiline_text`] forbids.
    ForbiddenChar,
}

/// The state of one role's prompt file as [`DaemonMessage::RoleDetail`]
/// reports it, tagged by `state`.
///
/// Carries no catch-all variant: an unknown state fails to decode rather than
/// turning into a guessed one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RolePromptDetail {
    /// The role has no prompt file.
    Absent,
    /// The prompt file was read.
    Present {
        /// The text, normalized to LF with any byte-order mark removed.
        text: String,
    },
    /// The prompt file exists but could not be read.
    Unreadable {
        /// Why.
        reason: RolePromptUnreadableReason,
    },
}

/// The state of one role's prompt file as a [`DaemonMessage::RoleList`] row
/// reports it, without the text. Tagged by `state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RolePromptSummary {
    /// The role has no prompt file.
    Absent,
    /// The prompt file was read.
    Present {
        /// The text's length in UTF-8 bytes, measured the way
        /// [`ROLE_PROMPT_MAX_BYTES`] is.
        bytes: u64,
    },
    /// The prompt file exists but could not be read.
    Unreadable {
        /// Why.
        reason: RolePromptUnreadableReason,
    },
    /// The role's prompt is in `roles/removed/`, waiting for a save that
    /// stopped part way to be settled; the role's own place is not read.
    Waiting,
}

/// One row of [`DaemonMessage::RoleList`]: a [`RoleEntry`] and the state of
/// its prompt file.
///
/// On the wire the row is flat: the four keys of [`RoleEntry`] (`model` and
/// `effort` present as `null` when unset) with `prompt` beside them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleListEntry {
    /// The row itself.
    #[serde(flatten)]
    pub role: RoleEntry,
    /// The state of the row's prompt file.
    pub prompt: RolePromptSummary,
}

/// One renamed row's prompt following it, as [`ClientMessage::SaveRoles`]
/// carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptCarry {
    /// The row's name before the save.
    pub from: String,
    /// The row's name after the save.
    pub to: String,
}

/// One message in a chat room, as returned by
/// [`ClientMessage::ReadChat`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// This message's sequence number within its room.
    pub seq: u64,
    /// When this message was posted, in Unix epoch milliseconds.
    pub at_ms: u64,
    /// Who posted this message: `"window"`, `"user"`, `"external"` or
    /// `"system"`.
    pub from_kind: String,
    /// The posting window's id. `Some` only for `from_kind == "window"`.
    pub from_window_id: Option<String>,
    /// The poster's display name (`"user"` / `"external"` / `"system"` for
    /// the non-window kinds).
    pub from_name: String,
    /// The message body, verbatim.
    pub body: String,
    /// Resolved window ids this message mentioned, plus the literal string
    /// `"user"` when it mentioned `@user`.
    pub mentions: Vec<String>,
    /// Whether this message was posted through `broadcast_chat`.
    pub broadcast: bool,
    /// One delivery record per addressed window.
    pub deliveries: Vec<ChatDeliveryInfo>,
}

/// How one chat message landed in one addressed window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatDeliveryInfo {
    /// The addressed window.
    pub window_id: String,
    /// The delivery state: `"queued"`, `"delivered"`, `"undelivered_unknown"`,
    /// `"undelivered_halted"`, `"undelivered_exhausted"` or
    /// `"undelivered_restart"`.
    pub state: String,
    /// When a `"queued"` post is handed over, read off the window as it is
    /// now. `None` for every other state. Omitted from the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why the addressed window's status was `Unknown` at the moment this
    /// delivery was recorded, when that is why delivery did not happen.
    /// `None` when `state` carries no such reason, or when the value
    /// persisted for this row is not one this build recognizes (the row is
    /// kept; only the reason is dropped). Omitted from the
    /// wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_reason: Option<UnknownReason>,
}

/// One chat room in a [`DaemonMessage::ChatRooms`] listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRoomInfo {
    /// The room's identifier.
    pub room_id: String,
    /// The room's display name: the workspace's own name, extended with as
    /// much of its parent path as it takes to tell two same-named rooms
    /// apart. Never the whole path.
    pub name: String,
    /// How many of the daemon's current participants belong to this room.
    pub participant_count: u32,
    /// Whether the room currently needs a human's attention.
    pub needs_user: bool,
    /// The room's current halt, if any. Always present on the wire (as
    /// `null` when the room is not halted), the same discipline
    /// [`DaemonMessage::ChatMessages::halted`] follows.
    pub halted: Option<ChatHalt>,
    /// When this room was last posted to, in Unix epoch milliseconds.
    /// `None` -- present on the wire as `null` -- when nothing has been
    /// posted in it yet.
    pub last_at_ms: Option<u64>,
    /// Whether a window that has not exited belongs to this room's workspace.
    /// Such a room cannot be deleted. Absent on an older daemon's wire, which
    /// reads as `false`; a client should not offer the delete then.
    #[serde(default)]
    pub has_open_windows: bool,
}

/// A room's current halt, as reported by [`DaemonMessage::ChatMessages`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatHalt {
    /// Why the room halted: `"repetition"` or `"turn_budget"`.
    pub reason: String,
    /// When the halt began, in Unix epoch milliseconds.
    pub since_ms: u64,
}

/// One chat room participant, as reported by [`DaemonMessage::ChatMessages`].
/// Never includes the human user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatParticipant {
    /// The participant window's id.
    pub window_id: String,
    /// The participant window's display name.
    pub name: String,
}

/// Upper bound (bytes) on a chat message body.
pub const CHAT_BODY_MAX_BYTES: usize = 768;

/// Upper bound accepted for [`ClientMessage::ReadChat::limit`].
pub const CHAT_READ_LIMIT_MAX: u32 = 200;

/// Why a chat message body was rejected.
///
/// A distinct type from [`HandoffTextError`] / [`SendTextError`] because a
/// chat body has its own byte budget ([`CHAT_BODY_MAX_BYTES`]) and, unlike
/// [`SendTextError`], an empty body is not a valid (no-op) post.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChatBodyError {
    /// The body has no visible character: it is empty, or every character
    /// in it is whitespace or a zero-width joiner / non-joiner.
    #[error("chat message body has no visible text; to send no reply, do not post at all")]
    Empty,
    /// The body exceeds [`CHAT_BODY_MAX_BYTES`].
    #[error("chat message body is {actual} bytes, exceeding the {max}-byte limit")]
    TooLong {
        /// The limit that was exceeded ([`CHAT_BODY_MAX_BYTES`]).
        max: usize,
        /// The body's actual length in UTF-8 bytes.
        actual: usize,
    },
    /// The body contains a character forbidden in a chat message: the same
    /// set [`is_forbidden_send_text_char`] rejects for a `send_message` body
    /// (control characters other than `\n` / `\r`), for the same reason: a
    /// chat message is written into a receiving window's PTY and read by a
    /// human approver, so a redraw-capable control character must never
    /// reach either.
    ///
    /// The character itself is reported as a code point and never echoed
    /// verbatim in the message, for the same reason as
    /// [`HandoffTextError::ForbiddenChar`].
    #[error("chat message body contains the forbidden character U+{:04X} at byte offset {at}", *ch as u32)]
    ForbiddenChar {
        /// Byte offset of the offending character within the body.
        at: usize,
        /// The offending character.
        ch: char,
    },
}

/// Validates a chat message body: at least one visible character, at most [`CHAT_BODY_MAX_BYTES`]
/// UTF-8 bytes, and free of the characters [`ChatBodyError::ForbiddenChar`]
/// documents. Shares its forbidden-character rule with
/// [`validate_message_text`] ([`is_forbidden_send_text_char`]) rather than
/// restating it.
///
/// # Errors
///
/// Returns the first violation found, checked in the order empty -> too
/// long -> forbidden character.
///
/// # Examples
///
/// ```
/// use yagura_protocol::{CHAT_BODY_MAX_BYTES, ChatBodyError, validate_chat_body};
///
/// assert_eq!(validate_chat_body("hello @user"), Ok(()));
/// assert_eq!(validate_chat_body(""), Err(ChatBodyError::Empty));
/// assert!(matches!(
///     validate_chat_body(&"a".repeat(CHAT_BODY_MAX_BYTES + 1)),
///     Err(ChatBodyError::TooLong { .. })
/// ));
/// ```
pub fn validate_chat_body(value: &str) -> Result<(), ChatBodyError> {
    if !has_visible_char(value) {
        return Err(ChatBodyError::Empty);
    }
    if value.len() > CHAT_BODY_MAX_BYTES {
        return Err(ChatBodyError::TooLong {
            max: CHAT_BODY_MAX_BYTES,
            actual: value.len(),
        });
    }
    match value
        .char_indices()
        .find(|&(_, ch)| is_forbidden_send_text_char(ch))
    {
        Some((at, ch)) => Err(ChatBodyError::ForbiddenChar { at, ch }),
        None => Ok(()),
    }
}

/// Errors returned while decoding the length-prefixed frame envelope itself
/// (independent of the JSON message contents).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// The declared body length exceeds [`MAX_FRAME_BODY_LEN`].
    #[error("frame body exceeds maximum size")]
    TooLarge,
}

/// Errors returned while decoding a JSON message body into a
/// [`ClientMessage`] or [`DaemonMessage`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MessageError {
    /// The body is not valid JSON, or a required field for the (known)
    /// message type is missing / has the wrong shape.
    #[error("invalid json or missing required field")]
    InvalidJson,
    /// The `type` field does not match any variant known to the target enum.
    /// This also covers direction-violating types (e.g. a client sending a
    /// daemon-only type), since each direction has its own enum.
    #[error("unknown message type")]
    UnknownType,
}

/// Prefixes `body` with its length as a little-endian `u32` and returns the
/// resulting frame bytes.
pub fn frame_encode(body: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(4 + body.len());
    framed.extend_from_slice(&(body.len() as u32).to_le_bytes());
    framed.extend_from_slice(body);
    framed
}

/// Attempts to extract a single length-prefixed frame from the front of
/// `buf`.
///
/// - `Ok(Some((body, consumed)))`: a complete frame was available; `body` is
///   a slice into `buf` holding the JSON payload and `consumed` is the total
///   number of bytes (prefix + body) making up that frame.
/// - `Ok(None)`: not enough data has arrived yet (either the 4-byte length
///   prefix itself, or the declared body). A declared length exactly equal
///   to [`MAX_FRAME_BODY_LEN`] falls into this case while the body is still
///   arriving.
/// - `Err(FrameError::TooLarge)`: the declared length exceeds
///   [`MAX_FRAME_BODY_LEN`]. This is determined from the 4-byte prefix alone,
///   without waiting for the body to arrive.
pub fn frame_decode(buf: &[u8]) -> Result<Option<(&[u8], usize)>, FrameError> {
    if buf.len() < 4 {
        return Ok(None);
    }
    let mut len_bytes = [0u8; 4];
    len_bytes.copy_from_slice(&buf[..4]);
    let declared_len = u32::from_le_bytes(len_bytes) as usize;
    if declared_len > MAX_FRAME_BODY_LEN {
        return Err(FrameError::TooLarge);
    }
    let total_len = 4 + declared_len;
    if buf.len() < total_len {
        return Ok(None);
    }
    Ok(Some((&buf[4..total_len], total_len)))
}

/// Serializes `msg` to its JSON body (without the length prefix).
pub fn encode_client_message(msg: &ClientMessage) -> Vec<u8> {
    // `ClientMessage` contains only strings/numbers/bools, so serialization
    // cannot fail in practice; fall back to an empty body rather than panic.
    serde_json::to_vec(msg).unwrap_or_default()
}

/// Serializes `msg` to its JSON body (without the length prefix).
pub fn encode_daemon_message(msg: &DaemonMessage) -> Vec<u8> {
    serde_json::to_vec(msg).unwrap_or_default()
}

/// The `type` values recognized by [`ClientMessage`].
const CLIENT_MESSAGE_TYPES: &[&str] = &[
    "attach_view",
    "frame_ack",
    "set_palette",
    "set_default_palettes",
    "set_visible",
    "copy_selection",
    "clear_selection",
    "scroll_view",
    "key",
    "text",
    "paste",
    "pointer",
    "wheel",
    "focus",
    "resize",
    "ping",
    "shutdown",
    "status_event",
    "open_window",
    "list_windows",
    "get_window_status",
    "send_text",
    "withdraw_message",
    "interrupt_window",
    "close_window",
    "wait_for_status",
    "rename_window",
    "read_output",
    "list_detections",
    "list_restore_candidates",
    "update_window_layout",
    "list_profiles",
    "open_window_from_profile",
    "identify",
    "register_approver",
    "approval_decision",
    "send_handoff",
    "get_transcript_place",
    "continue_window",
    "send_chat",
    "broadcast_chat",
    "read_chat",
    "list_chat_rooms",
    "clear_chat_room",
    "delete_chat_room",
    "get_protocol_revision",
    "get_daemon_health",
    "create_plan",
    "update_plan",
    "get_plan",
    "list_plans",
    "delete_plan",
    "list_roles",
    "save_roles",
    "get_role",
    "save_role_prompt",
    "set_task_assignment",
    "clear_task_assignment",
    "set_plan_owner",
    "open_task_window",
    "approve_plan",
    "mark_plan_seen",
    "send_report",
    "wait_for_report",
    "write_attachment",
    "read_attachment",
    "delete_attachment",
    "list_model_choices",
    "save_model_aliases",
    "set_profile_enabled",
    "get_profile_detail",
    "set_profile_command",
    "get_approval_settings",
    "set_auto_approve",
    "set_plan_approval_required",
    "list_mcp_registrations",
    "run_mcp_registration",
    "deliver_context",
    "deliver_take",
    "deliver_wait",
    "deliver_done",
    "report_session",
    "run_hook",
    "door_read",
    "deliver_printed",
    "build_launch_overlay",
];

/// The `type` values recognized by [`DaemonMessage`].
const DAEMON_MESSAGE_TYPES: &[&str] = &[
    "attached",
    "frame",
    "selection_text",
    "pong",
    "error",
    "status_changed",
    "window_opened",
    "transcript_place_told",
    "window_list",
    "window_status",
    "text_sent",
    "message_withdrawn",
    "window_interrupted",
    "window_closed",
    "wait_result",
    "window_renamed",
    "window_output",
    "detection_list",
    "restore_candidate_list",
    "window_layout_updated",
    "profile_list",
    "identified",
    "approver_registered",
    "approval_requested",
    "approval_withdrawn",
    "approval_resolved",
    "handoff_sent",
    "chat_posted",
    "chat_messages",
    "chat_changed",
    "chat_participants_changed",
    "chat_history_cleared",
    "chat_room_cleared",
    "chat_room_deleted",
    "chat_rooms",
    "protocol_revision",
    "daemon_health",
    "plan_detail",
    "plan_list",
    "plan_deleted",
    "role_list",
    "role_detail",
    "task_window_opened",
    "plan_changed",
    "report_sent",
    "reports",
    "attachment_written",
    "attachment_read",
    "attachment_deleted",
    "model_choices_requested",
    "model_choices",
    "model_aliases_saved",
    "profile_enabled_set",
    "profile_detail",
    "profile_command_set",
    "approval_settings",
    "auto_approve_set",
    "plan_approval_required_set",
    "mcp_registrations_listed",
    "mcp_registration_status",
    "mcp_registration_requested",
    "mcp_registration_result",
    "delivery",
    "deliver_confirmed",
    "launch_overlay",
    "session_recorded",
    "hook_input_wanted",
];

/// Every `type` value [`decode_client_message`] accepts.
///
/// This is the decoder's own table, not a copy of it, so a reader that takes
/// inventory of the wire can never fall out of step with what is decoded.
pub fn client_message_wire_tags() -> &'static [&'static str] {
    CLIENT_MESSAGE_TYPES
}

/// Every `type` value [`decode_daemon_message`] accepts.
///
/// See [`client_message_wire_tags`].
pub fn daemon_message_wire_tags() -> &'static [&'static str] {
    DAEMON_MESSAGE_TYPES
}

/// The key a frame names the request it belongs to by.
const CORRELATION_ID_KEY: &str = "correlation_id";

/// What a frame body says about itself apart from its variant: the
/// correlation id it carries and its `type` tag.
///
/// Either part is `None` when the body does not carry it in a readable form
/// (not a JSON object, no such key, or a value of the wrong JSON type).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FrameLabel {
    /// The `correlation_id`, when present and an unsigned 64-bit integer.
    pub correlation_id: Option<u64>,
    /// The `type` tag, when present and a string. It is not checked against
    /// the known tables.
    pub tag: Option<String>,
}

/// Reads the correlation id and the `type` tag of a frame body, in either
/// direction, without decoding the variant.
///
/// A body that fails to decode into a message still yields its label whenever
/// it is a JSON object, which lets a reader answer a malformed frame by name.
pub fn read_frame_label(body: &[u8]) -> FrameLabel {
    match serde_json::from_slice::<serde_json::Value>(body) {
        Ok(value) => label_of(&value),
        Err(_) => FrameLabel::default(),
    }
}

fn label_of(value: &serde_json::Value) -> FrameLabel {
    FrameLabel {
        correlation_id: value
            .get(CORRELATION_ID_KEY)
            .and_then(serde_json::Value::as_u64),
        tag: value
            .get("type")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    }
}

/// Shared decode path for both message directions: parse as generic JSON
/// first so that an unrecognized `type` can be distinguished from a known
/// type with malformed/missing fields. A `correlation_id` that is present but
/// not an unsigned 64-bit integer is a malformed frame.
fn decode_message<T>(body: &[u8], known_types: &[&str]) -> Result<(Option<u64>, T), MessageError>
where
    T: serde::de::DeserializeOwned,
{
    let value: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| MessageError::InvalidJson)?;
    let label = label_of(&value);
    if value.get(CORRELATION_ID_KEY).is_some() && label.correlation_id.is_none() {
        return Err(MessageError::InvalidJson);
    }
    let type_field = label.tag.as_deref().ok_or(MessageError::InvalidJson)?;
    if !known_types.contains(&type_field) {
        return Err(MessageError::UnknownType);
    }
    let message = serde_json::from_value(value).map_err(|_| MessageError::InvalidJson)?;
    Ok((label.correlation_id, message))
}

/// Serializes `msg` with `correlation_id` beside its `type` when given.
fn encode_with_correlation_id<T: Serialize>(msg: &T, correlation_id: Option<u64>) -> Vec<u8> {
    let Some(id) = correlation_id else {
        return serde_json::to_vec(msg).unwrap_or_default();
    };
    let mut value = serde_json::to_value(msg).unwrap_or_default();
    if let serde_json::Value::Object(fields) = &mut value {
        fields.insert(CORRELATION_ID_KEY.to_string(), serde_json::Value::from(id));
    }
    serde_json::to_vec(&value).unwrap_or_default()
}

/// Serializes `msg` with an optional `correlation_id` at the top level.
///
/// With `None` the body is what [`encode_client_message`] writes.
pub fn encode_correlated_client_message(
    msg: &ClientMessage,
    correlation_id: Option<u64>,
) -> Vec<u8> {
    encode_with_correlation_id(msg, correlation_id)
}

/// Serializes `msg` with an optional `correlation_id` at the top level.
///
/// With `None` the body is what [`encode_daemon_message`] writes.
pub fn encode_correlated_daemon_message(
    msg: &DaemonMessage,
    correlation_id: Option<u64>,
) -> Vec<u8> {
    encode_with_correlation_id(msg, correlation_id)
}

/// Like [`decode_client_message`], and also returns the frame's
/// `correlation_id`.
///
/// # Errors
///
/// As [`decode_client_message`]; additionally [`MessageError::InvalidJson`]
/// when a `correlation_id` is present but is not an unsigned 64-bit integer.
pub fn decode_correlated_client_message(
    body: &[u8],
) -> Result<(Option<u64>, ClientMessage), MessageError> {
    decode_message(body, CLIENT_MESSAGE_TYPES)
}

/// Like [`decode_daemon_message`], and also returns the frame's
/// `correlation_id`.
///
/// # Errors
///
/// As [`decode_correlated_client_message`].
pub fn decode_correlated_daemon_message(
    body: &[u8],
) -> Result<(Option<u64>, DaemonMessage), MessageError> {
    decode_message(body, DAEMON_MESSAGE_TYPES)
}

/// Decodes a JSON message body into a [`ClientMessage`].
///
/// A `type` field is first checked against the known client-side variants:
/// if it does not match any of them (including known daemon-only types,
/// e.g. `"output"`), [`MessageError::UnknownType`] is returned. If the type
/// is known but the JSON is otherwise malformed or missing required fields,
/// [`MessageError::InvalidJson`] is returned.
pub fn decode_client_message(body: &[u8]) -> Result<ClientMessage, MessageError> {
    decode_message(body, CLIENT_MESSAGE_TYPES).map(|(_, message)| message)
}

/// Decodes a JSON message body into a [`DaemonMessage`].
///
/// See [`decode_client_message`] for the type-checking behavior.
pub fn decode_daemon_message(body: &[u8]) -> Result<DaemonMessage, MessageError> {
    decode_message(body, DAEMON_MESSAGE_TYPES).map(|(_, message)| message)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod credentials_tests {
    use super::*;
    use std::ffi::OsString;

    fn os(value: &str) -> Option<OsString> {
        Some(OsString::from(value))
    }

    /// A directory of one test's own, removed with what it holds when dropped.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "yagura-protocol-cred-{}-{test}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("create the temp dir");
            Self(dir)
        }

        fn file_with(&self, name: &str, contents: &str) -> std::path::PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("write the file");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn open_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
        std::fs::File::open(path)
    }

    #[test]
    fn the_environment_pair_wins_and_an_empty_value_is_no_value() {
        let scratch = Scratch::new("env-wins");
        let file = scratch.file_with("env-wins.json", r#"{"window_id":"f","token":"ft"}"#);
        let from_env = window_credentials(os("w"), os("t"), Some(&file), open_file).expect("claim");
        assert_eq!(
            (from_env.window_id.as_str(), from_env.token.as_str()),
            ("w", "t")
        );
        for (id, token) in [
            (os(""), os("t")),
            (os("w"), os("")),
            (os(""), os("")),
            (None, os("t")),
        ] {
            let claim =
                window_credentials(id, token, Some(&file), open_file).expect("falls to the file");
            assert_eq!(claim.window_id, "f");
        }
        assert_eq!(window_credentials(os(""), os(""), None, open_file), None);
        assert_eq!(window_credentials(None, None, None, open_file), None);
    }

    #[test]
    fn a_file_that_is_missing_large_malformed_or_has_an_empty_field_names_no_window() {
        let scratch = Scratch::new("no-window");
        let huge = format!(
            r#"{{"window_id":"w","token":"{}"}}"#,
            "a".repeat(usize::try_from(CREDENTIALS_FILE_MAX_BYTES).unwrap())
        );
        let cases = [
            scratch.file_with("huge.json", &huge),
            scratch.file_with("garbled.json", "not json"),
            scratch.file_with("no-token.json", r#"{"window_id":"w"}"#),
            scratch.file_with("empty-id.json", r#"{"window_id":"","token":"t"}"#),
            scratch.file_with("empty-token.json", r#"{"window_id":"w","token":""}"#),
            scratch.0.join("absent.json"),
        ];
        for path in cases {
            assert_eq!(
                window_credentials(None, None, Some(&path), open_file),
                None,
                "{path:?}"
            );
        }
    }

    #[test]
    fn the_token_does_not_appear_in_debug_output() {
        let claim = WindowCredentials {
            window_id: "w".to_string(),
            token: "SECRET".to_string(),
        };
        assert!(!format!("{claim:?}").contains("SECRET"));
    }

    #[test]
    fn the_credentials_path_is_the_single_non_empty_value_after_the_flag() {
        let args = |items: &[&str]| items.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        assert!(credentials_path_arg(&args(&["--credentials", "p", "--x"])).is_some());
        for bad in [
            &["--credentials"][..],
            &["--credentials", ""],
            &["--credentials", "a", "--credentials", "b"],
            &[],
        ] {
            assert_eq!(credentials_path_arg(&args(bad)), None);
        }
    }
}
