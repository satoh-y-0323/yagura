/**
 * Pure decisions behind the Permissions section's approvals: the rows it shows
 * for each gated tool and for the plan review gate, the one line that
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

/** The playbook key of the plan gate, shown as the plan row's id: the gate has no per-item id on the wire. */
export const PLAN_REVIEW_GATE_ID = 'require_approval';

/** {@link PLAN_REVIEW_GATE_ID}, prepared for display. */
export const PLAN_REVIEW_GATE_DISPLAY_ID = sanitizeForDisplay(PLAN_REVIEW_GATE_ID);

const KNOWN_APPROVAL_TOOLS: ReadonlySet<string> = new Set(Object.keys(settings.approvalToolInfo));

/** What one row of the Permissions section's approvals tool list shows. */
export interface ApprovalToolRow {
  /** The tool's wire name. */
  id: string;
  /** `id`, prepared for display. */
  displayId: DisplayLine;
  /** The tool's display name, or its id when this build does not know it. */
  name: UiText | DisplayLine;
  /** What the tool does, `null` for a tool this build does not know. */
  description: UiText | null;
  /** What can happen once the tool runs automatically, `null` when unknown. */
  risk: UiText | null;
  /** Whether this tool currently runs without waiting for approval. */
  autoApprove: boolean;
  /** "Runs automatically" / "Waits for approval". */
  stateLabel: UiText;
  /** Whether the risk line should be shown in its emphasized color. */
  isRiskEmphasized: boolean;
}

/** What the Permissions section's plan-review row shows. */
export interface PlanReviewRow {
  /** Whether a newly created plan currently waits for review before it runs. */
  required: boolean;
  /** "Review first" / "Runs without review". */
  stateLabel: UiText;
  /** What can happen once a plan is not reviewed, `null` while it is. */
  risk: UiText | null;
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

/** Builds one row per tool, in the order the daemon sent them. */
export function approvalToolRows(info: ApprovalSettingsInfo): ApprovalToolRow[] {
  return info.tools.map((tool) => {
    const known = knownToolInfo(tool.tool);
    return {
      id: tool.tool,
      displayId: tool.displayTool,
      name: known?.name ?? tool.displayTool,
      description: known?.description ?? null,
      risk: known?.risk ?? null,
      autoApprove: tool.autoApprove,
      stateLabel: tool.autoApprove
        ? settings.approvalRunsAutomatically
        : settings.approvalWaitsForApproval,
      isRiskEmphasized: tool.autoApprove,
    };
  });
}

/** Builds the plan-review row. Its state is its own, never derived from `tools`. */
export function planReviewRow(info: ApprovalSettingsInfo): PlanReviewRow {
  return info.plansRequireApproval
    ? { required: true, stateLabel: settings.planReviewFirst, risk: null }
    : {
        required: false,
        stateLabel: settings.planRunsWithoutReview,
        risk: settings.planReviewOffRisk,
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

/**
 * The one line a failed switch leaves behind, naming the id, the daemon's
 * reason, and the state the switch stayed in.
 */
export function approvalUpdateFailure(
  id: string,
  reason: DisplayLine,
  wasOn: boolean,
  kind: 'tool' | 'plan'
): UiText {
  const shownId = sanitizeForDisplay(id);
  return kind === 'tool'
    ? settings.approvalToolUpdateFailure(shownId, reason, wasOn)
    : settings.planUpdateFailure(shownId, reason, wasOn);
}
