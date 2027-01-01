/** Plans, their tasks and the windows they name, as the daemon's answers are read. */
import type { PlanInfo, PlanSummary, PlanTaskInfo, TaskAssignment } from '../ipc/plan-boundary';
import { foldExternalText, formatCommandLine, sanitizeForDisplay } from '../display/untrusted-text';
import type { WindowStatus } from '../ipc/session-boundary';
import type { ProfileEntry, ProfileLimit } from '../ipc/session-client';
import type { BoardWindow } from '../plans/plan-board-model';

export function listed(
  windowId: string,
  name: string,
  status: Exclude<WindowStatus, 'unknown'>
): BoardWindow {
  return { windowId, displayName: sanitizeForDisplay(name), detected: { status } };
}

export function unknownWindow(windowId: string, name: string): BoardWindow {
  return {
    windowId,
    displayName: sanitizeForDisplay(name),
    detected: { status: 'unknown', reason: null },
  };
}

export const CLAUDE: TaskAssignment = { profile: 'claude', model: 'opus', effort: 'high' };

export function task(
  taskId: string,
  wave: number,
  overrides: Partial<PlanTaskInfo> = {}
): PlanTaskInfo {
  return {
    task_id: taskId,
    title: sanitizeForDisplay(`Task ${taskId}`),
    role: null,
    depends_on: [],
    writes: [],
    wave,
    parent: null,
    user: null,
    resolved: { source: 'parent', assignment: CLAUDE },
    window_id: null,
    window_opened: false,
    report: null,
    review_mark: null,
    has_instruction: false,
    instruction: null,
    instruction_attachment_id: null,
    ...overrides,
  };
}

export function plan(overrides: Partial<PlanInfo> = {}): PlanInfo {
  return {
    plan_id: 'plan-a',
    title: sanitizeForDisplay('Ship the ledger'),
    cwd: 'C:\\work\\repo',
    owner_window: 'w-owner',
    waves: [['alpha'], ['beta']],
    tasks: [task('alpha', 0), task('beta', 1, { depends_on: ['alpha'] })],
    roles_warning: null,
    review: null,
    version: 0,
    ...overrides,
  };
}

export function planSummary(planId: string, overrides: Partial<PlanSummary> = {}): PlanSummary {
  return {
    plan_id: planId,
    title: sanitizeForDisplay(`Plan ${planId}`),
    owner_window: 'w-owner',
    task_count: 2,
    review: null,
    unseen_changes: false,
    ticket_ref: null,
    ...overrides,
  };
}

/** A launch profile that cannot take what `limits` names. */
export function launchProfile(id: string, limits: ProfileLimit['capability'][]): ProfileEntry {
  return {
    id,
    displayId: sanitizeForDisplay(id),
    displayName: sanitizeForDisplay(`${id} name`),
    displayDetection: null,
    displayDetectionWarning: null,
    cwd: null,
    displayCommand: formatCommandLine([id]),
    available: true,
    reason: null,
    unavailableKind: null,
    guidance: null,
    model: null,
    effort: null,
    enabled: true,
    takesRole: true,
    takesLaunchPrompt: true,
    limits: limits.map((capability) => ({
      capability,
      reason: foldExternalText(`the ${capability} cannot pass a .cmd file unchanged`),
      guidance: {
        text: foldExternalText('Use the WSL profile.'),
        command: null,
        displayCommand: null,
        url: null,
        displayUrl: null,
      },
    })),
  };
}
