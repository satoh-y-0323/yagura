/**
 * What the user has seen of the plans that wait for their approval. An owner may rewrite such a
 * plan at any time, and the approval covers whatever it says by then, so the Board tells which
 * tasks differ from the ones that were looked at. Once a plan is approved the daemon marks its
 * later changes itself. No IPC, no DOM.
 */
import type { DisplayLine } from '../display/untrusted-text';
import type { AgentText, PlanInfo, PlanTaskInfo, ReviewMark } from '../ipc/plan-boundary';
import { readingSourceOf, type ReadingSource } from './reading-pane-model';

interface SeenTask {
  title: DisplayLine;
  /** What the details of the task tell, as one text; `null` for one to be looked at again. */
  content: string | null;
  /** The user's own assignment, as one text. */
  user: string;
  /** The instruction, as one text: the details only lead to it. */
  instruction: string;
}

type SeenTasks = ReadonlyMap<string, SeenTask>;

/** The tasks seen of each plan that waits for approval, by plan id. Each change returns a new value. */
export type SeenPlans = ReadonlyMap<string, SeenTasks>;

/** How a plan differs from what the user has seen of it. */
export interface PlanRewrite {
  /** The tasks added or changed, by task id. */
  marks: Readonly<Record<string, ReviewMark>>;
  /** Those of the changed tasks whose instruction is not the one seen. */
  instructions: ReadonlySet<string>;
  /** The titles of the tasks that are gone. */
  removed: readonly DisplayLine[];
}

export const NO_REWRITE: PlanRewrite = { marks: {}, instructions: new Set(), removed: [] };

/** A text kept as an attachment never changes, so its id stands for it. */
function instructionText(source: ReadingSource | null): string {
  if (source === null) {
    return '';
  }
  const parts = (text: AgentText | null, id: string | null): string =>
    JSON.stringify([text?.raw ?? null, id]);
  return source.kind === 'inline'
    ? parts(source.text, null)
    : parts(source.note, source.attachmentId);
}

const instructionOf = (task: PlanTaskInfo): string =>
  instructionText(readingSourceOf(task, 'instruction'));

const userAssignmentOf = ({ user }: PlanTaskInfo): string =>
  JSON.stringify(user === null ? null : [user.profile, user.model, user.effort]);

/** What comes out of the role table is left out: the plan's owner does not decide it. */
function seenTask(task: PlanTaskInfo): SeenTask {
  return {
    title: task.title,
    content: JSON.stringify([task.title, task.role, task.depends_on, task.writes, task.parent]),
    user: userAssignmentOf(task),
    instruction: instructionOf(task),
  };
}

function withPlan(seen: SeenPlans, planId: string, tasks: SeenTasks): SeenPlans {
  return new Map(seen).set(planId, tasks);
}

/** What was seen once `plan` is on the screen: the first look is at all of it. */
export function lookAtPlan(seen: SeenPlans, plan: PlanInfo): SeenPlans {
  return plan.review !== 'pending' || seen.has(plan.plan_id)
    ? seen
    : withPlan(
        seen,
        plan.plan_id,
        new Map(plan.tasks.map((task) => [task.task_id, seenTask(task)]))
      );
}

/** `seen` with what `change` makes of one task seen of the plan; unchanged when it was not seen. */
function withSeenTask(
  seen: SeenPlans,
  planId: string,
  taskId: string,
  change: (last: SeenTask) => SeenTask
): SeenPlans {
  const tasks = seen.get(planId);
  const last = tasks?.get(taskId);
  return tasks === undefined || last === undefined
    ? seen
    : withPlan(seen, planId, new Map(tasks).set(taskId, change(last)));
}

/**
 * What was seen once the user opened the details of a task of `plan`. A changed instruction is
 * seen only once it is read ({@link lookAtInstruction}).
 */
export function lookAtTask(seen: SeenPlans, plan: PlanInfo, taskId: string): SeenPlans {
  const tasks = seen.get(plan.plan_id);
  const task = plan.tasks.find((entry) => entry.task_id === taskId);
  if (tasks === undefined || task === undefined) {
    return seen;
  }
  const now = seenTask(task);
  const last = tasks.get(taskId);
  const instruction =
    last === undefined || !task.has_instruction ? now.instruction : last.instruction;
  return withPlan(seen, plan.plan_id, new Map(tasks).set(taskId, { ...now, instruction }));
}

/** What was seen once `source`, the instruction of a task, is on the screen. */
export function lookAtInstruction(
  seen: SeenPlans,
  planId: string,
  taskId: string,
  source: ReadingSource
): SeenPlans {
  return withSeenTask(seen, planId, taskId, (last) => ({
    ...last,
    instruction: instructionText(source),
  }));
}

/** What was seen once the user's own change of an assignment is stored, which gave `plan`. */
export function assignByUser(seen: SeenPlans, plan: PlanInfo, taskId: string): SeenPlans {
  const task = plan.tasks.find((entry) => entry.task_id === taskId);
  return task === undefined
    ? seen
    : withSeenTask(seen, plan.plan_id, taskId, (last) => ({
        ...last,
        user: userAssignmentOf(task),
      }));
}

/**
 * Has the user look at `taskIds` again, whatever they hold by then: an unapplied edit of theirs
 * ended with each, and a task that comes back does not have it.
 */
export function lookAgainAt(
  seen: SeenPlans,
  planId: string,
  taskIds: readonly string[]
): SeenPlans {
  return taskIds.reduce(
    (now, taskId) => withSeenTask(now, planId, taskId, (last) => ({ ...last, content: null })),
    seen
  );
}

/** `seen` without the plans that `keep` refuses. */
export function pruneSeenPlans(seen: SeenPlans, keep: (planId: string) => boolean): SeenPlans {
  const kept = [...seen].filter(([planId]) => keep(planId));
  return kept.length === seen.size ? seen : new Map(kept);
}

/** How `plan` differs from what was seen of it; {@link NO_REWRITE} unless it waits for approval. */
export function rewriteSince(seen: SeenPlans, plan: PlanInfo): PlanRewrite {
  const before = seen.get(plan.plan_id);
  if (before === undefined || plan.review !== 'pending') {
    return NO_REWRITE;
  }
  const instructions = new Set<string>();
  const marks = plan.tasks.flatMap((task): [string, ReviewMark][] => {
    const last = before.get(task.task_id);
    if (last === undefined) {
      return [[task.task_id, 'new']];
    }
    const now = seenTask(task);
    if (last.instruction !== now.instruction) {
      instructions.add(task.task_id);
    } else if (last.content === now.content && last.user === now.user) {
      return [];
    }
    return [[task.task_id, 'changed']];
  });
  const left = new Set(plan.tasks.map((task) => task.task_id));
  return {
    // fromEntries defines own properties, so a task id such as `__proto__` stays a plain key.
    marks: Object.fromEntries(marks),
    instructions,
    removed: [...before].flatMap(([taskId, { title }]) => (left.has(taskId) ? [] : [title])),
  };
}
