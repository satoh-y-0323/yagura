import { describe, expect, it } from 'vitest';

import { isWithinGuard } from './approval-queue';
import { NOTHING_ASKED, stepApprovalDisplay, type ApprovalDisplayNow } from './approval-display';

const SEEN: ApprovalDisplayNow = { requestId: 'a', isCovered: false, place: 'top' };
const LONG = 10_000;

describe('stepApprovalDisplay', () => {
  it('starts the guard when a request comes into view, and not again while nothing changes', () => {
    const shown = stepApprovalDisplay(NOTHING_ASKED, SEEN, 100);
    expect(shown.openedAt).toBe(100);
    expect(stepApprovalDisplay(shown, SEEN, LONG)).toBe(shown);
  });

  it.each([
    ['another request', { ...SEEN, requestId: 'b' }],
    ['another place', { ...SEEN, place: 'below' }],
  ])('starts the guard over for %s', (_, now) => {
    const shown = stepApprovalDisplay(NOTHING_ASKED, SEEN, 100);
    expect(stepApprovalDisplay(shown, now, LONG).openedAt).toBe(LONG);
  });

  it('counts a covered request as drawn but not as seen, and lets no click through however long it lasts', () => {
    const covered = stepApprovalDisplay(NOTHING_ASKED, { ...SEEN, isCovered: true }, 100);
    expect(covered.drawnId).toBe('a');
    expect(covered.seenAs).toBeNull();
    expect(isWithinGuard(covered.openedAt, LONG)).toBe(true);
  });

  it('starts the guard once what covered the request goes', () => {
    const shown = stepApprovalDisplay(NOTHING_ASKED, SEEN, 100);
    const covered = stepApprovalDisplay(shown, { ...SEEN, isCovered: true }, 200);
    expect(stepApprovalDisplay(covered, SEEN, LONG).openedAt).toBe(LONG);
  });

  it('is the empty state again once there is no request', () => {
    const shown = stepApprovalDisplay(NOTHING_ASKED, SEEN, 100);
    expect(stepApprovalDisplay(shown, { ...SEEN, requestId: null }, LONG)).toEqual(NOTHING_ASKED);
  });
});
