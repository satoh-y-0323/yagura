/** What of a plan that waits for approval is told as rewritten since the user looked at it. */
import { describe, expect, it } from 'vitest';

import {
  formatDocumentBlock,
  formatPathForDisplay,
  sanitizeForDisplay,
} from '../display/untrusted-text';
import type { AgentText, PlanInfo, PlanTaskInfo } from '../ipc/plan-boundary';
import { CLAUDE, plan, task } from '../test-utils/plans';

import {
  NO_REWRITE,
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
    ['instruction', { instruction: instruction('Do it'), has_instruction: true }],
    ['attached instruction', { instruction_attachment_id: 'a-1', has_instruction: true }],
  ])('tells a task whose %s changed', (_what, change) => {
    const next = waiting([task('alpha', 0, change), task('beta', 0)]);

    expect(rewriteSince(seen, next)).toEqual({ marks: { alpha: 'changed' }, removed: [] });
  });

  it('tells no change of the assignment by the user, the owner or the order', () => {
    const next = waiting(
      [
        task('beta', 0),
        task('alpha', 0, { user: CLAUDE, resolved: { source: 'user', assignment: CLAUDE } }),
      ],
      { owner_window: 'w-other', version: 1 }
    );

    expect(rewriteSince(seen, next)).toEqual(NO_REWRITE);
  });

  it('tells what was added and what is gone until the details of a marked task are opened', () => {
    const next = waiting([task('alpha', 0, { depends_on: ['gamma'] }), task('gamma', 0)]);
    const gone = [sanitizeForDisplay('Task beta')];
    expect(rewriteSince(seen, next)).toEqual({
      marks: { alpha: 'changed', gamma: 'new' },
      removed: gone,
    });

    const after = lookAtTask(lookAtTask(seen, next, 'gamma'), next, 'alpha');
    expect(rewriteSince(after, next)).toEqual({ marks: {}, removed: gone });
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
