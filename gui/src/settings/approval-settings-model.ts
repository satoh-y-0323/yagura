/**
 * Pure decisions behind the Permissions section's approvals: the rows it shows
 * for each gated tool and for new plans, the one line that
 * explains why the switches are frozen, and the line a failed switch leaves
 * behind. No IPC, no DOM: the component renders these values and hands the
 * switch back to its caller.
 */
import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
import type { UiText } from '../display/ui-text';
import type { ApprovalSettingsInfo } from '../ipc/session-client';
import { settings } from '../ui-messages';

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

/** How a switch ended. */
export interface ApprovalChange {
  /** The settings in force as last read, `null` when that is not known. */
  info: ApprovalSettingsInfo | null;
  /** What the switch failed with, `null` when it did not. */
  failure: { error: unknown } | null;
}

/**
 * Carries out one switch. A failure does not tell whether the daemon made the change, as only its
 * reply can be lost, so the settings are read again then.
 *
 * @param change makes the change and returns the settings then in force
 * @param read returns the settings in force
 */
export async function changeApproval(
  change: () => Promise<ApprovalSettingsInfo>,
  read: () => Promise<ApprovalSettingsInfo>
): Promise<ApprovalChange> {
  try {
    return { info: await change(), failure: null };
  } catch (error) {
    try {
      return { info: await read(), failure: { error } };
    } catch {
      return { info: null, failure: { error } };
    }
  }
}

/**
 * The one line a failed switch leaves behind, naming the row and the daemon's reason.
 *
 * @param isKnown whether the settings could be read again after it
 */
export function approvalUpdateFailure(
  name: UiText | DisplayLine,
  reason: DisplayLine,
  isKnown: boolean
): UiText {
  return isKnown
    ? settings.approvalUpdateFailure(name, reason)
    : settings.approvalUpdateFailureUnread(name, reason);
}
