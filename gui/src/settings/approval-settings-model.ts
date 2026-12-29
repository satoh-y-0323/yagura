/**
 * Pure decisions behind the Permissions section's approvals: the rows it shows
 * for each gated tool and for new plans, the one line that
 * explains why the switches are frozen, and the line a failed switch or read
 * leaves behind. No IPC, no DOM: the component renders these values and hands the
 * switch back to its caller.
 */
import { commandFailureLine } from '../command-failure-model';
import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
import type { UiText } from '../display/ui-text';
import type { ApprovalSettingsInfo } from '../ipc/session-client';
import { foldedFailureReason, settings } from '../ui-messages';

/** One tool's known display text, keyed by its wire name in `settings.approvalToolInfo`. */
type KnownApprovalTool = keyof typeof settings.approvalToolInfo;

const KNOWN_APPROVAL_TOOLS: ReadonlySet<string> = new Set(Object.keys(settings.approvalToolInfo));

/** The tools that end a program or run one of the agent's choosing: yagura cannot take that back. */
const TOOLS_THAT_CANNOT_BE_UNDONE: ReadonlySet<string> = new Set<KnownApprovalTool>([
  'open_window',
  'close_window',
]);

/** What one row of the Permissions section shows. Every switch of the section reads alike: on asks nobody. */
export interface PermissionRow {
  /** The row's name, or the tool's id when this build does not know the tool. */
  name: UiText | DisplayLine;
  /** What happens once the switch is on. */
  whenOn: UiText;
  /** Whether what then happens cannot be taken back; told whether the switch is on or off. */
  cannotBeUndone: boolean;
  /** Whether it runs without asking the user now. */
  isOn: boolean;
  /** "Runs by itself" / "Asks you". */
  stateLabel: UiText;
}

/** The row of one gated tool. */
export interface ApprovalToolRow extends PermissionRow {
  /** The tool's wire name. */
  id: string;
}

/**
 * A known tool's own text, only for one of the ids this build ships display
 * text for; `null` for every other id (`toString`, an id a newer daemon
 * added, ...). Checked against the fixed key set before indexing, so an id
 * that only resembles a native `Object.prototype` member never reads it.
 */
function knownToolInfo(id: string): (typeof settings.approvalToolInfo)[KnownApprovalTool] | null {
  if (!KNOWN_APPROVAL_TOOLS.has(id)) {
    return null;
  }
  return settings.approvalToolInfo[id as KnownApprovalTool];
}

function stateLabelOf(isOn: boolean): UiText {
  return isOn ? settings.approvalRunsByItself : settings.approvalAsksYou;
}

/** The name `tool` is told by: its own, or its id when this build does not know it. */
export function approvalToolName(tool: string): UiText | DisplayLine {
  return knownToolInfo(tool)?.name ?? sanitizeForDisplay(tool);
}

/** Builds one row per tool, in the order the daemon sent them. */
export function approvalToolRows(info: ApprovalSettingsInfo): ApprovalToolRow[] {
  return info.tools.map((tool) => ({
    id: tool.tool,
    name: approvalToolName(tool.tool),
    whenOn: knownToolInfo(tool.tool)?.whenOn ?? settings.approvalUnknownToolWhenOn,
    cannotBeUndone: TOOLS_THAT_CANNOT_BE_UNDONE.has(tool.tool),
    isOn: tool.autoApprove,
    stateLabel: stateLabelOf(tool.autoApprove),
  }));
}

/**
 * Builds the row of a new plan, whose switch is on while plans need no review: the opposite of the
 * stored `plansRequireApproval`. Its state is its own, never derived from `tools`.
 */
export function planWithoutReviewRow(info: ApprovalSettingsInfo): PermissionRow {
  const isOn = !info.plansRequireApproval;
  return {
    name: settings.planWithoutReviewName,
    whenOn: settings.planWithoutReviewWhenOn,
    cannotBeUndone: true,
    isOn,
    stateLabel: stateLabelOf(isOn),
  };
}

/**
 * The one line explaining why the approvals cannot be trusted or edited
 * right now, `null` when there is nothing to say.
 */
export function approvalSettingsNotice(info: ApprovalSettingsInfo | null): UiText | null {
  if (info === null) {
    return null;
  }
  if (info.playbook === 'failed') {
    return settings.approvalPlaybookFailed;
  }
  if (info.playbook === 'not_configured') {
    return settings.approvalPlaybookNotConfigured;
  }
  if (info.playbook === 'unknown') {
    return settings.approvalPlaybookUnknown;
  }
  return null;
}

/** Whether every approvals switch must stay frozen. */
export function isApprovalSettingsReadOnly(info: ApprovalSettingsInfo | null): boolean {
  return info === null || info.playbook !== 'loaded';
}

/**
 * Why no approvals switch can act right now, `null` when they can. The section draws the
 * reason from it and the shell's handlers refuse a press on it, so both judge alike.
 */
export function approvalSwitchBlock(
  isSaving: boolean,
  isReadOnly: boolean
): 'saving' | 'read-only' | null {
  if (isSaving) {
    return 'saving';
  }
  return isReadOnly ? 'read-only' : null;
}

/** What the section knows of the approvals. Neither settings nor a failure: not read yet. */
export interface ApprovalSettingsState {
  /** The settings in force as last read, `null` when that is not known. */
  info: ApprovalSettingsInfo | null;
  failure: ApprovalFailure | null;
}

/** What failed last. */
export interface ApprovalFailure {
  /** The name of the row whose switch failed, `null` when reading the settings did. */
  switched: UiText | DisplayLine | null;
  error: unknown;
}

/**
 * Carries out the switch of the row `name`. A failure does not tell whether the daemon made the
 * change, as only its reply can be lost, so the settings are read again then.
 *
 * @param change makes the change and returns the settings then in force
 * @param read returns the settings in force
 */
export async function changeApproval(
  name: UiText | DisplayLine,
  change: () => Promise<ApprovalSettingsInfo>,
  read: () => Promise<ApprovalSettingsInfo>
): Promise<ApprovalSettingsState> {
  try {
    return { info: await change(), failure: null };
  } catch (error) {
    const { info } = await readApprovals(read);
    return { info, failure: { switched: name, error } };
  }
}

/** Reads the settings in force. */
export async function readApprovals(
  read: () => Promise<ApprovalSettingsInfo>
): Promise<ApprovalSettingsState> {
  try {
    return { info: await read(), failure: null };
  } catch (error) {
    return { info: null, failure: { switched: null, error } };
  }
}

/**
 * What is known once a read that began at `before` ended, with `now` known by then. Settings that a
 * switch brought meanwhile are newer than the read, so they stay; a switch that failed keeps its
 * line unless that says that the settings are not known, which a read that worked ends.
 */
export function afterApprovalsRead(
  before: ApprovalSettingsState,
  now: ApprovalSettingsState,
  read: ApprovalSettingsState
): ApprovalSettingsState {
  if (now.info !== null && now !== before) {
    return now;
  }
  return now.info !== null && read.info !== null ? { ...now, info: read.info } : read;
}

/** The line of the last failure, `null` without one. It says whether the settings are known now. */
export function approvalFailureLine({ info, failure }: ApprovalSettingsState): UiText | null {
  if (failure === null) {
    return null;
  }
  const { switched, error } = failure;
  const reason = foldedFailureReason(error);
  if (switched === null) {
    return settings.approvalReadFailure(reason);
  }
  // That the settings are not known is said whatever the failure was.
  return info === null
    ? settings.approvalUpdateFailureUnread(switched, reason)
    : commandFailureLine(error, () => settings.approvalUpdateFailure(switched, reason));
}
