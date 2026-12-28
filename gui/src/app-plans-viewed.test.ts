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
    window_opened: false,
    report: null,
    review_mark: null,
    has_instruction: false,
    instruction: null,
    instruction_attachment_id: null,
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

describe('boardOpeningCountsAsLook', () => {
  it('counts the Board page coming into view when no badge is opening it', async () => {
    const { boardOpeningCountsAsLook } = await boardModel();
    expect(boardOpeningCountsAsLook(null, true)).toBe(true);
  });

  it('does not count the Board page while a badge is opening it, nor a Board out of view', async () => {
    const { boardOpeningCountsAsLook } = await boardModel();
    expect(boardOpeningCountsAsLook('a', true)).toBe(false);
    expect(boardOpeningCountsAsLook(null, false)).toBe(false);
  });
});

describe('shouldMarkPlanSeenFromBadge', () => {
  const read = (overrides: Record<string, unknown> = {}) => ({
    badgePlanId: 'a',
    selectedPlanId: 'a' as string | null,
    boardShown: true,
    loaded: plan('a', true) as PlanInfo | null,
    ...overrides,
  });

  it('counts the badge plan once it is read when it carries a review mark', async () => {
    const { shouldMarkPlanSeenFromBadge } = await boardModel();
    expect(shouldMarkPlanSeenFromBadge(read())).toBe(true);
  });

  it('has nothing to tell the daemon about a badge plan with no review mark', async () => {
    const { shouldMarkPlanSeenFromBadge } = await boardModel();
    expect(shouldMarkPlanSeenFromBadge(read({ loaded: plan('a', false) }))).toBe(false);
  });

  it('does not count the plan shown before the badge plan, however marked, while the badge plan is unread', async () => {
    const { shouldMarkPlanSeenFromBadge } = await boardModel();
    expect(shouldMarkPlanSeenFromBadge(read({ loaded: plan('b', true) }))).toBe(false);
    expect(shouldMarkPlanSeenFromBadge(read({ loaded: null }))).toBe(false);
  });

  it('does not count once another plan is selected or the Board is out of view', async () => {
    const { shouldMarkPlanSeenFromBadge } = await boardModel();
    expect(shouldMarkPlanSeenFromBadge(read({ selectedPlanId: 'b' }))).toBe(false);
    expect(shouldMarkPlanSeenFromBadge(read({ selectedPlanId: null }))).toBe(false);
    expect(shouldMarkPlanSeenFromBadge(read({ boardShown: false }))).toBe(false);
  });
});
