/** What of a plan that waits for approval is told as rewritten since the user looked at it. */
import { describe, expect, it } from 'vitest';

import {
  formatDocumentBlock,
  formatPathForDisplay,
  sanitizeForDisplay,
} from '../display/untrusted-text';
import type { AgentText, PlanInfo, PlanTaskInfo } from '../ipc/plan-boundary';
import { CLAUDE, plan, task } from '../test-utils/plans';

import { readingSourceOf } from './reading-pane-model';
import {
  NO_REWRITE,
  assignByUser,
  lookAgainAt,
  lookAtInstruction,
  lookAtPlan,
  lookAtTask,
  pruneSeenPlans,
  rewriteSince,
  type SeenPlans,
} from './seen-plans';

const NOTHING: SeenPlans = new Map();

function waiting(tasks: PlanTaskInfo[], overrides: Partial<PlanInfo> = {}): PlanInfo {
  return plan({
    review: 'pending',
    waves: [tasks.map(({ task_id: id }) => id)],
    tasks,
    ...overrides,
  });
}

function instruction(raw: string): AgentText {
  return { raw, shown: formatDocumentBlock(raw) };
}

const looked = waiting([task('alpha', 0), task('beta', 0)]);
const seen = lookAtPlan(NOTHING, looked);

describe('a plan rewritten since the user looked at it', () => {
  it.each<[string, Partial<PlanTaskInfo>]>([
    ['name', { title: sanitizeForDisplay('Another name') }],
    ['role', { role: sanitizeForDisplay('tester') }],
    ['files', { writes: [formatPathForDisplay('src/a.ts')] }],
    ['dependencies', { depends_on: ['beta'] }],
    ['proposed profile', { parent: CLAUDE }],
  ])('tells a task whose %s changed', (_what, change) => {
    const next = waiting([task('alpha', 0, change), task('beta', 0)]);

    expect(rewriteSince(seen, next)).toEqual({ ...NO_REWRITE, marks: { alpha: 'changed' } });
  });

  it('tells no change of the owner, the order or what the role table gives', () => {
    const next = waiting(
      [task('beta', 0), task('alpha', 0, { resolved: { source: 'unassigned', assignment: null } })],
      { owner_window: 'w-other', version: 1 }
    );

    expect(rewriteSince(seen, next)).toEqual(NO_REWRITE);
  });

  it("tells when the user's own assignment is gone, and not when they change it themselves", () => {
    const own = { user: CLAUDE, resolved: { source: 'user', assignment: CLAUDE } } as const;
    const assigned = waiting([task('alpha', 0, own), task('beta', 0)]);
    const applied = assignByUser(seen, assigned, 'alpha');
    expect(rewriteSince(applied, assigned)).toEqual(NO_REWRITE);

    // Taken out and put back by the owner, a task has no assignment by the user.
    expect(rewriteSince(applied, looked).marks).toEqual({ alpha: 'changed' });
    expect(rewriteSince(assignByUser(applied, looked, 'alpha'), looked)).toEqual(NO_REWRITE);
  });

  it('keeps telling what else changed when the user changes the assignment', () => {
    const next = waiting([
      task('alpha', 0, { depends_on: ['beta'], user: CLAUDE }),
      task('beta', 0),
    ]);

    expect(rewriteSince(assignByUser(seen, next, 'alpha'), next).marks).toEqual({
      alpha: 'changed',
    });
  });

  it('tells a task that came back without the unapplied edit it had', () => {
    const again = lookAgainAt(seen, looked.plan_id, ['alpha', 'never-seen']);

    expect(rewriteSince(again, waiting([task('beta', 0)])).removed).toHaveLength(1);
    expect(rewriteSince(again, looked).marks).toEqual({ alpha: 'changed' });
    expect(rewriteSince(lookAtTask(again, looked, 'alpha'), looked)).toEqual(NO_REWRITE);
  });

  it.each<[string, Partial<PlanTaskInfo>]>([
    ['text', { instruction: instruction('Do it') }],
    ['attachment', { instruction_attachment_id: 'a-1' }],
    ['note', { instruction: instruction('Read this'), instruction_attachment_id: 'a-0' }],
  ])('tells an instruction with another %s until it is read', (_what, change) => {
    const first = waiting([
      task('alpha', 0, { has_instruction: true, instruction_attachment_id: 'a-0' }),
    ]);
    const next = waiting([
      task('alpha', 0, { has_instruction: true, ...change, depends_on: ['x'] }),
    ]);
    const told = { ...NO_REWRITE, marks: { alpha: 'changed' }, instructions: new Set(['alpha']) };

    const detailed = lookAtTask(lookAtPlan(NOTHING, first), next, 'alpha');
    expect(rewriteSince(detailed, next)).toEqual(told);

    const read = (from: PlanInfo): SeenPlans => {
      const [shown] = from.tasks;
      const source = shown === undefined ? null : readingSourceOf(shown, 'instruction');
      if (source === null) {
        throw new Error('the task should have an instruction');
      }
      return lookAtInstruction(detailed, from.plan_id, 'alpha', source);
    };
    // The one that was on the screen counts, not the one the task has by then.
    expect(rewriteSince(read(first), next)).toEqual(told);
    expect(rewriteSince(read(next), next)).toEqual(NO_REWRITE);
  });

  it('has nothing to read of an instruction that was taken out', () => {
    const first = waiting([
      task('alpha', 0, { has_instruction: true, instruction: instruction('Do it') }),
    ]);
    const before = lookAtPlan(NOTHING, first);
    const next = waiting([task('alpha', 0)]);

    expect(rewriteSince(before, next).marks).toEqual({ alpha: 'changed' });
    expect(rewriteSince(lookAtTask(before, next, 'alpha'), next)).toEqual(NO_REWRITE);
  });

  it('tells what was added and what is gone until the details of a marked task are opened', () => {
    const next = waiting([task('alpha', 0, { depends_on: ['gamma'] }), task('gamma', 0)]);
    const gone = [sanitizeForDisplay('Task beta')];
    expect(rewriteSince(seen, next)).toEqual({
      ...NO_REWRITE,
      marks: { alpha: 'changed', gamma: 'new' },
      removed: gone,
    });

    const after = lookAtTask(lookAtTask(seen, next, 'gamma'), next, 'alpha');
    expect(rewriteSince(after, next)).toEqual({ ...NO_REWRITE, removed: gone });
  });

  it('tells a task again that changes after its details were opened, and not one changed back', () => {
    const next = waiting([
      task('alpha', 0, { title: sanitizeForDisplay('Another name') }),
      task('beta', 0),
    ]);

    expect(rewriteSince(lookAtTask(seen, next, 'alpha'), looked).marks).toEqual({
      alpha: 'changed',
    });
    expect(rewriteSince(lookAtPlan(seen, next), looked)).toEqual(NO_REWRITE);
  });

  it('is told of plans that wait for approval only, and not of one that was never shown', () => {
    const next = waiting([task('alpha', 0)]);

    expect(rewriteSince(NOTHING, next)).toEqual(NO_REWRITE);
    expect(rewriteSince(seen, { ...next, review: 'approved' })).toEqual(NO_REWRITE);
    expect(lookAtPlan(NOTHING, { ...next, review: 'approved' })).toBe(NOTHING);
    expect(pruneSeenPlans(seen, () => false).size).toBe(0);
  });
});
