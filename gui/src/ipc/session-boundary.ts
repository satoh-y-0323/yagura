/**
 * The single WebView-side boundary for everything that crosses the Tauri IPC
 * edge: the canonical session events and the command results.
 *
 * `gui/src-tauri/src/events.rs` is the source of truth for these shapes, so
 * the field names are copied verbatim (snake_case). Everything the core sends
 * is accepted as `unknown` and validated here; no other module has to trust
 * the boundary.
 */
import {
  caughtValueText,
  foldExternalText,
  formatApprovalBody,
  formatChatBody,
  formatCommandLine,
  formatPathForDisplay,
  sanitizeForDisplay,
  type DisplayBlock,
  type DisplayLine,
} from '../display/untrusted-text';
import { readApprovalPassages, type ApprovalPassage } from './approval-envelope';
import { formatMention } from './mention-syntax';
import { parseLayoutJson, type LayoutV1 } from '../session/restore-model';
import type { ApprovalRequesterKind, WindowMark, WithdrawReason } from '../session/approval-types';
import type {
  ClientConfigFailure,
  DaemonRecoveryStatus,
  DaemonUnavailableReason,
  StartupEnvFailure,
} from '../session/recovery-types';
import type { DesktopNoticeAvailability, GuiPresence } from '../notices/notice-model';

/** The canonical session events emitted by the Tauri core. */
export const SESSION_EVENT = {
  exit: 'session://exit',
  windowLink: 'session://window-link',
  daemonConnected: 'session://daemon-connected',
  status: 'session://status',
  approvalRequested: 'session://approval-requested',
  approvalWithdrawn: 'session://approval-withdrawn',
  approvalReset: 'session://approval-reset',
  approvalRegistrationRefused: 'session://approval-registration-refused',
  chatChanged: 'session://chat-changed',
  chatParticipantsChanged: 'session://chat-participants-changed',
  chatHistoryCleared: 'session://chat-history-cleared',
  planChanged: 'session://plan-changed',
  modelChoices: 'session://model-choices',
  daemonRecovery: 'session://daemon-recovery',
  daemonCompatibility: 'session://daemon-compatibility',
  mcpRegistrationStatus: 'session://mcp-registration-status',
  mcpRegistrationResult: 'session://mcp-registration-result',
} as const;

/** Name of one of the canonical session events. */
export type SessionEventName = (typeof SESSION_EVENT)[keyof typeof SESSION_EVENT];

/** Fewest PTY columns the core accepts (the same value as Rust's `yagura_protocol::MIN_WINDOW_COLS`). */
export const MIN_PTY_COLS = 2;

/** Fewest PTY rows the core accepts (the same value as Rust's `yagura_protocol::MIN_WINDOW_ROWS`). */
export const MIN_PTY_ROWS = 1;

/** Largest PTY dimension the core accepts: the same value as Rust's `yagura_protocol::MAX_WINDOW_DIMENSION`. */
export const MAX_PTY_DIMENSION = 1000;

/** The `error.code` a daemon answers with when a live window already carries the name. */
export const NAME_TAKEN_CODE = 'name_taken';

/** The `error.code` a daemon answers with when asked to delete a room a window is open in. */
export const ROOM_IN_USE_CODE = 'room_in_use';

/** The id of the room every window can reach, which cannot be deleted. */
export const MAIN_CHAT_ROOM_ID = 'main';

/**
 * Fields every window-scoped payload carries.
 *
 * `window_id` is required rather than optional: a missing id would otherwise
 * fall back to some default window and route another window's bytes into it
 * silently, so the absence has to be a detectable failure.
 */
export interface WindowScoped {
  /** The window the event belongs to. */
  window_id: string;
}

/** Payload of `session://exit`. */
export interface ExitPayload extends WindowScoped {
  /** Exit code of the child process; `null` when it could not be determined. */
  exit_code: number | null;
}

/** A 24-bit color as `[red, green, blue]`. */
export type Rgb = [number, number, number];

/** A color of a cell; the theme resolves `default` and palette entries. */
export type CellColor = 'default' | { indexed: number } | { rgb: Rgb };

/** A flag of a cell; `selected` marks a cell inside the window's selection. */
export type CellFlag =
  'bold' | 'dim' | 'italic' | 'underline' | 'strikeout' | 'inverse' | 'hidden' | 'selected';

/** What a run of cells looks like. */
export interface CellAttr {
  fg: CellColor;
  bg: CellColor;
  flags: CellFlag[];
}

/** Consecutive cells sharing one attribute. */
export interface FrameRun {
  /** Index into {@link Frame.attrs}. */
  attr: number;
  /** One string per cell; a wide cell appears once. */
  cells: string[];
  /** Indices into `cells`, ascending, of the cells two columns wide. */
  wide: number[];
}

/** One screen row of a frame. */
export interface FrameLine {
  row: number;
  /** The line goes on in the next row. */
  wrapped: boolean;
  /** Cells from column 0 on; the columns after the last run are blank. */
  runs: FrameRun[];
}

/** The shape of the cursor. */
export type CursorShape = 'block' | 'underline' | 'bar' | 'hollow_block';

/** The cursor in the view. */
export interface CursorState {
  row: number;
  /** The column; `cols` while a character waits to wrap. */
  col: number;
  visible: boolean;
  shape: CursorShape;
}

/** What the view shows besides cells. */
export interface ViewState {
  /** Rows the view is scrolled back from the live screen (0 = live). */
  display_offset: number;
  history_rows: number;
  /** The program in the window asked for mouse reports. */
  mouse_reporting: boolean;
  alt_screen: boolean;
}

/** A color slot a program can change with OSC 4/10/11/12. */
export type PaletteSlot = 'foreground' | 'background' | 'cursor' | { indexed: number };

/** A color a program set over the theme. */
export interface ColorOverride {
  slot: PaletteSlot;
  rgb: Rgb;
}

/** One part of a frame of a window's view (`DaemonMessage::Frame`). */
export interface Frame {
  /** The frame number; every part of one frame carries the same value. */
  seq: number;
  cols: number;
  rows: number;
  /** Blank the grid before applying `lines`; only a first part sets it. */
  reset: boolean;
  /** The last part of frame `seq`, the one acknowledged. */
  last: boolean;
  attrs: CellAttr[];
  lines: FrameLine[];
  cursor: CursorState;
  view: ViewState;
  /** Every color the program set over the theme. */
  overrides: ColorOverride[];
}

/** Where a window's link to the daemon stands (`WindowLinkState`, `events.rs`). */
export type WindowLinkState = 'connecting' | 'attached' | 'lost' | 'superseded';

/** Why a window's link was lost: a fixed code (`LinkLostReason`, `events.rs`). */
export type WindowLinkLostReason = 'reconnect_failed' | 'attach_failed';

/**
 * Payload of `session://window-link`: the only source of a window's connection
 * phase. A report whose `epoch` is not larger than the last one applied is stale.
 */
export type WindowLinkPayload = WindowScoped & { epoch: number } & (
    { state: 'lost'; reason: WindowLinkLostReason } | { state: Exclude<WindowLinkState, 'lost'> }
  );

/**
 * Payload of `session://daemon-connected`, and the reply of the
 * `get_daemon_connection` command: the control connection reached a daemon
 * start it had not announced, so the facts of that start are read again.
 */
export interface DaemonConnectedPayload {
  /** The start the daemon named; `null` from a daemon that names none. */
  status_boot: StatusBoot | null;
  /**
   * English text naming the consequence when this GUI started the daemon
   * with the weaker detachment, folded to one line; `null` for any other start.
   */
  spawn_warning: DisplayLine | null;
  /**
   * Whether the daemon answered this build's own wire revision. When it did
   * not, nothing but the revision probe is ever sent to it.
   */
  compatible: boolean;
}

/**
 * The confirmed window states (mirrors the Rust `WindowStatus` enum,
 * serialized as `snake_case`).
 */
export type WindowStatus =
  'running' | 'waiting_input' | 'waiting_approval' | 'interrupted' | 'idle' | 'exited' | 'unknown';

/**
 * Why `status` is `'unknown'` (mirrors the Rust `UnknownReason` enum,
 * serialized as `snake_case`).
 */
export type UnknownReason =
  | 'no_definition'
  | 'no_rule_matched'
  | 'screen_lost'
  | 'detector_stopped'
  | 'not_yet_judged'
  | 'declared_unknown';

const UNKNOWN_REASON_VALUES: ReadonlySet<string> = new Set<UnknownReason>([
  'no_definition',
  'no_rule_matched',
  'screen_lost',
  'detector_stopped',
  'not_yet_judged',
  'declared_unknown',
]);

/**
 * A window's status together with the reason it is `'unknown'`, as one value.
 *
 * The reason lives on the `'unknown'` arm alone, so no reader downstream can
 * hold a status that is not `'unknown'` next to a reason for it. That arm's
 * `reason` is `null`, rather than absent, when the core reported none.
 */
export type DetectedStatusView =
  | { status: Exclude<WindowStatus, 'unknown'> }
  | { status: 'unknown'; reason: UnknownReason | null };

/**
 * The daemon boot a status generation was counted in (mirrors the Rust
 * `StatusBoot`). Within one `origin`, `seq` grows with each daemon start, so
 * two observations of a window are ordered by `(boot, generation)`; two
 * different origins carry no order between them.
 */
export interface StatusBoot {
  /** The series of boots `seq` counts in. */
  origin: number;
  /** The daemon start this boot is within its `origin`. */
  seq: number;
}

/**
 * Where a task window's report stands (mirrors the Rust `ReportState`).
 * `unknown` stands for any value this build cannot tell, a revision 35 daemon's
 * mark included.
 */
export type ReportState = 'standing' | 'instruction' | 'no_reader' | 'unknown';

const KNOWN_REPORT_STATES: ReadonlySet<string> = new Set(['standing', 'instruction', 'no_reader']);

/**
 * A task window's report to its owner (mirrors the Rust `TaskReportMark`).
 * Ordered on its own key apart from the status pair: within one boot a larger
 * `seq` is newer, and for the same `seq` `state` only moves from `standing`
 * towards `instruction`.
 */
export interface TaskReportMark {
  /** Counts the window's reports within one daemon boot. */
  seq: number;
  /** Still waiting on a live owner, released by a new instruction, or left with no reader. */
  state: ReportState;
}

/**
 * What a window's CLI said about its status (mirrors the Rust `StatusDetail`):
 * what it asks the user, what it is doing, or that it said nothing. `text` is
 * the CLI's own words prepared for display. For one generation of the status a
 * larger `seq` is newer. `at_ms` is when what it tells began, in milliseconds
 * since the Unix epoch by the daemon's clock, omitted when the core has none
 * to report: one question can follow another while the status stays.
 * `wants_answer` is there when the CLI told that the window, waiting for
 * approval, waits for the answer to a question.
 */
export type StatusDetail = { seq: number; at_ms?: number; wants_answer?: true } & (
  { kind: 'none' } | { kind: 'asks' | 'does'; text: DisplayLine }
);

/** Payload of `session://status`. */
export interface StatusPayload {
  /** The window whose status changed (protocol v2). */
  window_id: string;
  /** The status the window moved to, with the reason it is `'unknown'`. */
  detected: DetectedStatusView;
  /**
   * The generation this observation was taken at, so a reader can tell an
   * observation older than the one it holds. Omitted from this object -- and
   * from the wire -- when the core has none to report
   * (`exactOptionalPropertyTypes`).
   */
  status_rev?: number;
  /**
   * The daemon boot `status_rev` was counted in. Omitted from this object --
   * and from the wire -- when the core names none.
   */
  status_boot?: StatusBoot;
  /** The window's report mark, omitted while the window has not reported this boot. */
  task_report?: TaskReportMark;
  /**
   * The exit code of a window reporting `'exited'`; `null` for any other
   * status, when the code could not be determined, or when the core sent none.
   */
  exit_code: number | null;
  /**
   * When the window entered its status, in milliseconds since the Unix epoch.
   * Omitted when the core has none to report.
   */
  status_at_ms?: number;
  /**
   * What the window's CLI said about the status. Omitted when the core does
   * not tell, which is not the same as a CLI that said nothing (`'none'`).
   */
  status_detail?: StatusDetail;
}

const WINDOW_STATUS_VALUES: ReadonlySet<string> = new Set<WindowStatus>([
  'running',
  'waiting_input',
  'waiting_approval',
  'interrupted',
  'idle',
  'exited',
  'unknown',
]);

/**
 * Who a pending approval request came from (mirrors the Rust
 * `ApprovalRequester`), split on `kind`: a window brings its identity, and any
 * other kind brings none, its `window_id` and `name` both `null`.
 */
export type ApprovalRequester = ApprovalWindowRequester | ApprovalOtherRequester;

/** A requester that is a window, as the daemon saw it when the request was submitted. */
export interface ApprovalWindowRequester {
  kind: 'window';
  /** The requesting window's id. */
  window_id: string;
  /** `window_id` prepared for display. */
  displayWindowId: DisplayLine;
  /** The requesting window's display name, prepared for display. */
  name: DisplayLine;
  /** The launch profile the window was opened from, prepared for display; `null` for one opened from a command. */
  profile: DisplayLine | null;
  /** The window's status when the request was submitted, not a live value. */
  status: WindowStatus;
  /** Present when that status was a wait for the answer to a question. */
  wants_answer?: true;
  /** The mark the daemon drew from the window's ID. */
  mark: WindowMark;
}

/** A requester that is not a window: an external client, or a kind this build does not know. */
export interface ApprovalOtherRequester {
  /** The requester kind the daemon reported, normalized fail-safe. */
  kind: Exclude<ApprovalRequesterKind, 'window'>;
  window_id: null;
  name: null;
}

/** The window a pending approval request would act on. */
export interface ApprovalTarget {
  /** The target window's id. */
  window_id: string;
  /** `window_id` prepared for display. */
  displayWindowId: DisplayLine;
  /** The target window's display name, prepared for display. */
  name: DisplayLine;
  /** The target's status when the request was submitted, not a live value. */
  status: WindowStatus;
  /** Present when that status was a wait for the answer to a question. */
  wants_answer?: true;
  /** The launch profile the window was opened from, prepared for display; `null` for one opened from a command. */
  profile: DisplayLine | null;
  /** The mark the daemon drew from the window's ID. */
  mark: WindowMark;
}

/**
 * One approval request awaiting a decision (mirrors the Rust
 * `ApprovalRequest`). The daemon owns the deadline and withdraws the request
 * when it passes; `remaining_ms` only says how far off that is.
 */
export interface ApprovalRequest {
  /** Identifies the request in a decision; unique within this daemon boot. */
  request_id: string;
  /** The gated operation's external name. */
  tool: string;
  /** `tool` for display. */
  displayTool: DisplayLine;
  /** Who asked. */
  requester: ApprovalRequester;
  /**
   * The window the operation would act on. Omitted from the wire -- and from
   * this object as an own property -- for a chat post, which is addressed to
   * the room rather than to one window, and for `open_window` and a
   * `send_handoff` that opens a window from a profile, whose window does not
   * exist yet (`exactOptionalPropertyTypes`).
   */
  target?: ApprovalTarget;
  /**
   * The message body, prepared for display with every hidden character
   * written out; `null` for the operations that carry none.
   */
  text: DisplayBlock | null;
  /**
   * What {@link text} says to a reader, in parts and prepared as it is; omitted when it is to be
   * read as it is.
   */
  passages?: readonly ApprovalPassage<DisplayBlock>[];
  /**
   * The chat room a post is addressed to. `Some` only for `send_chat` /
   * `broadcast_chat`; omitted from the wire -- and from this object as an own
   * property -- for every other tool (`exactOptionalPropertyTypes`), the same
   * discipline `target` follows.
   */
  room?: RoomRef;
  /**
   * How long the request still waited when the daemon handed it over; absent
   * from a daemon that does not say.
   */
  remaining_ms?: number;
}

/**
 * A room's identifier and the display name it resolved to when the value was
 * produced (mirrors the Rust `RoomRef`). Carried both by a pending approval
 * request and by a listed window, which is why it is one type.
 */
export interface RoomRef {
  /** The room's identifier. */
  room_id: string;
  /** The room's display name as of the moment the value was produced. */
  name: string;
}

/** Payload of `session://approval-requested`. */
export interface ApprovalRequestedPayload {
  /** The request awaiting a decision. */
  request: ApprovalRequest;
}

/** Payload of `session://approval-withdrawn`. */
export interface ApprovalWithdrawnPayload {
  /** The request that is no longer actionable. */
  request_id: string;
  /** Why the request ended, normalized fail-safe. */
  reason: WithdrawReason;
}

/** Payload of `session://approval-reset`: the pending queue, wholesale. */
export interface ApprovalResetPayload {
  /** Every request pending for this approver, oldest first. */
  requests: ApprovalRequest[];
}

/**
 * Outcome of the `decide_approval` command, a request this side made itself:
 * an unrecognized value is a contract violation, not a forward-compatible
 * fallback (unlike the fail-safe normalization above).
 */
export type DecideApprovalOutcome = 'decided' | 'not_pending' | 'unconfirmed';

/**
 * What the daemon does when a window name is already carried by a live
 * window (`yagura_protocol::OnNameTaken`): refuse the launch, or open under
 * `<name> <n>`.
 */
export type OnNameTaken = 'refuse' | 'number';

/**
 * Outcome of the `close_window` command. A window the daemon does not hold,
 * and a daemon out of reach, are outcomes rather than errors: the pane is
 * stale either way and the view has to be able to retire it.
 */
export type CloseOutcome = 'closed' | 'not_found' | 'unreachable';

/**
 * Outcome of the `sync_approvals` command: the pending list this side pulled,
 * or the daemon refusing it as an approver. Carrying the refusal as a value
 * is what lets a pull report a state whose event was emitted before the
 * subscription opened.
 */
export type ApprovalSyncOutcome =
  | {
      /** The pull registered (or confirmed) this connection as an approver. */
      status: 'registered';
      /** Every request pending for this approver, oldest first. */
      pending: ApprovalRequest[];
    }
  | {
      /** The daemon refused this connection as an approver. */
      status: 'refused';
    };

/**
 * Payload of `session://approval-registration-refused`. Fieldless: the
 * daemon's `auth_failed` refusal serializes to `{}` on the wire (a Rust unit
 * struct or `()` would serialize to `null` and fail {@link requireRecord}).
 */
export type ApprovalRegistrationRefusedPayload = Record<string, never>;

/** One participant of a chat room. Never the human user. */
export interface ChatParticipant {
  /** The participant window's id. */
  window_id: string;
  /** `window_id` for display beside the name. */
  displayWindowId: DisplayLine;
  /** The participant window's display name, as the daemon sent it. */
  name: string;
  /** `name` prepared for display by {@link sanitizeForDisplay}. */
  displayName: DisplayLine;
}

/** What kind of party posted a chat message. */
export type ChatMessageFromKind = 'window' | 'user' | 'external' | 'system';

const CHAT_FROM_KIND_VALUES: ReadonlySet<string> = new Set([
  'window',
  'user',
  'external',
  'system',
]);

/** How one chat message landed in one addressed window. */
export type ChatDeliveryState =
  | 'queued'
  | 'delivered'
  | 'undelivered_unknown'
  | 'undelivered_halted'
  | 'undelivered_exhausted'
  | 'undelivered_restart';

const CHAT_DELIVERY_STATE_VALUES: ReadonlySet<string> = new Set([
  'queued',
  'delivered',
  'undelivered_unknown',
  'undelivered_halted',
  'undelivered_exhausted',
  'undelivered_restart',
]);

/**
 * How one delivery ended, together with the reason the addressed window's
 * status was `'unknown'` when that is why it did not happen.
 *
 * `state` stays the top-level discriminant rather than moving into a nested
 * object, so every reader of `delivery.state` keeps reading it there.
 */
export type ChatDeliveryOutcome =
  | { state: Exclude<ChatDeliveryState, 'queued' | 'undelivered_unknown'> }
  | {
      state: 'queued';
      /**
       * When the post is handed over, read off the window as it is now. The
       * boundary always sets it, `null` when the daemon sent none; a value
       * built in-process may leave it off, which reads the same. Prepared for
       * display.
       */
      note?: DisplayLine | null;
    }
  | { state: 'undelivered_unknown'; reason: UnknownReason | null };

/** One delivery record of a chat message. */
export type ChatDeliveryInfo = {
  /** The addressed window. */
  window_id: string;
} & ChatDeliveryOutcome;

/** One message of a chat room. */
export interface ChatMessage {
  /** This message's sequence number within its room. */
  seq: number;
  /** When this message was posted, in Unix epoch milliseconds. */
  at_ms: number;
  /** What kind of party posted it. */
  from_kind: ChatMessageFromKind;
  /** The posting window's id, `null` for every non-window kind. */
  from_window_id: string | null;
  /** The poster's display name, as the daemon sent it. */
  from_name: string;
  /** `from_name` prepared for display by {@link sanitizeForDisplay}. */
  displayFromName: DisplayLine;
  /** The message body, prepared for display by {@link formatChatBody}. */
  body: DisplayBlock;
  /** Resolved window ids this message mentioned, plus `"user"` for `@user`. */
  mentions: string[];
  /** Whether this message was posted to every participant. */
  broadcast: boolean;
  /** One delivery record per addressed window. */
  deliveries: ChatDeliveryInfo[];
}

/** A room's current halt. */
export interface ChatHalt {
  /** Why the room halted. */
  reason: string;
  /** When the halt began, in Unix epoch milliseconds. */
  since_ms: number;
}

/** Result of posting one chat message. */
export interface ChatPosted {
  /** The room the message was posted to. */
  room_id: string;
  /** The message's sequence number within the room. */
  seq: number;
  /** The resolved window ids the message was addressed to. */
  targets: string[];
  /** Whether the post counts as addressed to (or from) the human user. */
  user: boolean;
  /**
   * The names that did not resolve to exactly one participant, each written as
   * the mention that addresses it and prepared for display.
   */
  unresolved: readonly DisplayLine[];
  /** Whether the room is halted as of this post. */
  halted: boolean;
}

/** One page of a room's message history. */
export interface ChatMessages {
  /** The room read from. */
  room_id: string;
  /** The messages found, ascending by `seq`. */
  messages: ChatMessage[];
  /** The cursor to pass as `after_seq` on the next read. */
  next_after_seq: number;
  /** The room's current halt, `null` when it is not halted. */
  halted: ChatHalt | null;
  /** Whether the room currently needs a human's attention. */
  needs_user: boolean;
  /** The room's current participants. */
  roster: ChatParticipant[];
}

/**
 * One row of the `list_chat_rooms` result (mirrors the Rust `ChatRoomInfo`).
 *
 * `halted` and `has_open_windows` are optional only so
 * `applyChatChangedToRooms` (`chat-store.ts`) can build a minimal placeholder
 * row without them; `narrowChatRooms` always sets both keys
 * (`exactOptionalPropertyTypes`).
 */
export interface ChatRoomInfo {
  /** The room's identifier. */
  room_id: string;
  /** The room's display name (the last path segment), as the daemon sent it. */
  name: string;
  /**
   * `name` with its hidden characters written out visibly, for rendering;
   * `null` for a room a push named before any list did.
   */
  displayName: DisplayLine | null;
  /** How many of the daemon's current participants belong to this room. */
  participant_count: number;
  /** Whether the room currently needs a human's attention. */
  needs_user: boolean;
  /** The room's current halt, `null` when it is not halted. */
  halted?: ChatHalt | null;
  /** When this room was last posted to, `null` when nothing has been posted yet. */
  last_at_ms: number | null;
  /** Whether a window that has not exited belongs to this room; such a room cannot be deleted. */
  has_open_windows?: boolean;
}

/** Payload of `session://chat-history-cleared`: a room was cleared or deleted. */
export interface ChatHistoryCleared {
  /** The room whose history is gone. */
  room_id: string;
}

/** Payload of `session://chat-changed`. */
export interface ChatChanged {
  /** The room whose state changed. */
  room_id: string;
  /** The sequence number of the message that triggered the change. */
  seq: number;
  /** The room's `needs_user` state at the moment of the push. */
  needs_user: boolean;
}

/**
 * One entry of the `list_windows` result (mirrors the Rust `WindowInfo`).
 *
 * `vendor` is a data value, never a type variant: the WebView must stay
 * vendor-neutral.
 */
export interface WindowInfo {
  /** Opaque window id assigned by the daemon; valid for its process lifetime. */
  window_id: string;
  /** Display name of the window. */
  name: string;
  /** Vendor identifier, `null` when the window is not attributed to one. */
  vendor: string | null;
  /** Absolute working directory of the child process. */
  cwd: string;
  /**
   * Status of the child process at the time the list was taken, with the
   * reason it is `'unknown'`.
   */
  detected: DetectedStatusView;
  /** Exit code once the child has exited, `null` while it is still running. */
  exit_code: number | null;
  /** The mark the daemon drew from `window_id`. */
  mark: WindowMark;
  /**
   * The window's presentation layout, as the opaque JSON string the GUI last
   * reported. Omitted from the wire -- and from this object as an own property
   * -- when the core has none to report, rather than sent as `null`
   * (`exactOptionalPropertyTypes`).
   */
  layout_json?: string;
  /**
   * The room the window belongs to. Omitted from the wire -- and from this
   * object as an own property -- when the core has none to report
   * (`exactOptionalPropertyTypes`), the same discipline `layout_json` follows.
   */
  room?: RoomRef;
  /**
   * English reason text carried alongside the pair's reason when the window's
   * detection definition failed to load. It describes the definition rather
   * than the status, so it stays a field of its own instead of joining the
   * pair. Omitted from this object -- and from the wire -- when the core has
   * nothing to report (`exactOptionalPropertyTypes`).
   */
  detection_warning?: string;
  /**
   * The generation the reported pair was taken at, under the same discipline
   * {@link StatusPayload.status_rev} follows.
   */
  status_rev?: number;
  /** The daemon boot `status_rev` was counted in, as {@link StatusPayload.status_boot}. */
  status_boot?: StatusBoot;
  /**
   * Whether the window's child is currently connected to the daemon over
   * MCP. Omitted from the wire -- and from this object as an own property --
   * when the core has nothing to report (`exactOptionalPropertyTypes`), the
   * same discipline `layout_json` follows. Carried only by the window list,
   * never by {@link StatusPayload}: the status push has no route for it.
   */
  mcp_connected?: boolean;
  /**
   * Whether the window's CLI is expected to report its turns but none has
   * arrived while the screen showed one running. Same discipline as
   * `mcp_connected`.
   */
  status_reports_missing?: boolean;
  /**
   * Whether the daemon knows where the window's CLI keeps the transcript of
   * its conversation; the place itself never reaches the GUI here. Same
   * discipline as `mcp_connected`.
   */
  transcript_known?: boolean;
  /**
   * Whether the window's CLI is one that tells where its transcript is, so an
   * unknown place may still become known. Same discipline as `mcp_connected`.
   */
  transcript_expected?: boolean;
  /**
   * The window this one was opened to go on with the work of. Absent for any
   * other window.
   */
  continues?: Continuation;
  /**
   * How many messages wait in the window's inbox to be read. Same discipline
   * as `mcp_connected`; a reader treats an absent count as nothing waiting.
   */
  queued_count?: number;
  /** The window's report mark, as {@link StatusPayload.task_report}. */
  task_report?: TaskReportMark;
  /** When the window entered its status, as {@link StatusPayload.status_at_ms}. */
  status_at_ms?: number;
  /** What the window's CLI said, as {@link StatusPayload.status_detail}. */
  status_detail?: StatusDetail;
}

/** What a window opened to go on with another's work says of it. */
export interface Continuation {
  /** The window whose work goes on; it may be closed by now. */
  window_id: string;
  /** Its name when this window was opened. */
  name: string;
  /** Whether a hook of this window's CLI has reported that it started on its first request. */
  started: boolean;
}

const DAEMON_RECOVERY_STATUS_VALUES: ReadonlySet<string> = new Set<DaemonRecoveryStatus>([
  'idle',
  'retrying',
  'exhausted',
]);

const CLIENT_CONFIG_FAILURE_VALUES: ReadonlySet<string> = new Set<ClientConfigFailure>([
  'not_found',
  'read_failed',
  'invalid_toml',
  'too_large',
]);

const STARTUP_ENV_FAILURE_VALUES: ReadonlySet<string> = new Set<StartupEnvFailure>([
  'invalid_instance_id',
  'store_override_with_named_instance',
  'unsupported_kernel',
]);

/** Payload of `session://daemon-recovery`. */
export interface DaemonRecoveryPayload {
  /** The status recovery has moved to. */
  status: DaemonRecoveryStatus;
  /** The generation of this change, which orders it against every other. */
  rev: number;
}

/**
 * Return value of the `get_recovery_status` command: what the WebView reads
 * when it initializes, so a change published before it subscribed is not
 * lost. The settings failure travels by this route only.
 */
export interface RecoveryStatusReport {
  /** The status as of the last tick. */
  status: DaemonRecoveryStatus;
  /** The generation of that status. */
  rev: number;
  /** Why the client settings could not be loaded, `null` when they were. */
  config_failure: ClientConfigFailure | null;
  /**
   * Why start-up could not resolve which instance this process belongs to,
   * `null` when it could.
   */
  startup_env_failure: StartupEnvFailure | null;
}

/**
 * Payload of `session://daemon-compatibility`, and the reply of the
 * `get_daemon_compatibility` command.
 */
export interface DaemonCompatibilityPayload {
  /** Whether the control connection is open to a daemon of another wire revision. */
  incompatible: boolean;
  /** The generation of this change, which orders it against every other. */
  rev: number;
}

/** What keeps the daemon from opening windows, as `get_daemon_health` names it. */
export type DaemonProblemKind = 'windows_unavailable';

/** One problem the daemon reports about itself. */
export interface DaemonProblem {
  kind: DaemonProblemKind;
  /** The daemon's own description of the cause, cleaned for display. */
  detail: string;
}

/**
 * Why a command that reaches the daemon failed, in a shape a caller can branch
 * on without reading the English sentence.
 *
 * The daemon's own rejection, a refusal the core's Rust layer raised on its
 * own, and the wire-revision gate's refusal are tagged objects. Everything
 * else carries text alone: a refusal Tauri raised before the command ran
 * arrives as a bare string, and a failure of the invoke bridge itself arrives
 * as an `Error`. Every shape carries `text`, the one sentence the failure is
 * told by, so wording is decided by the core alone.
 */
export type CommandFailure =
  | {
      /** The daemon answered the request with an error frame. */
      kind: 'rejected';
      /** The `error.code` the daemon reported. */
      code: string;
      /** The daemon's own English reason, empty when it gave none. */
      message: string;
      /** The argument the rejection points at, `null` when it names none. */
      rejectedArgument: string | null;
      /** The sentence the failure is told by. */
      text: string;
    }
  | {
      /** The core's Rust layer refused the request or could not carry it out. */
      kind: 'local';
      /** The argument the refusal points at, absent when it names none. */
      rejectedArgument?: string;
      /** The sentence the failure is told by. */
      text: string;
    }
  | {
      /**
       * The connected daemon speaks another wire revision than this build, so
       * the core's Rust layer did not send the request.
       */
      kind: 'unsupported';
      /** The wire tag of the request that was refused; never for display. */
      requestType: string;
      /** The sentence the failure is told by. */
      text: string;
    }
  | {
      /** No daemon was running and none could be brought up, so the request was never sent. */
      kind: 'daemon_unavailable';
      /** What stood in the way. */
      reason: DaemonUnavailableReason;
      /** The sentence the failure is told by. */
      text: string;
    }
  | {
      /** No structure stands behind the failure: only text was reported. */
      kind: 'bare';
      /** The text the failure was reported with. */
      text: string;
    };

/** Raised when a value from the core does not match the boundary contract. */
export class BoundaryError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'BoundaryError';
  }
}

/**
 * Raised when a command that reaches the daemon fails, carrying the failure
 * in a shape the callers branch on. The `Error` message is the failure's own
 * sentence, so a caller that only reads `message` shows the core's wording.
 */
export class CommandFailureError extends Error {
  /** Why the command failed. */
  readonly failure: CommandFailure;

  constructor(failure: CommandFailure) {
    super(failure.text);
    this.name = 'CommandFailureError';
    this.failure = failure;
  }
}

/**
 * Validates a `session://exit` payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowExitPayload(value: unknown): ExitPayload {
  const context = SESSION_EVENT.exit;
  const record = requireRecord(value, context);
  return {
    exit_code: requireIntegerOrNull(record, 'exit_code', context),
    window_id: requireString(record, 'window_id', context),
  };
}

/**
 * Reads a field the record must own: an integer, or `null` for a value the
 * core could not determine.
 *
 * @throws {BoundaryError} when the record owns no such field, or owns one
 * that is neither an integer nor `null`.
 */
function requireIntegerOrNull(
  record: UntrustedRecord,
  key: string,
  context: string
): number | null {
  return readOwnField(record, key) === null ? null : requireInteger(record, key, context);
}

/**
 * Validates one frame part as `next_frames` returns it: the daemon's frame
 * fields without the message's `type` tag. Fields serde leaves out when empty
 * take their empty value. What only the whole grid can judge (an attribute
 * index past `attrs`, wide indices, a row wider than the grid) is left to the
 * applier.
 *
 * @throws {BoundaryError} when the value does not match the contract.
 */
export function narrowFrame(value: unknown): Frame {
  const context = 'next_frames.frame';
  const record = requireRecord(value, context);
  const seq = requireNonNegativeInteger(record, 'seq', context);
  const cols = requireNonNegativeInteger(record, 'cols', context);
  const rows = requireNonNegativeInteger(record, 'rows', context);
  if (!isValidSize({ cols, rows })) {
    throw new BoundaryError(`${context}: ${cols}x${rows} is not a window size`);
  }
  const reset = requireBoolean(record, 'reset', context);
  const last = requireBoolean(record, 'last', context);
  const attrs = requireArray(readOwnField(record, 'attrs'), `${context}.attrs`).map((entry, i) =>
    narrowCellAttr(entry, `${context}.attrs[${i}]`)
  );
  const lines = requireArray(readOwnField(record, 'lines'), `${context}.lines`).map((entry, i) =>
    narrowFrameLine(entry, rows, `${context}.lines[${i}]`)
  );
  const cursor = narrowCursor(readOwnField(record, 'cursor'), cols, rows, `${context}.cursor`);
  const view = narrowViewState(readOwnField(record, 'view'), `${context}.view`);
  const rawOverrides = readOwnField(record, 'overrides');
  const overrides =
    rawOverrides === undefined
      ? []
      : requireArray(rawOverrides, `${context}.overrides`).map((entry, i) =>
          narrowColorOverride(entry, `${context}.overrides[${i}]`)
        );
  return { seq, cols, rows, reset, last, attrs, lines, cursor, view, overrides };
}

/**
 * Validates the result of the `copy_window_selection` command: the selected
 * text, or `null` when nothing is selected.
 *
 * @throws {BoundaryError} when the result is neither a string nor `null`.
 */
export function narrowSelectionText(value: unknown): string | null {
  if (value === null || typeof value === 'string') {
    return value;
  }
  throw new BoundaryError('copy_window_selection: expected a string or null');
}

const CELL_FLAG_VALUES: ReadonlySet<string> = new Set<CellFlag>([
  'bold',
  'dim',
  'italic',
  'underline',
  'strikeout',
  'inverse',
  'hidden',
  'selected',
]);

const CURSOR_SHAPE_VALUES: ReadonlySet<string> = new Set<CursorShape>([
  'block',
  'underline',
  'bar',
  'hollow_block',
]);

const NAMED_SLOT_VALUES: ReadonlySet<string> = new Set(['foreground', 'background', 'cursor']);

const MAX_COLOR_COMPONENT = 255;

function narrowCellAttr(value: unknown, context: string): CellAttr {
  const record = requireRecord(value, context);
  const rawFlags = readOwnField(record, 'flags');
  const flags =
    rawFlags === undefined
      ? []
      : requireStringList(rawFlags, `${context}.flags`).map((flag) => {
          if (!CELL_FLAG_VALUES.has(flag)) {
            throw new BoundaryError(`${context}.flags: unrecognized flag "${flag}"`);
          }
          return flag as CellFlag;
        });
  return {
    fg: narrowOptionalCellColor(readOwnField(record, 'fg'), `${context}.fg`),
    bg: narrowOptionalCellColor(readOwnField(record, 'bg'), `${context}.bg`),
    flags,
  };
}

function narrowOptionalCellColor(value: unknown, context: string): CellColor {
  if (value === undefined || value === 'default') {
    return 'default';
  }
  const record = requireRecord(value, context);
  if (readOwnField(record, 'indexed') !== undefined) {
    return { indexed: requireColorComponent(record, 'indexed', context) };
  }
  return { rgb: narrowRgb(readOwnField(record, 'rgb'), `${context}.rgb`) };
}

function narrowRgb(value: unknown, context: string): Rgb {
  const parts = requireArray(value, context);
  if (parts.length !== 3) {
    throw new BoundaryError(`${context}: expected three components`);
  }
  const [red, green, blue] = parts.map((part) => {
    if (typeof part !== 'number' || !Number.isInteger(part) || part < 0) {
      throw new BoundaryError(`${context}: expected a color component`);
    }
    if (part > MAX_COLOR_COMPONENT) {
      throw new BoundaryError(`${context}: ${part} is past ${MAX_COLOR_COMPONENT}`);
    }
    return part;
  });
  return [red ?? 0, green ?? 0, blue ?? 0];
}

function requireColorComponent(record: UntrustedRecord, key: string, context: string): number {
  const value = requireNonNegativeInteger(record, key, context);
  if (value > MAX_COLOR_COMPONENT) {
    throw new BoundaryError(`${context}.${key}: ${value} is past ${MAX_COLOR_COMPONENT}`);
  }
  return value;
}

function narrowFrameLine(value: unknown, rows: number, context: string): FrameLine {
  const record = requireRecord(value, context);
  const row = requireNonNegativeInteger(record, 'row', context);
  if (row >= rows) {
    throw new BoundaryError(`${context}.row: ${row} is outside ${rows} rows`);
  }
  const rawWrapped = readOwnField(record, 'wrapped');
  const wrapped = rawWrapped === undefined ? false : requireBoolean(record, 'wrapped', context);
  const runs = requireArray(readOwnField(record, 'runs'), `${context}.runs`).map((entry, i) =>
    narrowFrameRun(entry, `${context}.runs[${i}]`)
  );
  return { row, wrapped, runs };
}

function narrowFrameRun(value: unknown, context: string): FrameRun {
  const record = requireRecord(value, context);
  const rawWide = readOwnField(record, 'wide');
  const wide =
    rawWide === undefined
      ? []
      : requireArray(rawWide, `${context}.wide`).map((index) => {
          if (typeof index !== 'number' || !Number.isInteger(index) || index < 0) {
            throw new BoundaryError(`${context}.wide: expected non-negative integers`);
          }
          return index;
        });
  return {
    attr: requireNonNegativeInteger(record, 'attr', context),
    cells: requireStringArray(record, 'cells', context),
    wide,
  };
}

function narrowCursor(value: unknown, cols: number, rows: number, context: string): CursorState {
  const record = requireRecord(value, context);
  const row = requireNonNegativeInteger(record, 'row', context);
  const col = requireNonNegativeInteger(record, 'col', context);
  if (row >= rows || col > cols) {
    throw new BoundaryError(`${context}: (${row}, ${col}) is outside ${cols}x${rows}`);
  }
  const shape = requireString(record, 'shape', context);
  if (!CURSOR_SHAPE_VALUES.has(shape)) {
    throw new BoundaryError(`${context}.shape: unrecognized shape "${shape}"`);
  }
  return {
    row,
    col,
    visible: requireBoolean(record, 'visible', context),
    shape: shape as CursorShape,
  };
}

function narrowViewState(value: unknown, context: string): ViewState {
  const record = requireRecord(value, context);
  return {
    display_offset: requireNonNegativeInteger(record, 'display_offset', context),
    history_rows: requireNonNegativeInteger(record, 'history_rows', context),
    mouse_reporting: requireBoolean(record, 'mouse_reporting', context),
    alt_screen: requireBoolean(record, 'alt_screen', context),
  };
}

function narrowColorOverride(value: unknown, context: string): ColorOverride {
  const record = requireRecord(value, context);
  return {
    slot: narrowPaletteSlot(readOwnField(record, 'slot'), `${context}.slot`),
    rgb: narrowRgb(readOwnField(record, 'rgb'), `${context}.rgb`),
  };
}

function narrowPaletteSlot(value: unknown, context: string): PaletteSlot {
  if (typeof value === 'string') {
    if (!NAMED_SLOT_VALUES.has(value)) {
      throw new BoundaryError(`${context}: unrecognized slot "${value}"`);
    }
    return value as PaletteSlot;
  }
  const record = requireRecord(value, context);
  return { indexed: requireColorComponent(record, 'indexed', context) };
}

const WINDOW_LINK_STATES: ReadonlySet<string> = new Set<WindowLinkState>([
  'connecting',
  'attached',
  'lost',
  'superseded',
]);

const WINDOW_LINK_LOST_REASONS: ReadonlySet<string> = new Set<WindowLinkLostReason>([
  'reconnect_failed',
  'attach_failed',
]);

/**
 * Validates a `session://window-link` payload: a known state, a `reason` that
 * is one of the fixed codes on `lost` and absent otherwise, and an `epoch` that
 * is a safe non-negative integer.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowWindowLinkPayload(value: unknown): WindowLinkPayload {
  const context = SESSION_EVENT.windowLink;
  const record = requireRecord(value, context);
  const window_id = requireString(record, 'window_id', context);
  const state = requireString(record, 'state', context);
  if (!WINDOW_LINK_STATES.has(state)) {
    throw new BoundaryError(`${context}.state: unrecognized state "${state}"`);
  }
  const epoch = requireNonNegativeInteger(record, 'epoch', context);
  if (!Number.isSafeInteger(epoch)) {
    throw new BoundaryError(`${context}.epoch: expected a safe integer`);
  }
  if (state !== 'lost') {
    if (ownsField(record, 'reason')) {
      throw new BoundaryError(`${context}.reason: only a lost link carries a reason`);
    }
    return { window_id, state: state as Exclude<WindowLinkState, 'lost'>, epoch };
  }
  const reason = requireString(record, 'reason', context);
  if (!WINDOW_LINK_LOST_REASONS.has(reason)) {
    throw new BoundaryError(`${context}.reason: unrecognized reason "${reason}"`);
  }
  return { window_id, state, reason: reason as WindowLinkLostReason, epoch };
}

/**
 * Validates a `session://daemon-connected` payload or a non-null
 * `get_daemon_connection` reply. A missing optional key reads as `null`, and
 * a negative boot part drops the boot alone: the reader only reads the
 * start's facts again, so the warning is never lost to a boot it cannot keep.
 * `compatible` is required: whether the daemon can be used is never guessed.
 *
 * @throws {BoundaryError} when the payload is not a record, the boot is
 * malformed other than by a negative part, the warning is not a string, or
 * `compatible` is missing or not a boolean.
 */
export function narrowDaemonConnectedPayload(value: unknown): DaemonConnectedPayload {
  const context = SESSION_EVENT.daemonConnected;
  const record = requireRecord(value, context);
  const statusBoot = readOptionalStatusBoot(record, context, 'drop');
  const warning = readOptionalPrepared(record, 'spawn_warning', context, foldExternalText);
  return {
    status_boot: statusBoot,
    spawn_warning: warning,
    compatible: requireBoolean(record, 'compatible', context),
  };
}

/**
 * Validates a `session://status` payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowStatusPayload(value: unknown): StatusPayload {
  const context = SESSION_EVENT.status;
  const record = requireRecord(value, context);
  const base: StatusPayload = {
    window_id: requireString(record, 'window_id', context),
    detected: readDetectedStatus(record, context, 'refuse'),
    exit_code: readOptionalInteger(record, 'exit_code', context),
  };
  const status_rev = readOptionalGeneration(record, 'status_rev', context, 'refuse');
  const withRev = status_rev === null ? base : { ...base, status_rev };
  const status_boot = readOptionalStatusBoot(record, context, 'refuse');
  const withBoot = status_boot === null ? withRev : { ...withRev, status_boot };
  const task_report = readOptionalTaskReport(record, context, 'refuse');
  const withReport = task_report === null ? withBoot : { ...withBoot, task_report };
  return { ...withReport, ...readStatusFacts(record, context, 'refuse') };
}

/**
 * Validates a `session://daemon-recovery` payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowDaemonRecoveryPayload(value: unknown): DaemonRecoveryPayload {
  const context = SESSION_EVENT.daemonRecovery;
  const record = requireRecord(value, context);
  return {
    status: requireDaemonRecoveryStatus(record, 'status', context),
    rev: requireNonNegativeInteger(record, 'rev', context),
  };
}

/**
 * Validates a `session://daemon-compatibility` payload or a
 * `get_daemon_compatibility` reply. Neither field is guessed: whether the
 * daemon can be used is never assumed from a partial payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowDaemonCompatibilityPayload(value: unknown): DaemonCompatibilityPayload {
  const context = SESSION_EVENT.daemonCompatibility;
  const record = requireRecord(value, context);
  return {
    incompatible: requireBoolean(record, 'incompatible', context),
    rev: requireNonNegativeInteger(record, 'rev', context),
  };
}

/**
 * Validates a `get_recovery_status` result.
 *
 * @throws {BoundaryError} when the result does not match the contract.
 */
export function narrowRecoveryStatusReport(value: unknown): RecoveryStatusReport {
  const context = 'get_recovery_status';
  const record = requireRecord(value, context);
  return {
    status: requireDaemonRecoveryStatus(record, 'status', context),
    rev: requireNonNegativeInteger(record, 'rev', context),
    config_failure: readOptionalClientConfigFailure(record, 'config_failure', context),
    startup_env_failure: readOptionalStartupEnvFailure(record, 'startup_env_failure', context),
  };
}

const DAEMON_PROBLEM_KINDS: ReadonlySet<string> = new Set<DaemonProblemKind>([
  'windows_unavailable',
]);

/**
 * Validates a `get_daemon_health` result. A problem of a kind this build does
 * not know is dropped rather than failing the reply: a newer daemon may name
 * more, and showing nothing for one is better than hiding the others.
 *
 * @throws {BoundaryError} when the result is not `{ problems: [...] }` or a
 * problem is not an object with a string `kind` and `detail`.
 */
export function narrowDaemonHealth(value: unknown): DaemonProblem[] {
  const context = 'get_daemon_health';
  const record = requireRecord(value, context);
  const problems: DaemonProblem[] = [];
  for (const raw of requireArray(readOwnField(record, 'problems'), `${context}.problems`)) {
    const entry = requireRecord(raw, `${context}.problems`);
    const kind = requireString(entry, 'kind', `${context}.problems`);
    const detail = requireString(entry, 'detail', `${context}.problems`);
    if (DAEMON_PROBLEM_KINDS.has(kind)) {
      problems.push({ kind: kind as DaemonProblemKind, detail: sanitizeForDisplay(detail) });
    }
  }
  return problems;
}

/**
 * Validates a `session://approval-requested` payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowApprovalRequestedPayload(value: unknown): ApprovalRequestedPayload {
  const context = SESSION_EVENT.approvalRequested;
  const record = requireRecord(value, context);
  return { request: narrowApprovalRequest(readOwnField(record, 'request'), `${context}.request`) };
}

/**
 * Validates a `session://approval-withdrawn` payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowApprovalWithdrawnPayload(value: unknown): ApprovalWithdrawnPayload {
  const context = SESSION_EVENT.approvalWithdrawn;
  const record = requireRecord(value, context);
  return {
    request_id: requireString(record, 'request_id', context),
    reason: normalizeWithdrawReason(requireString(record, 'reason', context)),
  };
}

/**
 * Validates the `decide_approval` command's own return value.
 *
 * @throws {BoundaryError} when the value is not a recognized outcome.
 */
export function narrowDecideApprovalOutcome(value: unknown): DecideApprovalOutcome {
  if (value === 'decided' || value === 'not_pending' || value === 'unconfirmed') {
    return value;
  }
  throw new BoundaryError(`decide_approval: unrecognized outcome (${JSON.stringify(value)})`);
}

/**
 * Validates the `close_window` command's own return value.
 *
 * @throws {BoundaryError} when the value is not a recognized outcome.
 */
export function narrowCloseOutcome(value: unknown): CloseOutcome {
  if (value === 'closed' || value === 'not_found' || value === 'unreachable') {
    return value;
  }
  throw new BoundaryError(`close_window: unrecognized outcome (${JSON.stringify(value)})`);
}

/**
 * Validates a `session://approval-registration-refused` payload.
 *
 * @throws {BoundaryError} when the payload is not an object.
 */
export function narrowApprovalRegistrationRefusedPayload(
  value: unknown
): ApprovalRegistrationRefusedPayload {
  requireRecord(value, SESSION_EVENT.approvalRegistrationRefused);
  return {};
}

/**
 * Validates a `session://approval-reset` payload, whose `requests` replace the
 * queue wholesale.
 *
 * @throws {BoundaryError} when the payload, or any request in it, does not
 * match the contract.
 */
export function narrowApprovalResetPayload(value: unknown): ApprovalResetPayload {
  const context = SESSION_EVENT.approvalReset;
  const record = requireRecord(value, context);
  return {
    requests: narrowApprovalRequestList(readOwnField(record, 'requests'), `${context}.requests`),
  };
}

/**
 * Validates a pending list, whichever route it arrived by: the reset event
 * and the `sync_approvals` command carry the same array, so they validate it
 * the same way.
 *
 * @throws {BoundaryError} when the value is not an array, or an entry does
 * not match the contract.
 */
export function narrowApprovalRequestList(value: unknown, context: string): ApprovalRequest[] {
  if (!Array.isArray(value)) {
    throw new BoundaryError(`${context}: expected an array`);
  }
  return (value as unknown[]).map((entry) => narrowApprovalRequest(entry, context));
}

/**
 * Validates the `sync_approvals` command's own return value, a union
 * discriminated by `status`. Like {@link narrowDecideApprovalOutcome} this is
 * a reply to a request this side made, so an unrecognized status is a
 * contract violation rather than a fail-safe fallback.
 *
 * @throws {BoundaryError} when the value does not match the contract.
 */
export function narrowApprovalSyncOutcome(value: unknown): ApprovalSyncOutcome {
  const context = 'sync_approvals';
  const record = requireRecord(value, context);
  const status = requireString(record, 'status', context);
  if (status === 'registered') {
    return {
      status,
      pending: narrowApprovalRequestList(readOwnField(record, 'pending'), `${context}.pending`),
    };
  }
  if (status === 'refused') {
    return { status };
  }
  throw new BoundaryError(`${context}: unrecognized status (${JSON.stringify(status)})`);
}

/**
 * Validates one pending approval request.
 *
 * @throws {BoundaryError} when the value does not match the contract.
 */
export function narrowApprovalRequest(
  value: unknown,
  context = 'approval_request'
): ApprovalRequest {
  const record = requireRecord(value, context);
  const request_id = requireString(record, 'request_id', context);
  const tool = requireString(record, 'tool', context);
  const requester = narrowApprovalRequester(
    readOwnField(record, 'requester'),
    `${context}.requester`
  );
  const rawTarget = readOwnField(record, 'target');
  const target =
    rawTarget === null || rawTarget === undefined
      ? null
      : narrowApprovalTarget(rawTarget, `${context}.target`);
  const rawRoom = readOwnField(record, 'room');
  const room =
    rawRoom === null || rawRoom === undefined ? null : narrowRoomRef(rawRoom, `${context}.room`);
  // An approver must see everything that will run, so the body's hidden characters are written out.
  const text = readOptionalPrepared(record, 'text', context, formatApprovalBody);
  const rawText = readOwnField(record, 'text');
  const passages = typeof rawText === 'string' ? readApprovalPassages(tool, rawText) : null;
  const remaining_ms = optionalNonNegativeInteger(record, 'remaining_ms', context);
  return {
    request_id,
    tool,
    displayTool: sanitizeForDisplay(tool),
    requester,
    ...(target === null ? {} : { target }),
    text,
    ...(passages === null
      ? {}
      : {
          passages: passages.map(({ kind, text: raw }) => ({
            kind,
            text: formatApprovalBody(raw),
          })),
        }),
    ...(room === null ? {} : { room }),
    ...(remaining_ms === null ? {} : { remaining_ms }),
  };
}

/**
 * Validates a room reference: the room a pending request is addressed to, and
 * the room a listed window belongs to, are read the same way.
 *
 * Both fields are refused when empty, here rather than in {@link requireString}:
 * an empty id matches no room and an empty name renders as a heading with
 * nothing in it, so neither is a value the view can act on.
 *
 * @throws {BoundaryError} when the value does not match the contract.
 */
function narrowRoomRef(value: unknown, context: string): RoomRef {
  const record = requireRecord(value, context);
  const roomRef: RoomRef = {
    room_id: requireString(record, 'room_id', context),
    name: requireString(record, 'name', context),
  };
  for (const key of ['room_id', 'name'] as const) {
    if (roomRef[key] === '') {
      throw new BoundaryError(`${context}.${key}: expected a non-empty string`);
    }
  }
  return roomRef;
}

/**
 * Validates the requester of a pending request. A `"window"` requester must
 * carry its id, name, status and mark; every other kind is read as carrying
 * none, so a kind the daemon adds later cannot smuggle in an identity this
 * side would then display as a window's.
 *
 * @throws {BoundaryError} when the value does not match the contract.
 */
function narrowApprovalRequester(value: unknown, context: string): ApprovalRequester {
  const record = requireRecord(value, context);
  const kind = normalizeRequesterKind(requireString(record, 'kind', context));
  if (kind !== 'window') {
    return { kind, window_id: null, name: null };
  }
  const windowId = requireString(record, 'window_id', context);
  return {
    kind,
    window_id: windowId,
    displayWindowId: sanitizeForDisplay(windowId),
    name: sanitizeForDisplay(requireString(record, 'name', context)),
    profile: readOptionalPrepared(record, 'profile', context, sanitizeForDisplay),
    status: requireWindowStatus(record, 'status', context),
    ...readWantsAnswer(record),
    mark: requireWindowMark(record, context),
  };
}

/**
 * The `wants_answer` beside a status, left out unless it is `true`: it only
 * chooses a word, so a value this build cannot read keeps the usual one.
 */
function readWantsAnswer(record: UntrustedRecord): { wants_answer?: true } {
  return readOwnField(record, 'wants_answer') === true ? { wants_answer: true } : {};
}

/** Normalizes an unrecognized wire `kind` to `'unknown'` (fail-safe). */
function normalizeRequesterKind(kind: string): ApprovalRequesterKind {
  return kind === 'window' || kind === 'external' ? kind : 'unknown';
}

/** Normalizes an unrecognized wire `reason` to `'unknown'` (fail-safe). */
function normalizeWithdrawReason(reason: string): WithdrawReason {
  return reason === 'resolved' || reason === 'timeout' || reason === 'requester_disconnected'
    ? reason
    : 'unknown';
}

/**
 * Validates the target window of a pending request.
 *
 * @throws {BoundaryError} when the value does not match the contract.
 */
function narrowApprovalTarget(value: unknown, context: string): ApprovalTarget {
  const record = requireRecord(value, context);
  const windowId = requireString(record, 'window_id', context);
  return {
    window_id: windowId,
    displayWindowId: sanitizeForDisplay(windowId),
    name: sanitizeForDisplay(requireString(record, 'name', context)),
    status: requireWindowStatus(record, 'status', context),
    ...readWantsAnswer(record),
    profile: readOptionalPrepared(record, 'profile', context, sanitizeForDisplay),
    mark: requireWindowMark(record, context),
  };
}

/** How many cells of a mark are free to fill: the left three columns of five rows. */
const WINDOW_MARK_CELL_BITS = 15;

/** How many hue steps a mark's colour is drawn from. */
const WINDOW_MARK_HUE_STEPS = 12;

/**
 * Reads the mark the daemon drew from a window's ID. A daemon of this
 * revision always sends one, so a missing or out-of-range mark is its defect
 * rather than a value to fill in.
 *
 * @throws {BoundaryError} when the mark is missing, or a part is not an
 * integer in its range.
 */
function requireWindowMark(record: UntrustedRecord, context: string): WindowMark {
  const path = `${context}.mark`;
  const mark = requireRecord(readOwnField(record, 'mark'), path);
  const cells = requireNonNegativeInteger(mark, 'cells', path);
  const hue = requireNonNegativeInteger(mark, 'hue', path);
  if (cells >= 2 ** WINDOW_MARK_CELL_BITS) {
    throw new BoundaryError(`${path}.cells: expected fewer than ${WINDOW_MARK_CELL_BITS} bits`);
  }
  if (hue >= WINDOW_MARK_HUE_STEPS) {
    throw new BoundaryError(`${path}.hue: expected fewer than ${WINDOW_MARK_HUE_STEPS} steps`);
  }
  return { cells, hue };
}

/**
 * Validates the reply to `send_chat` and `broadcast_chat`, which answer with
 * the same shape.
 *
 * @throws {BoundaryError} when the reply does not match the contract.
 */
export function narrowChatPosted(value: unknown): ChatPosted {
  const context = 'chat_posted';
  const record = requireRecord(value, context);
  return {
    room_id: requireString(record, 'room_id', context),
    seq: requireInteger(record, 'seq', context),
    targets: requireStringArray(record, 'targets', context),
    user: requireBoolean(record, 'user', context),
    // Bare or quoted is decided on the name the daemon parses, not on its written-out form.
    unresolved: requireStringArray(record, 'unresolved', context).map((name) =>
      sanitizeForDisplay(formatMention(name))
    ),
    halted: requireBoolean(record, 'halted', context),
  };
}

/**
 * Validates the reply to `read_chat`.
 *
 * @throws {BoundaryError} when the reply does not match the contract.
 */
export function narrowChatMessages(value: unknown): ChatMessages {
  const context = 'chat_messages';
  const record = requireRecord(value, context);
  const messagesContext = `${context}.messages`;
  const rosterContext = `${context}.roster`;
  return {
    room_id: requireString(record, 'room_id', context),
    messages: requireArray(readOwnField(record, 'messages'), messagesContext).map((entry) =>
      narrowChatMessage(entry, messagesContext)
    ),
    next_after_seq: requireInteger(record, 'next_after_seq', context),
    halted: narrowChatHalt(readOwnField(record, 'halted'), `${context}.halted`),
    needs_user: requireBoolean(record, 'needs_user', context),
    roster: requireArray(readOwnField(record, 'roster'), rosterContext).map((entry) =>
      narrowChatParticipant(entry, rosterContext)
    ),
  };
}

/**
 * Validates the reply to `list_chat_rooms`: the envelope `{ rooms: [...] }`
 * the daemon's own `ChatRooms` message carries, not a bare array.
 *
 * @throws {BoundaryError} when the reply, or any row in it, does not match
 * the contract.
 */
export function narrowChatRooms(value: unknown): ChatRoomInfo[] {
  const context = 'list_chat_rooms';
  const record = requireRecord(value, context);
  const roomsContext = `${context}.rooms`;
  return requireArray(readOwnField(record, 'rooms'), roomsContext).map((entry) =>
    narrowChatRoomInfo(entry, roomsContext)
  );
}

/**
 * Validates one row of the `list_chat_rooms` result. `halted` always keeps
 * its key here, folding the wire's absent-or-`null` into `null`: only the
 * minimal placeholder row `applyChatChangedToRooms` builds (`chat-store.ts`)
 * omits the key. An absent `has_open_windows` comes from a daemon that does
 * not report it, and reads as `true` so such a room is never offered for
 * deletion.
 *
 * @throws {BoundaryError} when the row does not match the contract.
 */
function narrowChatRoomInfo(value: unknown, context: string): ChatRoomInfo {
  const record = requireRecord(value, context);
  const name = requireString(record, 'name', context);
  return {
    room_id: requireString(record, 'room_id', context),
    name,
    displayName: formatPathForDisplay(name),
    participant_count: requireNonNegativeInteger(record, 'participant_count', context),
    needs_user: requireBoolean(record, 'needs_user', context),
    halted: narrowChatHalt(readOwnField(record, 'halted'), `${context}.halted`),
    last_at_ms: readOptionalInteger(record, 'last_at_ms', context),
    has_open_windows:
      readOwnField(record, 'has_open_windows') === undefined
        ? true
        : requireBoolean(record, 'has_open_windows', context),
  };
}

/**
 * Validates a `session://chat-history-cleared` payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowChatHistoryCleared(value: unknown): ChatHistoryCleared {
  const context = SESSION_EVENT.chatHistoryCleared;
  const record = requireRecord(value, context);
  return { room_id: requireString(record, 'room_id', context) };
}

/**
 * Validates a `session://chat-changed` payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowChatChanged(value: unknown): ChatChanged {
  const context = SESSION_EVENT.chatChanged;
  const record = requireRecord(value, context);
  return {
    room_id: requireString(record, 'room_id', context),
    seq: requireInteger(record, 'seq', context),
    needs_user: requireBoolean(record, 'needs_user', context),
  };
}

/**
 * Validates one message of a room's history. `from_kind` and a delivery's
 * `state` are closed sets, like `target.status`: an unrecognized value is
 * refused rather than normalized, so a kind added later never reaches the
 * view as one this build believes it can render.
 *
 * @throws {BoundaryError} when the message does not match the contract.
 */
function narrowChatMessage(value: unknown, context: string): ChatMessage {
  const record = requireRecord(value, context);
  const deliveriesContext = `${context}.deliveries`;
  const fromName = requireString(record, 'from_name', context);
  return {
    seq: requireInteger(record, 'seq', context),
    at_ms: requireInteger(record, 'at_ms', context),
    from_kind: requireChatFromKind(record, 'from_kind', context),
    from_window_id: readOptionalString(record, 'from_window_id', context),
    from_name: fromName,
    displayFromName: sanitizeForDisplay(fromName),
    body: formatChatBody(requireString(record, 'body', context)),
    mentions: requireStringArray(record, 'mentions', context),
    broadcast: requireBoolean(record, 'broadcast', context),
    deliveries: requireArray(readOwnField(record, 'deliveries'), deliveriesContext).map((entry) =>
      narrowChatDeliveryInfo(entry, deliveriesContext)
    ),
  };
}

/**
 * Validates one delivery record of a chat message.
 *
 * @throws {BoundaryError} when the record does not match the contract.
 */
function narrowChatDeliveryInfo(value: unknown, context: string): ChatDeliveryInfo {
  const record = requireRecord(value, context);
  return {
    window_id: requireString(record, 'window_id', context),
    ...readChatDeliveryOutcome(record, context),
  };
}

/**
 * Validates one roster entry.
 *
 * @throws {BoundaryError} when the entry does not match the contract.
 */
function narrowChatParticipant(value: unknown, context: string): ChatParticipant {
  const record = requireRecord(value, context);
  const windowId = requireString(record, 'window_id', context);
  const name = requireString(record, 'name', context);
  return {
    window_id: windowId,
    displayWindowId: sanitizeForDisplay(windowId),
    name,
    displayName: sanitizeForDisplay(name),
  };
}

/**
 * Validates the halt a room reports, which is absent (`null`) while the room
 * is running.
 *
 * @throws {BoundaryError} when a present halt does not match the contract.
 */
function narrowChatHalt(value: unknown, context: string): ChatHalt | null {
  if (value === null || value === undefined) {
    return null;
  }
  const record = requireRecord(value, context);
  return {
    reason: requireString(record, 'reason', context),
    since_ms: requireInteger(record, 'since_ms', context),
  };
}

/**
 * Validates one `WindowInfo` entry of the `list_windows` result.
 *
 * @throws {BoundaryError} when the entry does not match the contract.
 */
export function narrowWindowInfo(value: unknown, context = 'window_info'): WindowInfo {
  const record = requireRecord(value, context);
  const base: WindowInfo = {
    window_id: requireString(record, 'window_id', context),
    name: requireString(record, 'name', context),
    vendor: readOptionalString(record, 'vendor', context),
    cwd: requireString(record, 'cwd', context),
    detected: readDetectedStatus(record, context, 'drop'),
    exit_code: readOptionalInteger(record, 'exit_code', context),
    mark: requireWindowMark(record, context),
  };
  const rawLayoutJson = readOwnField(record, 'layout_json');
  const info =
    rawLayoutJson === null || rawLayoutJson === undefined
      ? base
      : { ...base, layout_json: requireString(record, 'layout_json', context) };
  const rawRoom = readOwnField(record, 'room');
  const withRoom =
    rawRoom === null || rawRoom === undefined
      ? info
      : { ...info, room: narrowRoomRef(rawRoom, `${context}.room`) };
  const detection_warning = readOptionalString(record, 'detection_warning', context);
  const withWarning = detection_warning === null ? withRoom : { ...withRoom, detection_warning };
  const status_rev = readOptionalGeneration(record, 'status_rev', context, 'drop');
  const withRev = status_rev === null ? withWarning : { ...withWarning, status_rev };
  const status_boot = readOptionalStatusBoot(record, context, 'drop');
  const withBoot = status_boot === null ? withRev : { ...withRev, status_boot };
  const rawMcpConnected = readOwnField(record, 'mcp_connected');
  const withMcp =
    rawMcpConnected === null || rawMcpConnected === undefined
      ? withBoot
      : { ...withBoot, mcp_connected: requireBoolean(record, 'mcp_connected', context) };
  const rawReportsMissing = readOwnField(record, 'status_reports_missing');
  const withReports =
    rawReportsMissing === null || rawReportsMissing === undefined
      ? withMcp
      : {
          ...withMcp,
          status_reports_missing: requireBoolean(record, 'status_reports_missing', context),
        };
  const rawTranscriptKnown = readOwnField(record, 'transcript_known');
  const withTranscript =
    rawTranscriptKnown === null || rawTranscriptKnown === undefined
      ? withReports
      : { ...withReports, transcript_known: requireBoolean(record, 'transcript_known', context) };
  const rawExpected = readOwnField(record, 'transcript_expected');
  const withExpected =
    rawExpected === null || rawExpected === undefined
      ? withTranscript
      : {
          ...withTranscript,
          transcript_expected: requireBoolean(record, 'transcript_expected', context),
        };
  const rawContinues = readOwnField(record, 'continues');
  const withContinues =
    rawContinues === null || rawContinues === undefined
      ? withExpected
      : { ...withExpected, continues: narrowContinuation(rawContinues, `${context}.continues`) };
  const queued_count = readOptionalInteger(record, 'queued_count', context);
  const withQueued = queued_count === null ? withContinues : { ...withContinues, queued_count };
  const task_report = readOptionalTaskReport(record, context, 'drop');
  const withReport = task_report === null ? withQueued : { ...withQueued, task_report };
  return { ...withReport, ...readStatusFacts(record, context, 'drop') };
}

function narrowContinuation(value: unknown, context: string): Continuation {
  const record = requireRecord(value, context);
  return {
    window_id: requireString(record, 'window_id', context),
    name: requireString(record, 'name', context),
    started: requireBoolean(record, 'started', context),
  };
}

/**
 * Validates the result of the `list_windows` command.
 *
 * @throws {BoundaryError} when the result is not a list of valid entries.
 */
export function narrowWindowInfoList(value: unknown): WindowInfo[] {
  const context = 'list_windows';
  if (!Array.isArray(value)) {
    throw new BoundaryError(`${context}: expected an array`);
  }
  return value.map((entry) => narrowWindowInfo(entry, context));
}

/** Where the transcript of a window's conversation is, under the daemon's own names. */
export interface TranscriptPlace {
  /** The path as the window's CLI wrote it. */
  path: string;
  /** Where `path` leads when a link is in it. */
  real_path?: string;
  /** The path the receiving CLI is given, when it reads files under other names. */
  handed_path?: string;
  /** Whether the file is where the window's CLI usually keeps them. */
  usual: TranscriptUsual;
  /** Where the usual folder leads, when `usual` is `'linked'`. */
  usual_leads_to?: string;
  /** The environment the path is of, for a CLI that does not run on the daemon's own host. */
  environment?: string;
}

/**
 * Whether a transcript is where its CLI usually keeps them: `'linked'` when it
 * is, but that folder is itself a link, and `'unknown'` when it cannot be told.
 */
export type TranscriptUsual = 'inside' | 'linked' | 'outside' | 'unknown';

/** Why a place cannot be handed to another CLI. */
export type TranscriptBlock =
  | 'missing'
  | 'not_a_file'
  | 'on_network'
  | 'environment_unknown'
  | 'not_convertible'
  | 'unreadable'
  | 'timed_out';

/** A place, and why it cannot be handed over when it cannot. */
export interface TranscriptPlaceReply {
  place: TranscriptPlace;
  block: TranscriptBlock | null;
}

const USUAL_VALUES: ReadonlySet<string> = new Set<TranscriptUsual>([
  'inside',
  'linked',
  'outside',
  'unknown',
]);

const BLOCK_VALUES: ReadonlySet<string> = new Set<TranscriptBlock>([
  'missing',
  'not_a_file',
  'on_network',
  'environment_unknown',
  'not_convertible',
  'unreadable',
  'timed_out',
]);

/** @throws {BoundaryError} when the value does not match the contract. */
function narrowTranscriptPlace(value: unknown, context: string): TranscriptPlace {
  const record = requireRecord(value, context);
  const usual = requireString(record, 'usual', context);
  if (!USUAL_VALUES.has(usual)) {
    throw new BoundaryError(`${context}.usual: unknown value`);
  }
  const real_path = readOptionalString(record, 'real_path', context);
  const handed_path = readOptionalString(record, 'handed_path', context);
  const environment = readOptionalString(record, 'environment', context);
  const usual_leads_to = readOptionalString(record, 'usual_leads_to', context);
  return {
    path: requireString(record, 'path', context),
    usual: usual as TranscriptUsual,
    ...(real_path === null ? {} : { real_path }),
    ...(handed_path === null ? {} : { handed_path }),
    ...(environment === null ? {} : { environment }),
    ...(usual_leads_to === null ? {} : { usual_leads_to }),
  };
}

/**
 * Validates a `get_transcript_place` reply. A block this build does not know
 * still blocks: it reads as `'unreadable'`.
 *
 * @throws {BoundaryError} when the reply does not match the contract.
 */
export function narrowTranscriptPlaceReply(value: unknown): TranscriptPlaceReply {
  const context = 'get_transcript_place';
  const record = requireRecord(value, context);
  const block = readOptionalString(record, 'block', context);
  return {
    place: narrowTranscriptPlace(readOwnField(record, 'place'), `${context}.place`),
    block:
      block === null ? null : BLOCK_VALUES.has(block) ? (block as TranscriptBlock) : 'unreadable',
  };
}

/** Payload of `session://window-list`. */
export interface WindowListPayload {
  /** Every window the daemon reported on this poll. */
  windows: WindowInfo[];
}

/**
 * Validates a `session://window-list` payload.
 *
 * @throws {BoundaryError} when the payload does not match the contract.
 */
export function narrowWindowListPayload(value: unknown): WindowListPayload {
  const context = 'session://window-list';
  const record = requireRecord(value, context);
  return {
    windows: narrowWindowInfoList(readOwnField(record, 'windows')),
  };
}

/**
 * Event the core emits once it has put where a clicked desktop notice leads
 * into the one place `take_pending_desktop_notice` takes it from (the same
 * value as Rust's `EVENT_DESKTOP_NOTICE_ACTIVATED`, `events.rs`). It carries
 * nothing.
 */
export const DESKTOP_NOTICE_ACTIVATED_EVENT = 'desktop-notice://activated';

/**
 * Where a desktop notice leads when clicked (mirrors the Rust
 * `DesktopNoticeTarget`, tagged on `kind`): a window, or a permission
 * request by who asked (`window_id` of a window, otherwise `external` or
 * `unknown`).
 */
export type DesktopNoticeTarget =
  { kind: 'window'; window_id: string } | { kind: 'permission'; requester: string };

/**
 * Validates the answer of `take_pending_desktop_notice`: the target itself,
 * or `null` when nothing waits. A target must carry the one field its kind
 * names; fields it does not know are dropped.
 *
 * @throws {BoundaryError} when the answer is neither `null` nor a record, the
 * kind is not one it knows, or the kind's field is missing or not a string.
 */
export function narrowPendingDesktopNotice(value: unknown): DesktopNoticeTarget | null {
  if (value === null) {
    return null;
  }
  const context = 'take_pending_desktop_notice';
  const target = requireRecord(value, context);
  const kind = requireString(target, 'kind', context);
  if (kind === 'window') {
    return { kind, window_id: requireString(target, 'window_id', context) };
  }
  if (kind === 'permission') {
    return { kind, requester: requireString(target, 'requester', context) };
  }
  throw new BoundaryError(`${context}.kind: unrecognized kind ${JSON.stringify(kind)}`);
}

/**
 * Event the core emits when whether the system shows desktop notices changed,
 * as read again when the main window came back to the front (the same value
 * as Rust's `EVENT_DESKTOP_NOTICE_AVAILABILITY`, `events.rs`).
 */
export const DESKTOP_NOTICE_AVAILABILITY_EVENT = 'desktop-notice://availability';

/**
 * Event the core emits when this GUI lost its instance's GUI presence (the
 * same value as Rust's `EVENT_GUI_PRESENCE_LOST`, `events.rs`). It carries
 * nothing; the presence is read with `get_gui_presence`.
 */
export const GUI_PRESENCE_LOST_EVENT = 'gui-presence://lost';

/** A `desktop-notice://availability` payload, and the `get_desktop_notice_availability` reply. */
export interface DesktopNoticeAvailabilityPayload {
  availability: DesktopNoticeAvailability;
}

const DESKTOP_NOTICE_AVAILABILITIES: Readonly<Record<DesktopNoticeAvailability, true>> = {
  available: true,
  'blocked-for-app': true,
  'blocked-for-user': true,
  'blocked-by-policy': true,
  'no-server': true,
  unknown: true,
};

const GUI_PRESENCES: Readonly<Record<GuiPresence, true>> = {
  holder: true,
  unavailable: true,
  lost: true,
};

const DAEMON_UNAVAILABLE_REASONS: Readonly<Record<DaemonUnavailableReason, true>> = {
  not_found: true,
  spawn_failed: true,
  no_answer: true,
};

/** Reads `record[key]` as a key `values` owns, or throws naming `context`. */
function requireOwnedKey(
  record: UntrustedRecord,
  key: string,
  values: Readonly<Record<string, true>>,
  context: string
): string {
  const value = requireString(record, key, context);
  if (!Object.prototype.hasOwnProperty.call(values, value)) {
    throw new BoundaryError(`${context}.${key}: unrecognized value ${JSON.stringify(value)}`);
  }
  return value;
}

/**
 * Validates a `desktop-notice://availability` payload or a
 * `get_desktop_notice_availability` reply. Fields it does not know are dropped.
 *
 * @throws {BoundaryError} when the value is not a record or `availability` is
 * missing, not a string, or not one it knows.
 */
export function narrowDesktopNoticeAvailabilityPayload(
  value: unknown
): DesktopNoticeAvailabilityPayload {
  const context = DESKTOP_NOTICE_AVAILABILITY_EVENT;
  const record = requireRecord(value, context);
  return {
    availability: requireOwnedKey(
      record,
      'availability',
      DESKTOP_NOTICE_AVAILABILITIES,
      context
    ) as DesktopNoticeAvailability,
  };
}

/**
 * Validates the `get_gui_presence` reply: the status, or `null` when no
 * instance was resolved. Fields it does not know, such as the reason an OS
 * call failed, are dropped.
 *
 * @throws {BoundaryError} when the reply is neither `null` nor a record, or
 * `status` is missing, not a string, or not one it knows.
 */
export function narrowGuiPresence(value: unknown): { status: GuiPresence } | null {
  if (value === null) {
    return null;
  }
  const context = 'get_gui_presence';
  const record = requireRecord(value, context);
  return { status: requireOwnedKey(record, 'status', GUI_PRESENCES, context) as GuiPresence };
}

/** True if `value` claims to be one of the tagged failures the command returns. */
function namesFailureKind(value: unknown): value is UntrustedRecord {
  const record = asRecord(value);
  return record !== null && ownsField(record, 'kind');
}

/**
 * Validates the value a command's rejection carries.
 *
 * Several kinds of value arrive here: the tagged shapes `CommandFailure`
 * (`commands.rs`) serializes, a bare string when Tauri refused the call
 * before the command ran, and an `Error` when the invoke bridge itself threw.
 * Only a value that claims a tag is held to the contract; one that claims
 * none is read for its text, so wording that used to reach the user still
 * does. The tagged field names are the ones on that wire, not this layer's
 * camelCase.
 *
 * @throws {BoundaryError} when a value claims a tag but does not match it.
 */
export function narrowCommandFailure(value: unknown): CommandFailure {
  const context = 'command.failure';
  if (value instanceof Error || !namesFailureKind(value)) {
    return { kind: 'bare', text: caughtValueText(value) };
  }
  const kind = requireString(value, 'kind', context);
  if (kind === 'rejected') {
    return {
      kind: 'rejected',
      code: requireString(value, 'code', context),
      message: requireString(value, 'message', context),
      rejectedArgument: readOptionalString(value, 'rejected_argument', context),
      text: requireString(value, 'text', context),
    };
  }
  if (kind === 'local') {
    const rejectedArgument = readOptionalString(value, 'rejected_argument', context);
    return {
      kind: 'local',
      text: requireString(value, 'text', context),
      ...(rejectedArgument === null ? {} : { rejectedArgument }),
    };
  }
  if (kind === 'unsupported') {
    return {
      kind: 'unsupported',
      requestType: requireString(value, 'request_type', context),
      text: requireString(value, 'text', context),
    };
  }
  if (kind === 'daemon_unavailable') {
    return {
      kind: 'daemon_unavailable',
      reason: requireOwnedKey(
        value,
        'reason',
        DAEMON_UNAVAILABLE_REASONS,
        context
      ) as DaemonUnavailableReason,
      text: requireString(value, 'text', context),
    };
  }
  throw new BoundaryError(`${context}.kind: unrecognized failure kind "${kind}"`);
}

// ---------------------------------------------------------------------------
// The untrusted-store choke point for the restore UI. Candidate rows come from
// the daemon's store rather than from running child processes, so a row can be
// malformed in ways `WindowInfo` never is: it is dropped only when an
// execution-value field (`position` / `command` / `cwd` / `name`) has the wrong
// type, while the remaining fields degrade to `null`.
// ---------------------------------------------------------------------------

/** One restore candidate, execution-value fields plus their display\* derivatives. */
export interface RestoreEntry {
  position: number;
  command: string[];
  cwd: string;
  name: string;
  vendor: string | null;
  detection: string | null;
  layout: LayoutV1 | null;
  displayCommand: DisplayLine;
  displayCwd: DisplayLine;
  displayName: DisplayLine;
  displayVendor: DisplayLine | null;
  displayDetection: DisplayLine | null;
  /** The launch profile this candidate was opened from, `null` for an argv launch. */
  profile: string | null;
  /** `profile` prepared for display, `null` when `profile` is. */
  displayProfile: DisplayLine | null;
  /** The `model` launch option recorded with the launch, `null` when none was. */
  model: string | null;
  /** The `effort` launch option recorded with the launch, `null` when none was. */
  effort: string | null;
  /** The role the window was opened with, `null` when it had none. */
  role: string | null;
}

/** `value` as a `string[]`, or `null` when it is not an array of strings. */
function readStringArrayOrNull(value: unknown): string[] | null {
  if (!Array.isArray(value)) {
    return null;
  }
  const result: string[] = [];
  for (const item of value) {
    if (typeof item !== 'string') {
      return null;
    }
    result.push(item);
  }
  return result;
}

/** `value` as a string, or `null` for any other type (never throws: lenient field). */
function readLenientOptionalString(value: unknown): string | null {
  return typeof value === 'string' ? value : null;
}

/** `record.layout_json` narrowed to a {@link LayoutV1}, `null` for any absent/invalid value. */
function readCandidateLayout(record: UntrustedRecord): LayoutV1 | null {
  const raw = readOwnField(record, 'layout_json');
  return typeof raw === 'string' ? parseLayoutJson(raw) : null;
}

/**
 * Narrows one raw candidate row. Returns `null` (drop the row) when
 * `position`, `command`, `cwd` or `name` has the wrong type; every other
 * field degrades to `null` instead of dropping the row.
 */
function tryNarrowRestoreCandidate(value: unknown): RestoreEntry | null {
  const record = asRecord(value);
  if (record === null) {
    return null;
  }
  const position = readOwnField(record, 'position');
  if (typeof position !== 'number' || !Number.isInteger(position)) {
    return null;
  }
  const command = readStringArrayOrNull(readOwnField(record, 'command'));
  if (command === null) {
    return null;
  }
  const cwd = readOwnField(record, 'cwd');
  if (typeof cwd !== 'string') {
    return null;
  }
  const name = readOwnField(record, 'name');
  if (typeof name !== 'string') {
    return null;
  }
  const vendor = readLenientOptionalString(readOwnField(record, 'vendor'));
  const detection = readLenientOptionalString(readOwnField(record, 'detection'));
  const profile = readLenientOptionalString(readOwnField(record, 'profile'));
  const model = readLenientOptionalString(readOwnField(record, 'model'));
  const effort = readLenientOptionalString(readOwnField(record, 'effort'));
  const role = readLenientOptionalString(readOwnField(record, 'role'));
  return {
    position,
    command,
    cwd,
    name,
    vendor,
    detection,
    layout: readCandidateLayout(record),
    displayCommand: formatCommandLine(command),
    displayCwd: formatPathForDisplay(cwd),
    displayName: sanitizeForDisplay(name),
    displayVendor: vendor === null ? null : sanitizeForDisplay(vendor),
    displayDetection: detection === null ? null : sanitizeForDisplay(detection),
    profile,
    displayProfile: profile === null ? null : sanitizeForDisplay(profile),
    model,
    effort,
    role,
  };
}

/**
 * Validates the `windows` field of a `list_restore_candidates` reply.
 *
 * @throws {BoundaryError} when the value itself is not an array (a malformed
 * row inside it is dropped instead of throwing -- see the module doc above).
 */
export function narrowRestoreCandidateList(value: unknown): RestoreEntry[] {
  const context = 'list_restore_candidates.windows';
  if (!Array.isArray(value)) {
    throw new BoundaryError(`${context}: expected an array`);
  }
  const entries: RestoreEntry[] = [];
  for (const raw of value) {
    const entry = tryNarrowRestoreCandidate(raw);
    if (entry !== null) {
      entries.push(entry);
    }
  }
  return entries;
}

/**
 * Validates a command result that is a bare string (a window id, a name).
 *
 * @throws {BoundaryError} when the result is not a string.
 */
export function narrowStringResult(value: unknown, context: string): string {
  if (typeof value !== 'string') {
    throw new BoundaryError(`${context}: expected a string`);
  }
  return value;
}

/** Reports whether a PTY size is inside the range the core accepts. */
export function isValidSize(size: { cols: number; rows: number }): boolean {
  return withinDimension(size.cols, MIN_PTY_COLS) && withinDimension(size.rows, MIN_PTY_ROWS);
}

function withinDimension(value: number, min: number): boolean {
  return Number.isInteger(value) && value >= min && value <= MAX_PTY_DIMENSION;
}

/**
 * Marks {@link UntrustedRecord}. Ambient and never defined: nothing reads it
 * at runtime, it exists so that type carries no field a reader can reach.
 */
declare const UNTRUSTED_RECORD: unique symbol;

/**
 * A record that crossed the IPC edge, in a shape whose fields cannot be
 * reached directly: indexing, dotting and destructuring one are all type
 * errors, so a read has to go through {@link readOwnField} (or
 * {@link ownEntries}), which answer only with what the value owns itself.
 *
 * Declared as an `interface` rather than a type alias: only the former
 * withholds the implicit index signature that would let an assertion to
 * `Record<string, unknown>` open it. An assertion to a type that asks for no
 * index signature still converts, so this is a narrower guarantee than it
 * looks.
 *
 * Narrowing by `in` escapes all of this -- it types the dotted read that
 * follows and answers for the prototype chain. The eslint rule configured for
 * this module flags that operator in an expression when lint runs; what holds
 * at runtime is the seal the entry point installs, not the rule.
 */
export interface UntrustedRecord {
  readonly [UNTRUSTED_RECORD]: never;
}

/**
 * The one assertion that builds an {@link UntrustedRecord}, so the check that
 * a value is a plain object is never separated from the type that claims it:
 * arrays and `null` are excluded, as an array would index by number and
 * `null` owns nothing.
 * @param value the value received from the core
 * @returns the opaque view, or `null` when `value` is not a plain object
 */
export function asRecord(value: unknown): UntrustedRecord | null {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return null;
  }
  return value as UntrustedRecord;
}

/**
 * The opaque record as an indexable one. Private, and the only route back:
 * every value it hands out passes an ownership test -- or `Object.entries`,
 * which answers with own keys alone -- before it reaches a caller.
 */
function fieldsOf(record: UntrustedRecord): Record<string, unknown> {
  return record as unknown as Record<string, unknown>;
}

/**
 * True when `record` carries `key` itself. A field the value does not own is
 * not a field the core sent, so a polluted `Object.prototype` must not be
 * able to stand in for one.
 */
function ownsField(record: UntrustedRecord, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(record, key);
}

/**
 * The value `record` carries under `key` itself, `undefined` when it owns
 * none. Every reader below goes through here, so no route reads a field off
 * the prototype chain.
 */
export function readOwnField(record: UntrustedRecord, key: string): unknown {
  return ownsField(record, key) ? fieldsOf(record)[key] : undefined;
}

/**
 * The record's own fields, for the few replies whose keys are data rather
 * than a fixed contract. `Object.entries` answers with own enumerable keys
 * only, so what it yields is what the core sent.
 * @param record the reply to iterate
 */
export function ownEntries(record: UntrustedRecord): [string, unknown][] {
  return Object.entries(fieldsOf(record));
}

/**
 * One reply as an {@link UntrustedRecord}.
 *
 * @throws {BoundaryError} when it is not one (an array included: the replies
 * this validates are objects, and an array would index by number).
 */
export function requireRecord(value: unknown, context: string): UntrustedRecord {
  const record = asRecord(value);
  if (record === null) {
    throw new BoundaryError(`${context}: expected an object`);
  }
  return record;
}

/**
 * Reads a required string field.
 *
 * @throws {BoundaryError} when the record owns no such field, or owns one
 * that is not a string.
 */
export function requireString(record: UntrustedRecord, key: string, context: string): string {
  const value = readOwnField(record, key);
  if (typeof value !== 'string') {
    throw new BoundaryError(`${context}.${key}: expected a string`);
  }
  return value;
}

/**
 * The boolean `record` owns under `key`.
 *
 * @throws {BoundaryError} when the record owns no such field, or owns one
 * that is not a boolean.
 */
export function requireBoolean(record: UntrustedRecord, key: string, context: string): boolean {
  const value = readOwnField(record, key);
  if (typeof value !== 'boolean') {
    throw new BoundaryError(`${context}.${key}: expected a boolean`);
  }
  return value;
}

/**
 * Reads a required integer field, negative values included.
 *
 * @throws {BoundaryError} when the record owns no such field, or owns one
 * that is not an integer.
 */
export function requireInteger(record: UntrustedRecord, key: string, context: string): number {
  const value = readOwnField(record, key);
  if (typeof value !== 'number' || !Number.isInteger(value)) {
    throw new BoundaryError(`${context}.${key}: expected an integer`);
  }
  return value;
}

/**
 * Reads a required integer field that must not be negative.
 *
 * @throws {BoundaryError} when the record owns no such field, or owns one
 * that is not a non-negative integer.
 */
export function requireNonNegativeInteger(
  record: UntrustedRecord,
  key: string,
  context: string
): number {
  const value = readOwnField(record, key);
  if (typeof value !== 'number' || !Number.isInteger(value) || value < 0) {
    throw new BoundaryError(`${context}.${key}: expected a non-negative integer`);
  }
  return value;
}

function requireWindowStatus(record: UntrustedRecord, key: string, context: string): WindowStatus {
  const value = requireString(record, key, context);
  if (!WINDOW_STATUS_VALUES.has(value)) {
    throw new BoundaryError(`${context}.${key}: unrecognized status "${value}"`);
  }
  return value as WindowStatus;
}

function requireDaemonRecoveryStatus(
  record: UntrustedRecord,
  key: string,
  context: string
): DaemonRecoveryStatus {
  const value = requireString(record, key, context);
  if (!DAEMON_RECOVERY_STATUS_VALUES.has(value)) {
    throw new BoundaryError(`${context}.${key}: unrecognized status "${value}"`);
  }
  return value as DaemonRecoveryStatus;
}

/** Reads `config_failure`, `null` for a missing key or JSON `null`. */
function readOptionalClientConfigFailure(
  record: UntrustedRecord,
  key: string,
  context: string
): ClientConfigFailure | null {
  const value = readOwnField(record, key);
  if (value === null || value === undefined) {
    return null;
  }
  if (typeof value !== 'string' || !CLIENT_CONFIG_FAILURE_VALUES.has(value)) {
    throw new BoundaryError(
      `${context}.${key}: unrecognized config_failure (${JSON.stringify(value)})`
    );
  }
  return value as ClientConfigFailure;
}

/** Reads `startup_env_failure`, `null` for a missing key or JSON `null`. */
function readOptionalStartupEnvFailure(
  record: UntrustedRecord,
  key: string,
  context: string
): StartupEnvFailure | null {
  const value = readOwnField(record, key);
  if (value === null || value === undefined) {
    return null;
  }
  if (typeof value !== 'string' || !STARTUP_ENV_FAILURE_VALUES.has(value)) {
    throw new BoundaryError(
      `${context}.${key}: unrecognized startup_env_failure (${JSON.stringify(value)})`
    );
  }
  return value as StartupEnvFailure;
}

/**
 * One value as an array whose entries are still unvalidated.
 *
 * @throws {BoundaryError} when the value is not an array.
 */
export function requireArray(value: unknown, context: string): unknown[] {
  if (!Array.isArray(value)) {
    throw new BoundaryError(`${context}: expected an array`);
  }
  return value as unknown[];
}

/**
 * Reads a required field that is an array of strings.
 *
 * @throws {BoundaryError} when the record owns no such field, or owns one
 * that is not an array of strings.
 */
export function requireStringArray(
  record: UntrustedRecord,
  key: string,
  context: string
): string[] {
  return requireStringList(readOwnField(record, key), `${context}.${key}`);
}

/**
 * One value as an array of strings.
 *
 * @throws {BoundaryError} when the value is not an array, or holds an entry
 * that is not a string.
 */
export function requireStringList(value: unknown, context: string): string[] {
  return requireArray(value, context).map((entry) => {
    if (typeof entry !== 'string') {
      throw new BoundaryError(`${context}: expected an array of strings`);
    }
    return entry;
  });
}

function requireChatFromKind(
  record: UntrustedRecord,
  key: string,
  context: string
): ChatMessageFromKind {
  const value = requireString(record, key, context);
  if (!CHAT_FROM_KIND_VALUES.has(value)) {
    throw new BoundaryError(`${context}.${key}: unrecognized kind "${value}"`);
  }
  return value as ChatMessageFromKind;
}

function requireChatDeliveryState(
  record: UntrustedRecord,
  key: string,
  context: string
): ChatDeliveryState {
  const value = requireString(record, key, context);
  if (!CHAT_DELIVERY_STATE_VALUES.has(value)) {
    throw new BoundaryError(`${context}.${key}: unrecognized delivery state "${value}"`);
  }
  return value as ChatDeliveryState;
}

/**
 * Reads a string field that the core serializes as `null` -- or omits -- when
 * it has no value. Both answers narrow to `null`.
 *
 * @throws {BoundaryError} when the field is present with any other type.
 */
export function readOptionalString(
  record: UntrustedRecord,
  key: string,
  context: string
): string | null {
  const value = readOwnField(record, key);
  if (value === null || value === undefined) {
    return null;
  }
  return requireString(record, key, context);
}

/**
 * Reads an optional string and prepares it for display, `null` when the record
 * carries none. A field kept only in its prepared form is read through here, so
 * the read and the maker are never split apart; a field that also keeps its raw
 * text is read as a string and prepared beside it.
 *
 * @throws {BoundaryError} when the field is present with any other type.
 */
export function readOptionalPrepared<P extends DisplayLine | DisplayBlock>(
  record: UntrustedRecord,
  key: string,
  context: string,
  prepare: (value: string) => P
): P | null {
  const value = readOptionalString(record, key, context);
  return value === null ? null : prepare(value);
}

/**
 * What a route does with a value it decides it cannot keep: refuse the whole
 * record, or drop the field alone. The status-change route carries a single
 * record and refuses, since a record with a value it cannot reconcile is a
 * shape no reader should see; a route that carries a list drops the field
 * alone, so one malformed entry never costs the window or the message it
 * belongs to. Shared by an out-of-vocabulary `unknown_reason`
 * ({@link readArmReason}) and a negative `status_rev`
 * ({@link readOptionalGeneration}), and a malformed `task_report`
 * ({@link readOptionalTaskReport}): all are values that are present but
 * unusable, split the same way by route.
 */
type FieldMismatchPolicy = 'refuse' | 'drop';

/**
 * Reads the `unknown_reason` the core serializes as `null` -- or omits -- when
 * it has none to report, for a record whose arm either may or may not hold
 * one. A non-string value is refused on every route: it is malformed rather
 * than merely unexpected.
 *
 * @throws {BoundaryError} when the value is not a string, or when the policy
 * is `'refuse'` and the reason does not belong on this arm.
 */
function readArmReason(
  record: UntrustedRecord,
  context: string,
  unknownArm: boolean,
  onMismatch: FieldMismatchPolicy
): UnknownReason | null {
  const value = readOwnField(record, 'unknown_reason');
  if (value === null || value === undefined) {
    return null;
  }
  if (typeof value !== 'string') {
    throw new BoundaryError(`${context}.unknown_reason: expected a string`);
  }
  if (unknownArm && UNKNOWN_REASON_VALUES.has(value)) {
    return value as UnknownReason;
  }
  if (onMismatch === 'refuse') {
    throw new BoundaryError(
      `${context}.unknown_reason: ${JSON.stringify(value)} does not belong on this arm`
    );
  }
  console.warn(
    `${context}.unknown_reason: dropped ${JSON.stringify(value)}, which does not belong on this arm`
  );
  return null;
}

/**
 * Assembles a window's status and its reason into the one value the view
 * holds. Every route that reports a status goes through here, so the pair is
 * built in one place.
 *
 * @throws {BoundaryError} when the status is not one this build knows, or
 * when {@link readArmReason} refuses the reason.
 */
function readDetectedStatus(
  record: UntrustedRecord,
  context: string,
  onMismatch: FieldMismatchPolicy
): DetectedStatusView {
  const status = requireWindowStatus(record, 'status', context);
  const reason = readArmReason(record, context, status === 'unknown', onMismatch);
  if (status === 'unknown') {
    return { status, reason };
  }
  return { status };
}

/**
 * Assembles a delivery's outcome and its reason into one value, the same way
 * {@link readDetectedStatus} does for a status.
 *
 * @throws {BoundaryError} when the delivery state is not one this build knows.
 */
function readChatDeliveryOutcome(record: UntrustedRecord, context: string): ChatDeliveryOutcome {
  const state = requireChatDeliveryState(record, 'state', context);
  const reason = readArmReason(record, context, state === 'undelivered_unknown', 'drop');
  if (state === 'undelivered_unknown') {
    return { state, reason };
  }
  if (state === 'queued') {
    return { state, note: readOptionalPrepared(record, 'note', context, sanitizeForDisplay) };
  }
  return { state };
}

/**
 * Reads an integer field that the core serializes as `null` -- or omits --
 * when it has no value. Both answers narrow to `null`.
 *
 * @throws {BoundaryError} when the field is present with any other type.
 */
export function readOptionalInteger(
  record: UntrustedRecord,
  key: string,
  context: string
): number | null {
  const value = readOwnField(record, key);
  if (value === null || value === undefined) {
    return null;
  }
  return requireInteger(record, key, context);
}

/**
 * Reads an optional field that is a status generation rather than a plain
 * integer: a generation counts observations, so a negative value is not one
 * and must never reach {@link import('../stores/window-registry').withObservedPair}'s
 * high-water-mark comparison as though it were. Built on
 * {@link readOptionalInteger} rather than folded into it, since that
 * function's other callers (`exit_code`, `last_at_ms`) legitimately read
 * negative values.
 *
 * @throws {BoundaryError} when the value is negative and the policy is `'refuse'`.
 */
function readOptionalGeneration(
  record: UntrustedRecord,
  key: string,
  context: string,
  onNegative: FieldMismatchPolicy
): number | null {
  const value = readOptionalInteger(record, key, context);
  return value === null ? null : nonNegativeGeneration(value, `${context}.${key}`, onNegative);
}

/**
 * `value` when it is not negative; otherwise refused or dropped by `onNegative`.
 *
 * @throws {BoundaryError} when the value is negative and the policy is `'refuse'`.
 */
function nonNegativeGeneration(
  value: number,
  path: string,
  onNegative: FieldMismatchPolicy
): number | null {
  if (value >= 0) {
    return value;
  }
  if (onNegative === 'refuse') {
    throw new BoundaryError(`${path}: expected a non-negative generation`);
  }
  console.warn(`${path}: dropped a negative generation (${value})`);
  return null;
}

/**
 * Reads the optional `status_boot` a generation was counted in. Its `origin`
 * and `seq` are both required and read under {@link nonNegativeGeneration}'s
 * rules, so a negative part refuses the record or drops the boot alone by
 * `onNegative`, and any other malformed shape is refused on every route.
 *
 * @throws {BoundaryError} when the boot is not a record, a part is missing or
 * not an integer, or a part is negative and the policy is `'refuse'`.
 */
function readOptionalStatusBoot(
  record: UntrustedRecord,
  context: string,
  onNegative: FieldMismatchPolicy
): StatusBoot | null {
  const value = readOwnField(record, 'status_boot');
  if (value === null || value === undefined) {
    return null;
  }
  const bootContext = `${context}.status_boot`;
  const boot = requireRecord(value, bootContext);
  const rawOrigin = requireInteger(boot, 'origin', bootContext);
  const rawSeq = requireInteger(boot, 'seq', bootContext);
  const origin = nonNegativeGeneration(rawOrigin, `${bootContext}.origin`, onNegative);
  const seq = nonNegativeGeneration(rawSeq, `${bootContext}.seq`, onNegative);
  return origin === null || seq === null ? null : { origin, seq };
}

/**
 * Reads the optional `task_report` mark. Unlike `status_boot`, every malformed
 * shape follows `onMismatch`: the mark only narrows which windows count, so the
 * list route loses nothing but that narrowing by dropping it.
 *
 * A `state` string this build does not know reads as `unknown`, not as a
 * malformed mark, so a newer daemon's value still lets the window count.
 *
 * @throws {BoundaryError} when the mark is not a record holding a non-negative
 * integer `seq` and a string `state`, and the policy is `'refuse'`.
 */
function readOptionalTaskReport(
  record: UntrustedRecord,
  context: string,
  onMismatch: FieldMismatchPolicy
): TaskReportMark | null {
  const value = readOwnField(record, 'task_report');
  if (value === null || value === undefined) {
    return null;
  }
  const path = `${context}.task_report`;
  return readOrDrop(onMismatch, () => {
    const mark = requireRecord(value, path);
    return {
      seq: requireNonNegativeInteger(mark, 'seq', path),
      state: reportStateOf(requireString(mark, 'state', path)),
    };
  });
}

/**
 * Reads the optional `status_at_ms` and `status_detail` of a status, each left
 * out when the core sent none. A malformed one follows `onMismatch`, as
 * {@link readOptionalTaskReport}'s mark does. A detail of a kind this build
 * does not know is left out: nothing is known of what it says.
 *
 * @throws {BoundaryError} when either is malformed and the policy is `'refuse'`.
 */
function readStatusFacts(
  record: UntrustedRecord,
  context: string,
  onMismatch: FieldMismatchPolicy
): Pick<StatusPayload, 'status_at_ms' | 'status_detail'> {
  const status_at_ms = readOrDrop(onMismatch, () =>
    optionalNonNegativeInteger(record, 'status_at_ms', context)
  );
  const status_detail = readOrDrop(onMismatch, () => narrowStatusDetail(record, context));
  return {
    ...(status_at_ms === null ? {} : { status_at_ms }),
    ...(status_detail === null ? {} : { status_detail }),
  };
}

function optionalNonNegativeInteger(
  record: UntrustedRecord,
  key: string,
  context: string
): number | null {
  return isAbsent(record, key) ? null : requireNonNegativeInteger(record, key, context);
}

function isAbsent(record: UntrustedRecord, key: string): boolean {
  const value = readOwnField(record, key);
  return value === null || value === undefined;
}

/** What `read` answers; a value it refuses reads as `null` where the policy drops it. */
function readOrDrop<T>(onMismatch: FieldMismatchPolicy, read: () => T | null): T | null {
  try {
    return read();
  } catch (error) {
    if (onMismatch === 'refuse' || !(error instanceof BoundaryError)) {
      throw error;
    }
    console.warn(`dropped a field it cannot read (${error.message})`);
    return null;
  }
}

function narrowStatusDetail(record: UntrustedRecord, context: string): StatusDetail | null {
  if (isAbsent(record, 'status_detail')) {
    return null;
  }
  const path = `${context}.status_detail`;
  const detail = requireRecord(readOwnField(record, 'status_detail'), path);
  const seq = requireNonNegativeInteger(detail, 'seq', path);
  const at_ms = optionalNonNegativeInteger(detail, 'at_ms', path);
  const known = { seq, ...(at_ms === null ? {} : { at_ms }), ...readWantsAnswer(detail) };
  const kind = requireString(detail, 'kind', path);
  switch (kind) {
    case 'none':
      return { ...known, kind };
    case 'asks':
    case 'does':
      return { ...known, kind, text: sanitizeForDisplay(requireString(detail, 'text', path)) };
    default:
      return null;
  }
}

function reportStateOf(value: string): ReportState {
  return KNOWN_REPORT_STATES.has(value) ? (value as ReportState) : 'unknown';
}
