/**
 * Which plan an owner window's header badge names, and how many other
 * references the window's plans carry. The reference is the opaque text the
 * plan was made with; its order and meaning are the outside tracker's.
 */
import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { PlanReview, PlanSummary } from '../ipc/plan-boundary';

function chipModel() {
  return import('./owner-ticket-chip');
}

function summary(
  planId: string,
  ref: string | null,
  options: { owner?: string | null; review?: PlanReview | null } = {}
): PlanSummary {
  return {
    plan_id: planId,
    title: sanitizeForDisplay(`Plan ${planId}`),
    owner_window: options.owner ?? null,
    task_count: 0,
    review: options.review ?? null,
    unseen_changes: false,
    ticket_ref: ref === null ? null : sanitizeForDisplay(ref),
  };
}

describe('ownerTicketChip', () => {
  it('is absent when the window owns no plan with a reference', async () => {
    const { ownerTicketChip } = await chipModel();
    expect(
      ownerTicketChip('w', [
        summary('a', null, { owner: 'w' }),
        summary('b', 'ABC-3', { owner: 'other' }),
      ])
    ).toBeNull();
  });

  it('names the reference of the only plan with no extra count', async () => {
    const { ownerTicketChip } = await chipModel();
    const chip = ownerTicketChip('w', [summary('a', 'ABC-3', { owner: 'w' })]);
    expect(chip).toMatchObject({ ref: 'ABC-3', planId: 'a', others: 0 });
  });

  it('prefers a pending plan over one listed before it', async () => {
    const { ownerTicketChip } = await chipModel();
    const chip = ownerTicketChip('w', [
      summary('first', 'ABC-9', { owner: 'w' }),
      summary('pending', 'ABC-2', { owner: 'w', review: 'pending' }),
    ]);
    expect(chip).toMatchObject({ ref: 'ABC-2', planId: 'pending', others: 1 });
  });

  it('takes the plan listed first when none is pending, whatever the references read like', async () => {
    const { ownerTicketChip } = await chipModel();
    const chip = ownerTicketChip('w', [
      summary('small', 'ABC-2', { owner: 'w' }),
      summary('big', 'ABC-9', { owner: 'w' }),
    ]);
    expect(chip).toMatchObject({ ref: 'ABC-2', planId: 'small', others: 1 });
  });

  it('takes the plan listed first among several pending ones', async () => {
    const { ownerTicketChip } = await chipModel();
    const chip = ownerTicketChip('w', [
      summary('quiet', 'ABC-1', { owner: 'w' }),
      summary('p1', 'ABC-5', { owner: 'w', review: 'pending' }),
      summary('p2', 'ABC-7', { owner: 'w', review: 'pending' }),
    ]);
    expect(chip).toMatchObject({ ref: 'ABC-5', planId: 'p1', others: 2 });
  });

  it('counts other references once each, and not the shown reference again', async () => {
    const { ownerTicketChip } = await chipModel();
    const chip = ownerTicketChip('w', [
      summary('a', 'ABC-9', { owner: 'w' }),
      summary('a2', 'ABC-9', { owner: 'w' }),
      summary('b', 'ABC-4', { owner: 'w' }),
      summary('c', 'ABC-4', { owner: 'w' }),
      summary('d', 'XYZ-4', { owner: 'w' }),
    ]);
    expect(chip).toMatchObject({ ref: 'ABC-9', planId: 'a', others: 2 });
  });

  it('does not count a plan of another window or one with no reference', async () => {
    const { ownerTicketChip } = await chipModel();
    const chip = ownerTicketChip('w', [
      summary('a', 'ABC-9', { owner: 'w' }),
      summary('b', 'ABC-4', { owner: 'other' }),
      summary('c', null, { owner: 'w' }),
    ]);
    expect(chip).toMatchObject({ ref: 'ABC-9', others: 0 });
  });
});

describe('badgeReference', () => {
  async function badge(ref: string) {
    const { badgeReference } = await chipModel();
    return badgeReference(sanitizeForDisplay(ref));
  }

  it('keeps a reference of at most 18 units whole', async () => {
    expect(await badge('ABC-3')).toEqual({ text: 'ABC-3', cut: false });
    expect(await badge('a'.repeat(18))).toEqual({ text: 'a'.repeat(18), cut: false });
  });

  it('cuts a longer reference to its first 18 units and says so', async () => {
    expect(await badge('a'.repeat(19))).toEqual({ text: 'a'.repeat(18), cut: true });
    expect(await badge('a'.repeat(200))).toEqual({ text: 'a'.repeat(18), cut: true });
  });

  it('does not split a surrogate pair at the cut', async () => {
    expect(await badge('a'.repeat(17) + '\u{1F600}')).toEqual({ text: 'a'.repeat(17), cut: true });
  });

  it('does not split a written-out character at the cut', async () => {
    // U+E0041 is drawn written out as \u{E0041}, nine units; the second one
    // would end at unit 19.
    const result = await badge('a\u{E0041}\u{E0041}');
    expect(result).toEqual({ text: 'a\\u{E0041}', cut: true });
  });
});
