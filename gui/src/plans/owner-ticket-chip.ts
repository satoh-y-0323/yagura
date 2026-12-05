/**
 * Which plan an owner window's header badge names. The reference is the
 * opaque text the plan was made with; its order and meaning belong to the
 * outside tracker, so references are only compared for equality.
 */
import { sliceDisplayText, type DisplayLine } from '../display/untrusted-text';
import type { PlanSummary } from '../ipc/plan-boundary';

/** The reference badge in an owner window's header. */
export interface OwnerTicketChip {
  ref: DisplayLine;
  planId: string;
  /** How many other references the window's plans carry. */
  others: number;
}

/** An owner window's badge as its header draws it: the chosen plan's title beside the reference. */
export interface WindowTicketChip extends OwnerTicketChip {
  planTitle: DisplayLine;
}

/**
 * The badge an owner window's header carries: among the plans it owns that
 * carry a reference, a pending one first, else the one listed first. `null`
 * when it owns none.
 * @param windowId the window whose header is drawn
 * @param planList every plan as listed, in the daemon's order
 */
export function ownerTicketChip(
  windowId: string,
  planList: readonly PlanSummary[]
): OwnerTicketChip | null {
  let chosen: { ref: DisplayLine; planId: string; pending: boolean } | null = null;
  const references = new Set<string>();
  for (const plan of planList) {
    const ref = plan.ticket_ref;
    if (plan.owner_window !== windowId || ref === null) {
      continue;
    }
    references.add(ref);
    const pending = plan.review === 'pending';
    if (chosen === null || (pending && !chosen.pending)) {
      chosen = { ref, planId: plan.plan_id, pending };
    }
  }
  return chosen === null
    ? null
    : { ref: chosen.ref, planId: chosen.planId, others: references.size - 1 };
}

/** The longest reference the badge draws, in UTF-16 units. */
const BADGE_REFERENCE_MAX_CHARS = 18;

/** The reference as the badge draws it. */
export interface BadgeReference {
  text: DisplayLine;
  /** Whether the end of the reference was cut, so the badge adds an ellipsis. */
  cut: boolean;
}

/**
 * The reference as the badge draws it: its start, at most
 * {@link BADGE_REFERENCE_MAX_CHARS} characters, never cutting a written-out
 * character or a code point in two.
 * @param ref the plan's reference
 */
export function badgeReference(ref: DisplayLine): BadgeReference {
  const text = sliceDisplayText(ref, 0, BADGE_REFERENCE_MAX_CHARS);
  return { text, cut: text.length < ref.length };
}
