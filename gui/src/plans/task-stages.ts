/**
 * Which column of the board each task of a plan stands in -- under way, still to
 * come or done -- and what its card says. Decided from the plan and the GUI's
 * window list alone, so a card moves with its window without the plan being
 * read again.
 */
import type { UiText } from '../display/ui-text';
import type { IconName } from '../icons/icon-paths';
import type { PlanInfo, PlanTaskInfo, ReportOutcome } from '../ipc/plan-boundary';
import { shownStatusOf, statusBehind, type ShownStatus } from '../shown-status';
import { STATUS_PRESENTATION } from '../status-presentation';
import { callsYou } from '../status-tone';
import { waitBeganAtMs } from '../stores/window-registry';
import { describeStatus, plans } from '../ui-messages';
import {
  liveEntry,
  resolveBoardWindow,
  type BoardWindow,
  type BoardWindowState,
} from './plan-board-model';

/** The columns of the board, in the order they are drawn. */
export const TASK_STAGES = ['now', 'next', 'done'] as const;

export type TaskStage = (typeof TASK_STAGES)[number];

/** What a card says of its task. */
export type TaskState =
  /**
   * Its window is open: the window's own status, as it is shown. `needsYou` lights the card, and
   * is false once the user has seen the wait and put it off.
   */
  | { kind: 'window'; status: ShownStatus; needsYou: boolean }
  /** It reported that it failed, and nothing was started again since. */
  | { kind: 'failed' }
  /** Its window is gone and it never reported. */
  | { kind: 'closed' }
  /** No window was opened for it yet. */
  | { kind: 'unstarted' }
  /** It reported that it succeeded. */
  | { kind: 'succeeded' };

/** One task as the board draws it. */
export interface StagedTask {
  task: PlanTaskInfo;
  stage: TaskStage;
  state: TaskState;
  window: BoardWindowState;
  /** When its window began to wait for the user, `null` when it does not or nothing told. */
  waitBeganAt: number | null;
}

/** The tasks of a plan by column. */
export type StagedTasks = Readonly<Record<TaskStage, readonly StagedTask[]>>;

/**
 * Whether the window works on the task again after its report. A new instruction
 * says so by itself. Otherwise only a turn that began later than the report does:
 * a task reports from inside a turn, which goes on for a moment after it. The
 * report is dated to the second, so a turn is later only from the next one on.
 */
function hasGoneOnSince(reportedAtS: number, window: BoardWindow): boolean {
  if (window.taskReport?.state === 'instruction') {
    return true;
  }
  switch (window.detected.status) {
    case 'waiting_approval':
      return true;
    case 'running':
      return window.statusAtMs === undefined || window.statusAtMs >= (reportedAtS + 1) * 1000;
    default:
      return false;
  }
}

function stateOf(
  task: PlanTaskInfo,
  window: BoardWindow | null,
  seen: ReadonlySet<string>
): TaskState {
  const { report } = task;
  if (report !== null && (window === null || !hasGoneOnSince(report.reported_at, window))) {
    return { kind: report.outcome };
  }
  if (window !== null) {
    return { kind: 'window', status: shownStatusOf(window), needsYou: callsYou(window, seen) };
  }
  // The daemon forgets the id of a window that is gone when it starts, not that there was one.
  return { kind: task.window_id !== null || task.window_opened ? 'closed' : 'unstarted' };
}

function stageOf(state: TaskState): TaskStage {
  switch (state.kind) {
    case 'unstarted':
      return 'next';
    case 'succeeded':
      return 'done';
    case 'window':
    case 'failed':
    case 'closed':
      return 'now';
  }
}

/** Whether the task's window waits for the user, which is all that lights a card. */
export function waitsForYou({ state }: Pick<StagedTask, 'state'>): boolean {
  return state.kind === 'window' && state.needsYou;
}

/**
 * The tasks of `plan` by column. Each column has them in the order they start
 * in, which is the daemon's own order of waves; under way, the ones that wait
 * for the user come first, the longest wait on top.
 *
 * @param seen the windows the user has seen and put off, as `observeSeenWindows` decides them.
 */
export function stageTasks(
  plan: PlanInfo,
  windows: readonly BoardWindow[],
  seen: ReadonlySet<string>
): StagedTasks {
  const taskById = new Map(plan.tasks.map((task) => [task.task_id, task]));
  const staged = plan.waves.flat().flatMap((taskId): StagedTask[] => {
    const task = taskById.get(taskId);
    if (task === undefined) {
      return [];
    }
    const entry = liveEntry(windows, task.window_id);
    const state = stateOf(task, entry, seen);
    const isWaiting = entry !== null && waitsForYou({ state });
    return [
      {
        task,
        stage: stageOf(state),
        state,
        window: resolveBoardWindow(windows, task.window_id),
        waitBeganAt: isWaiting ? waitBeganAtMs(entry) : null,
      },
    ];
  });
  const at = (stage: TaskStage): StagedTask[] => staged.filter((entry) => entry.stage === stage);
  const now = at('now');
  // A wait whose start is not told may have just begun, so it goes below the others.
  const beganAt = (entry: StagedTask): number => entry.waitBeganAt ?? Number.MAX_SAFE_INTEGER;
  return {
    now: [
      ...now.filter(waitsForYou).sort((a, b) => beganAt(a) - beganAt(b)),
      ...now.filter((entry) => !waitsForYou(entry)),
    ],
    next: at('next'),
    done: at('done'),
  };
}

/** One task another one starts after. */
export interface TaskDependency {
  task: PlanTaskInfo;
  isDone: boolean;
}

/** The tasks `task` starts after, in the order the plan names them. */
export function dependenciesOf(task: PlanTaskInfo, stages: StagedTasks): TaskDependency[] {
  const all = TASK_STAGES.flatMap((stage) => stages[stage]);
  return task.depends_on.flatMap((taskId) => {
    const found = all.find((entry) => entry.task.task_id === taskId);
    return found === undefined ? [] : [{ task: found.task, isDone: found.stage === 'done' }];
  });
}

/** An icon and the words that go with it. */
export interface TaskStateFace {
  icon: IconName;
  text: UiText;
}

/** How the outcome of a report is shown, on a card and beside the report. */
export function reportFace(outcome: ReportOutcome): TaskStateFace {
  return outcome === 'succeeded'
    ? { icon: 'circle-check', text: plans.reportSucceeded }
    : { icon: 'triangle-exclamation-point', text: plans.reportFailed };
}

/** How a state is shown; `null` for an unstarted task, which says what it waits for instead. */
export function taskStateFace(state: TaskState): TaskStateFace | null {
  switch (state.kind) {
    case 'window': {
      const { icon } = STATUS_PRESENTATION[statusBehind(state.status)];
      return { icon, text: describeStatus(state.status) };
    }
    case 'failed':
    case 'succeeded':
      return reportFace(state.kind);
    case 'closed':
      return { icon: STATUS_PRESENTATION.exited.icon, text: plans.taskWindowClosed };
    case 'unstarted':
      return null;
  }
}

/**
 * What an unstarted task waits for: a profile that can take it when `isRefused` tells that its
 * window would not open, else the first task that is not done yet and how many more, else the
 * approval of the plan, else nothing but its owner.
 */
export function startsLine(
  task: PlanTaskInfo,
  stages: StagedTasks,
  { isPending, isRefused }: { isPending: boolean; isRefused: boolean }
): UiText {
  if (isRefused) {
    return plans.startsRefused;
  }
  const [first, ...more] = dependenciesOf(task, stages).filter(({ isDone }) => !isDone);
  if (first !== undefined) {
    return plans.startsAfter(first.task.title, more.length);
  }
  return isPending ? plans.startsOnApproval : plans.startsAnyTime;
}

/** How far a plan is. */
export interface PlanProgress {
  total: number;
  done: number;
  /** The tasks under way, the ones that wait for the user included. */
  underWay: number;
  waiting: number;
}

export function progressOf(stages: StagedTasks): PlanProgress {
  return {
    total: stages.now.length + stages.next.length + stages.done.length,
    done: stages.done.length,
    underWay: stages.now.length,
    waiting: stages.now.filter(waitsForYou).length,
  };
}

/** A piece of the progress bar: `count` tasks of one kind. */
export interface ProgressPiece {
  kind: 'done' | 'waiting' | 'working' | 'next';
  count: number;
}

/** Up to this many tasks each has a piece of its own that can still be told from the next. */
const MOST_SINGLE_PIECES = 40;

/** Whether a piece of the progress bar stands for all tasks of its kind, as wide as their share. */
export function isProgressGrouped({ total }: PlanProgress): boolean {
  return total > MOST_SINGLE_PIECES;
}

/** The pieces of the progress bar, left to right; one for each kind where the tasks are too many. */
export function progressPieces(progress: PlanProgress): ProgressPiece[] {
  const { total, done, underWay, waiting } = progress;
  const kinds: ProgressPiece[] = [
    { kind: 'done', count: done },
    { kind: 'waiting', count: waiting },
    { kind: 'working', count: underWay - waiting },
    { kind: 'next', count: total - done - underWay },
  ];
  return isProgressGrouped(progress)
    ? kinds.filter(({ count }) => count > 0)
    : kinds.flatMap(({ kind, count }) => Array.from({ length: count }, () => ({ kind, count: 1 })));
}
