/** Which plan the Board opens on, and the order it lists the plans in. */
import { describe, expect, it } from 'vitest';

import { planSummary } from '../test-utils/plans';

import { otherPendingPlans, planToOpen, plansToChoose } from './plan-choice';

const approved = (planId: string) => planSummary(planId, { review: 'approved' });
const pending = (planId: string) => planSummary(planId, { review: 'pending' });

describe('the plan the Board opens on', () => {
  it('is the oldest of the plans to approve, whatever was shown before', () => {
    const planList = [approved('first'), pending('second'), pending('third'), approved('fourth')];

    expect(planToOpen(planList, 'first')).toBe('second');
    expect(planToOpen(planList, 'third')).toBe('second');
    expect(planToOpen(planList, null)).toBe('second');
  });

  it('is the one shown before when none waits, also when another one changed', () => {
    const planList = [
      approved('first'),
      planSummary('second', { review: 'approved', unseen_changes: true }),
      planSummary('third'),
    ];

    expect(planToOpen(planList, 'first')).toBe('first');
  });

  it('is the newest when none was shown before or that one is gone', () => {
    const planList = [approved('first'), planSummary('second')];

    expect(planToOpen(planList, null)).toBe('second');
    expect(planToOpen(planList, 'deleted')).toBe('second');
    expect(planToOpen([], 'deleted')).toBeNull();
  });
});

describe('the list of plans', () => {
  it('has the plans to approve first, the oldest on top, then the rest, the newest on top', () => {
    const planList = [approved('a'), pending('b'), planSummary('c'), pending('d'), approved('e')];

    expect(plansToChoose(planList).map(({ plan_id: id }) => id)).toEqual(['b', 'd', 'e', 'c', 'a']);
  });

  it('names the plans that wait besides the one shown', () => {
    const planList = [pending('a'), approved('b'), pending('c')];

    expect(otherPendingPlans(planList, 'a').map(({ plan_id: id }) => id)).toEqual(['c']);
    expect(otherPendingPlans(planList, 'b').map(({ plan_id: id }) => id)).toEqual(['a', 'c']);
    expect(otherPendingPlans(planList, null)).toHaveLength(2);
  });
});
