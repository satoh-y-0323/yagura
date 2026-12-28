/**
 * What the user has seen of the plans that wait for their approval. An owner may rewrite such a
 * plan at any time, and the approval covers whatever it says by then, so the Board tells which
 * tasks differ from the ones that were looked at. Once a plan is approved the daemon marks its
 * later changes itself. No IPC, no DOM.
 */
import type { DisplayLine } from '../display/untrusted-text';
import type { PlanInfo, PlanTaskInfo, ReviewMark } from '../ipc/plan-boundary';

interface SeenTask {
  title: DisplayLine;
  /** Everything about the task that is compared, as one text. */
  content: string;
}

type SeenTasks = ReadonlyMap<string, SeenTask>;

/** The tasks seen of each plan that waits for approval, by plan id. Each change returns a new value. */
export type SeenPlans = ReadonlyMap<string, SeenTasks>;

/** How a plan differs from what the user has seen of it. */
export interface PlanRewrite {
  /** The tasks added or changed, by task id. */
  marks: Readonly<Record<string, ReviewMark>>;
  /** The titles of the tasks that are gone. */
  removed: readonly DisplayLine[];
}

export const NO_REWRITE: PlanRewrite = { marks: {}, removed: [] };

/**
 * What the plan's owner decides about a task. The user's own assignment is no news to them, and
 * nor is what comes out of the role table. A text kept as an attachment never changes, so its id
 * stands for it.
 */
function seenTask(task: PlanTaskInfo): SeenTask {
  return {
    title: task.title,
    content: JSON.stringify([
      task.title,
      task.role,
      task.depends_on,
      task.writes,
      task.parent,
      task.instruction?.raw ?? null,
      task.instruction_attachment_id,
    ]),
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

/** What was seen once the user opened the details of a task of `plan`. */
export function lookAtTask(seen: SeenPlans, plan: PlanInfo, taskId: string): SeenPlans {
  const tasks = seen.get(plan.plan_id);
  const task = plan.tasks.find((entry) => entry.task_id === taskId);
  return tasks === undefined || task === undefined
    ? seen
    : withPlan(seen, plan.plan_id, new Map(tasks).set(taskId, seenTask(task)));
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
  const marks = plan.tasks.flatMap((task): [string, ReviewMark][] => {
    const last = before.get(task.task_id);
    if (last === undefined) {
      return [[task.task_id, 'new']];
    }
    return last.content === seenTask(task).content ? [] : [[task.task_id, 'changed']];
  });
  const left = new Set(plan.tasks.map((task) => task.task_id));
  return {
    // fromEntries defines own properties, so a task id such as `__proto__` stays a plain key.
    marks: Object.fromEntries(marks),
    removed: [...before].flatMap(([taskId, { title }]) => (left.has(taskId) ? [] : [title])),
  };
}
