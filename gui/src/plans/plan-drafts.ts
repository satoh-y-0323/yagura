/**
 * Unapplied assignment edits, held outside the plans page so that closing the
 * page or switching plans keeps them. Keyed by plan and task,
 * so the same task id in two plans never mixes. A draft exists only while it
 * differs from its task in the plan as last read ({@link isUnappliedDraft}), so
 * the approval gate and the unapplied marks read one rule; a plan holding
 * drafts is read again whenever the shell learns it may have changed
 * ({@link plansToSettle}). The shell holds the drafts as one immutable value.
 * No IPC, no DOM.
 */
import type { PlanInfo, PlanTaskInfo } from '../ipc/plan-boundary';
import {
  isUnappliedDraft,
  sameEditorFields,
  type EditorFields,
  type PlanBoardEvent,
} from './plan-board-model';

export { isUnappliedDraft };

/** Every unapplied edit. Treated as immutable: each change returns a new value. */
export interface PlanDrafts {
  /** Each plan's drafts by task id; a plan with no draft has no entry. */
  readonly byPlan: ReadonlyMap<string, ReadonlyMap<string, EditorFields>>;
}

const NO_TASKS: ReadonlyMap<string, EditorFields> = new Map();

function tasksOf(drafts: PlanDrafts, planId: string): ReadonlyMap<string, EditorFields> {
  return drafts.byPlan.get(planId) ?? NO_TASKS;
}

function withPlan(
  drafts: PlanDrafts,
  planId: string,
  tasks: ReadonlyMap<string, EditorFields>
): PlanDrafts {
  const next = new Map(drafts.byPlan);
  if (tasks.size === 0) {
    next.delete(planId);
  } else {
    next.set(planId, tasks);
  }
  return { byPlan: next };
}

function withTask(
  drafts: PlanDrafts,
  planId: string,
  taskId: string,
  fields: EditorFields | null
): PlanDrafts {
  const current = tasksOf(drafts, planId);
  if (fields === null && !current.has(taskId)) {
    return drafts;
  }
  const tasks = new Map(current);
  if (fields === null) {
    tasks.delete(taskId);
  } else {
    tasks.set(taskId, fields);
  }
  return withPlan(drafts, planId, tasks);
}

/** No drafts at all. */
export function emptyPlanDrafts(): PlanDrafts {
  return { byPlan: new Map() };
}

/**
 * The drafts after `task` of `planId` was edited to `fields`. An edit that
 * reads the same as what the task shows leaves the task with no draft.
 */
export function putPlanDraft(
  drafts: PlanDrafts,
  planId: string,
  task: PlanTaskInfo,
  fields: EditorFields
): PlanDrafts {
  return withTask(drafts, planId, task.task_id, isUnappliedDraft(task, fields) ? fields : null);
}

/** The drafts without the task's draft: a Discard, or a Clear that succeeded. */
export function discardPlanDraft(drafts: PlanDrafts, planId: string, taskId: string): PlanDrafts {
  return withTask(drafts, planId, taskId, null);
}

/**
 * The drafts once an apply of `sent` succeeded. The draft ends only when it
 * still reads the same as `sent`, so an edit made after the apply began stays.
 */
export function settlePlanDraft(
  drafts: PlanDrafts,
  planId: string,
  taskId: string,
  sent: EditorFields
): PlanDrafts {
  const draft = tasksOf(drafts, planId).get(taskId);
  return draft !== undefined && sameEditorFields(draft, sent)
    ? withTask(drafts, planId, taskId, null)
    : drafts;
}

/**
 * The drafts once `plan` was read: its drafts of a task it no longer has, or
 * of a task that now shows the drafted value, end. Other plans are untouched.
 */
export function settleReadPlan(drafts: PlanDrafts, plan: PlanInfo): PlanDrafts {
  const current = tasksOf(drafts, plan.plan_id);
  if (current.size === 0) {
    return drafts;
  }
  const taskById = new Map(plan.tasks.map((task) => [task.task_id, task]));
  const kept = [...current].filter(([taskId, draft]) => {
    const task = taskById.get(taskId);
    return task !== undefined && isUnappliedDraft(task, draft);
  });
  return kept.length === current.size ? drafts : withPlan(drafts, plan.plan_id, new Map(kept));
}

/** The tasks whose drafts end with this read of `plan` because it does not have them any more. */
export function draftsWithoutTask(drafts: PlanDrafts, plan: PlanInfo): string[] {
  const has = new Set(plan.tasks.map((task) => task.task_id));
  return [...tasksOf(drafts, plan.plan_id).keys()].filter((taskId) => !has.has(taskId));
}

/**
 * The drafts without those of a plan not in `planIds` (the ids the plan list
 * now holds), whether or not the plan was ever read.
 */
export function prunePlanDrafts(drafts: PlanDrafts, planIds: ReadonlySet<string>): PlanDrafts {
  const kept = [...drafts.byPlan].filter(([planId]) => planIds.has(planId));
  return kept.length === drafts.byPlan.size ? drafts : { byPlan: new Map(kept) };
}

/** The drafts of `planId` by task id, as the approval gate and the editors read them. */
export function planDraftsOf(
  drafts: PlanDrafts,
  planId: string
): Readonly<Record<string, EditorFields>> {
  // fromEntries defines own properties, so a task id such as `__proto__` stays a plain key.
  return Object.fromEntries(tasksOf(drafts, planId));
}

/** The plans holding an unapplied edit, for the plan list's rows and the Board button's mark. */
export function plansWithUnapplied(drafts: PlanDrafts): ReadonlySet<string> {
  return new Set(drafts.byPlan.keys());
}

/**
 * What may have changed a plan's current value, as far as its drafts go: a
 * board event, or a registration after which pushes may have been missed.
 */
export type PlanDraftEvent = PlanBoardEvent | { kind: 'resubscribed' };

/**
 * The plans holding drafts that `event` may have changed, in draft order; the
 * shell reads each so that a draft now matching the current value ends.
 */
export function plansToSettle(event: PlanDraftEvent, drafts: PlanDrafts): string[] {
  switch (event.kind) {
    case 'plan-changed':
      return drafts.byPlan.has(event.planId) ? [event.planId] : [];
    case 'roles-saved':
    case 'resubscribed':
      return [...drafts.byPlan.keys()];
    case 'window-list-changed':
      return [];
  }
}
