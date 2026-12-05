/**
 * When the user counts as having looked at a plan: the Board page opening is a
 * look at the plan it shows, and a plan opened from a window's badge is looked
 * at once it is read, never the plan that was shown before it.
 */
import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from './display/untrusted-text';
import type { PlanInfo, PlanTaskInfo } from './ipc/plan-boundary';

function boardModel() {
  return import('./plans/plan-board-model');
}

function task(taskId: string, overrides: Partial<PlanTaskInfo> = {}): PlanTaskInfo {
  return {
    task_id: taskId,
    title: sanitizeForDisplay(`Task ${taskId}`),
    role: null,
    depends_on: [],
    writes: [],
    wave: 0,
    parent: null,
    user: null,
    resolved: {
      source: 'parent',
      assignment: { profile: 'claude', model: null, effort: null },
    },
    window_id: null,
    report: null,
    review_mark: null,
    has_instruction: false,
    ...overrides,
  };
}

function plan(planId: string, marked: boolean): PlanInfo {
  return {
    plan_id: planId,
    title: sanitizeForDisplay(`Plan ${planId}`),
    cwd: 'C:/work/repo',
    owner_window: 'w-owner',
    waves: [['alpha']],
    tasks: [task('alpha', { review_mark: marked ? 'changed' : null })],
    roles_warning: null,
    review: 'approved',
    version: 0,
  };
}

describe('planBoardBecameVisible', () => {
  it('counts the Board page opening', async () => {
    const { planBoardBecameVisible } = await boardModel();
    expect(planBoardBecameVisible(false, true)).toBe(true);
  });

  it('does not count a page that stays open or one that stays closed', async () => {
    const { planBoardBecameVisible } = await boardModel();
    expect(planBoardBecameVisible(true, true)).toBe(false);
    expect(planBoardBecameVisible(false, false)).toBe(false);
  });

  it('does not count the page closing', async () => {
    const { planBoardBecameVisible } = await boardModel();
    expect(planBoardBecameVisible(true, false)).toBe(false);
  });
});

describe('shouldMarkPlanSeenFromBadge', () => {
  it('counts the badge plan once it is read when it carries a review mark', async () => {
    const { shouldMarkPlanSeenFromBadge } = await boardModel();
    expect(shouldMarkPlanSeenFromBadge('a', plan('a', true))).toBe(true);
  });

  it('has nothing to tell the daemon about a badge plan with no review mark', async () => {
    const { shouldMarkPlanSeenFromBadge } = await boardModel();
    expect(shouldMarkPlanSeenFromBadge('a', plan('a', false))).toBe(false);
  });

  it('does not count the plan shown before the badge plan, however marked, while the badge plan is unread', async () => {
    const { shouldMarkPlanSeenFromBadge } = await boardModel();
    expect(shouldMarkPlanSeenFromBadge('a', plan('b', true))).toBe(false);
    expect(shouldMarkPlanSeenFromBadge('a', null)).toBe(false);
  });
});
