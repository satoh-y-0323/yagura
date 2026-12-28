/**
 * Which plan the Board shows, and the order in which it lists them. Every list
 * here is the daemon's, which has the plans as they were made, the oldest first.
 */
import type { PlanSummary } from '../ipc/plan-boundary';

function isPending(plan: PlanSummary): boolean {
  return plan.review === 'pending';
}

/**
 * The plan the Board opens on: the one that has waited longest for the user's
 * approval, else the one shown before, else the newest; `null` when there is none.
 * @param planList every plan as listed
 * @param shownBefore the plan the Board showed last, `null` for none
 */
export function planToOpen(
  planList: readonly PlanSummary[],
  shownBefore: string | null
): string | null {
  const chosen =
    planList.find(isPending) ??
    planList.find((plan) => plan.plan_id === shownBefore) ??
    planList[planList.length - 1];
  return chosen?.plan_id ?? null;
}

/** The plans as the Board lists them: the ones to approve, the oldest first, then the rest, the newest first. */
export function plansToChoose(planList: readonly PlanSummary[]): PlanSummary[] {
  return [...planList.filter(isPending), ...planList.filter((plan) => !isPending(plan)).reverse()];
}

/** The plans that wait for approval besides the one shown, the oldest first. */
export function otherPendingPlans(
  planList: readonly PlanSummary[],
  shownPlanId: string | null
): PlanSummary[] {
  return planList.filter((plan) => isPending(plan) && plan.plan_id !== shownPlanId);
}
