/**
 * Which column a task stands in and what its card says, from the plan and the
 * window list alone.
 */
import { describe, expect, it } from 'vitest';

import type { PlanTaskInfo, ReportOutcome, TaskReport } from '../ipc/plan-boundary';
import type { TaskReportMark, WindowStatus } from '../ipc/session-boundary';
import { sanitizeForDisplay } from '../display/untrusted-text';
import { listed, plan, task, unknownWindow } from '../test-utils/plans';
import { plans, statusLabels } from '../ui-messages';

import type { BoardWindow } from './plan-board-model';
import {
  TASK_STAGES,
  dependenciesOf,
  progressOf,
  progressPieces,
  stageTasks,
  startsLine,
  taskStateFace,
  waitsForYou,
  type StagedTask,
  type TaskStage,
} from './task-stages';

const REPORTED_AT_S = 1_000;

function report(outcome: ReportOutcome): TaskReport {
  return {
    outcome,
    summary: sanitizeForDisplay('What was done'),
    attachment_id: null,
    reported_at: REPORTED_AT_S,
  };
}

const NONE_SEEN: ReadonlySet<string> = new Set();

function stagedOne(overrides: Partial<PlanTaskInfo>, windows: BoardWindow[]): StagedTask {
  const only = task('only', 0, overrides);
  const stages = stageTasks(plan({ waves: [['only']], tasks: [only] }), windows, NONE_SEEN);
  const [found] = TASK_STAGES.flatMap((stage) => stages[stage]);
  if (found === undefined) {
    throw new Error('the plan should have one task');
  }
  return found;
}

function idsIn(entries: readonly StagedTask[]): string[] {
  return entries.map((entry) => entry.task.task_id);
}

describe('the column of a task', () => {
  const live = [listed('w-task', 'implementer', 'running')];

  it.each<[string, Partial<PlanTaskInfo>, BoardWindow[], TaskStage, string]>([
    ['no window was opened for', {}, live, 'next', 'unstarted'],
    ['has a window at work', { window_id: 'w-task' }, live, 'now', 'window'],
    [
      'has a window whose status is unknown',
      { window_id: 'w-task' },
      [unknownWindow('w-task', 'implementer')],
      'now',
      'window',
    ],
    ['lost its window without a report', { window_id: 'w-task' }, [], 'now', 'closed'],
    [
      'had its program end without a report',
      { window_id: 'w-task' },
      [listed('w-task', 'implementer', 'exited')],
      'now',
      'closed',
    ],
    [
      'lost its window before a daemon start without a report',
      { window_id: null, window_opened: true },
      [],
      'now',
      'closed',
    ],
    [
      'was given a new window after a daemon start',
      { window_id: 'w-task', window_opened: true },
      live,
      'now',
      'window',
    ],
    [
      'failed and lost its window',
      { window_id: 'w-task', report: report('failed') },
      [],
      'now',
      'failed',
    ],
    [
      'succeeded and lost its window',
      { window_id: 'w-task', report: report('succeeded') },
      [],
      'done',
      'succeeded',
    ],
    [
      'reported before a daemon start cleared its window',
      { window_id: null, report: report('succeeded') },
      [],
      'done',
      'succeeded',
    ],
  ])('for one that %s', (_name, overrides, windows, stage, kind) => {
    expect(stagedOne(overrides, windows)).toMatchObject({ stage, state: { kind } });
  });

  it.each<[string, WindowStatus, number | undefined, TaskReportMark['state'], TaskStage]>([
    ['stays done as its last turn runs out', 'running', 900, 'standing', 'done'],
    ['stays done while it rests on its report', 'waiting_input', 1_001, 'standing', 'done'],
    ['stays done when nobody reads the report', 'waiting_input', 1_001, 'no_reader', 'done'],
    [
      'stays done when its last turn began in the second it reported',
      'running',
      1_000.9,
      'standing',
      'done',
    ],
    ['goes back when a later turn runs', 'running', 1_001, 'standing', 'now'],
    ['goes back when it asks for permission', 'waiting_approval', 1_001, 'standing', 'now'],
    ['goes back when it got a new instruction', 'waiting_input', 900, 'instruction', 'now'],
    ['goes back when nothing tells since when it runs', 'running', undefined, 'unknown', 'now'],
  ])('a succeeded task %s', (_name, status, sinceS, state, stage) => {
    const window: BoardWindow = {
      ...listed('w-task', 'implementer', 'idle'),
      detected: status === 'unknown' ? { status, reason: null } : { status },
      taskReport: { seq: 1, state },
      ...(sinceS === undefined ? {} : { statusAtMs: sinceS * 1_000 }),
    };

    expect(stagedOne({ window_id: 'w-task', report: report('succeeded') }, [window]).stage).toBe(
      stage
    );
  });

  it("takes the daemon's order of starting for what is still to come", () => {
    const stages = stageTasks(
      plan({
        waves: [['c', 'a'], ['d'], ['b']],
        tasks: [task('a', 0), task('b', 2), task('c', 0), task('d', 1)],
      }),
      [],
      NONE_SEEN
    );

    expect(idsIn(stages.next)).toEqual(['c', 'a', 'd', 'b']);
  });

  it('leaves out a task a wave names but the plan does not hold', () => {
    const stages = stageTasks(plan({ waves: [['alpha', 'ghost'], ['beta']] }), [], NONE_SEEN);

    expect(idsIn(stages.next)).toEqual(['alpha', 'beta']);
  });
});

describe('what waits for the user', () => {
  function waiting(windowId: string, sinceMs?: number): BoardWindow {
    return {
      ...listed(windowId, windowId, 'waiting_input'),
      ...(sinceMs === undefined ? {} : { statusAtMs: sinceMs }),
    };
  }

  it('comes first in its column, the longest wait on top', () => {
    const ids = ['works', 'late', 'untold', 'early', 'failed'];
    const stages = stageTasks(
      plan({
        waves: [ids],
        tasks: ids.map((id) =>
          task(id, 0, { window_id: id, report: id === 'failed' ? report('failed') : null })
        ),
      }),
      [
        listed('works', 'works', 'running'),
        waiting('late', 2_000),
        waiting('untold'),
        waiting('early', 1_000),
      ],
      NONE_SEEN
    );

    expect(idsIn(stages.now)).toEqual(['early', 'late', 'untold', 'works', 'failed']);
    expect(stages.now.map(waitsForYou)).toEqual([true, true, true, false, false]);
    expect(progressOf(stages)).toEqual({ total: 5, done: 0, underWay: 5, waiting: 3 });
  });

  it('leaves out the one the user has seen and put off, which stands among the others', () => {
    const ids = ['works', 'seen', 'waits'];
    const stages = stageTasks(
      plan({ waves: [ids], tasks: ids.map((id) => task(id, 0, { window_id: id })) }),
      [listed('works', 'works', 'running'), waiting('seen', 1_000), waiting('waits', 2_000)],
      new Set(['seen'])
    );

    expect(idsIn(stages.now)).toEqual(['waits', 'works', 'seen']);
    expect(stages.now.map(waitsForYou)).toEqual([true, false, false]);
    expect(progressOf(stages)).toEqual({ total: 3, done: 0, underWay: 3, waiting: 1 });
  });

  it('is neither a failed task nor one whose window closed', () => {
    expect(
      waitsForYou(
        stagedOne({ window_id: 'w-task', report: report('failed') }, [
          { ...waiting('w-task', 2_000), taskReport: { seq: 1, state: 'standing' } },
        ])
      )
    ).toBe(false);
    expect(waitsForYou(stagedOne({ window_id: 'w-task' }, []))).toBe(false);
  });
});

describe('what a card says', () => {
  it('has a word and an icon of its own for each state but an unstarted one', () => {
    const faces = [
      stagedOne({ window_id: 'w' }, [listed('w', 'w', 'running')]),
      stagedOne({ window_id: 'w' }, []),
      stagedOne({ window_id: 'w', report: report('failed') }, []),
      stagedOne({ window_id: 'w', report: report('succeeded') }, []),
    ].map(({ state }) => taskStateFace(state));

    expect(new Set(faces.map((face) => face?.text)).size).toBe(faces.length);
    expect(new Set(faces.map((face) => face?.icon)).size).toBe(faces.length);
    expect(taskStateFace(stagedOne({}, []).state)).toBeNull();
  });

  it('tells a wait for an answer from one for a permission by the word alone', () => {
    const [permission, answer] = [{}, { wants_answer: true as const }].map((told) => {
      const window: BoardWindow = {
        ...listed('w', 'w', 'waiting_approval'),
        statusDetail: { seq: 1, kind: 'none', ...told },
      };
      const { state } = stagedOne({ window_id: 'w' }, [window]);
      return { face: taskStateFace(state), lit: waitsForYou({ state }) };
    });
    expect(permission?.face?.text).toBe(statusLabels.waiting_approval);
    expect(answer?.face?.text).toBe(statusLabels.waiting_answer);
    expect(answer?.face?.icon).toBe(permission?.face?.icon);
    expect([permission?.lit, answer?.lit]).toEqual([true, true]);
  });

  it('names by title the first unfinished task it starts after and counts the rest', () => {
    const last = task('last', 1, { depends_on: ['done', 'first', 'second'] });
    const detail = plan({
      waves: [['done', 'first', 'second'], ['last']],
      tasks: [
        task('done', 0, { report: report('succeeded') }),
        task('first', 0),
        task('second', 0),
        last,
      ],
    });
    const stages = stageTasks(detail, [], NONE_SEEN);

    expect(startsLine(last, stages, { isPending: true, isRefused: false })).toBe(
      plans.startsAfter(sanitizeForDisplay('Task first'), 1)
    );
    expect(dependenciesOf(last, stages).map(({ isDone }) => isDone)).toEqual([true, false, false]);
  });

  it('says what an unstarted task waits for when no other task holds it', () => {
    const free = task('free', 0);
    const stages = stageTasks(plan({ waves: [['free']], tasks: [free] }), [], NONE_SEEN);

    const says = (isPending: boolean, isRefused: boolean): string =>
      startsLine(free, stages, { isPending, isRefused });
    expect(says(true, false)).toBe(plans.startsOnApproval);
    expect(says(false, false)).toBe(plans.startsAnyTime);
    expect([says(true, true), says(false, true)]).toEqual([
      plans.startsRefused,
      plans.startsRefused,
    ]);
  });
});

describe('the progress bar', () => {
  it('has a piece for each task, in the order done, waiting, working, still to come', () => {
    expect(
      progressPieces({ total: 5, done: 2, underWay: 2, waiting: 1 }).map(({ kind }) => kind)
    ).toEqual(['done', 'done', 'waiting', 'working', 'next']);
    expect(progressPieces({ total: 30, done: 0, underWay: 0, waiting: 0 })).toHaveLength(30);
  });

  it('has one piece for each kind once single tasks would be too small to tell', () => {
    expect(progressPieces({ total: 256, done: 200, underWay: 6, waiting: 0 })).toEqual([
      { kind: 'done', count: 200 },
      { kind: 'working', count: 6 },
      { kind: 'next', count: 50 },
    ]);
  });
});
