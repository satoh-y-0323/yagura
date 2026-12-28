import { describe, expect, it } from 'vitest';

import { isWithinGuard } from './approval-queue';
import { NO_BAND, stepBandDisplay, type BandNow } from './band-display';

const SEEN: BandNow = { requestId: 'a', isCovered: false, place: 'top' };
const LONG = 10_000;

describe('stepBandDisplay', () => {
  it('starts the guard when a request comes into view, and not again while nothing changes', () => {
    const shown = stepBandDisplay(NO_BAND, SEEN, 100);
    expect(shown.openedAt).toBe(100);
    expect(stepBandDisplay(shown, SEEN, LONG)).toBe(shown);
  });

  it.each([
    ['another request', { ...SEEN, requestId: 'b' }],
    ['another place', { ...SEEN, place: 'below' }],
  ])('starts the guard over for %s', (_, now) => {
    const shown = stepBandDisplay(NO_BAND, SEEN, 100);
    expect(stepBandDisplay(shown, now, LONG).openedAt).toBe(LONG);
  });

  it('counts a covered band as drawn but not as seen, and lets no click through however long it lasts', () => {
    const covered = stepBandDisplay(NO_BAND, { ...SEEN, isCovered: true }, 100);
    expect(covered.drawnId).toBe('a');
    expect(covered.seenAs).toBeNull();
    expect(isWithinGuard(covered.openedAt, LONG)).toBe(true);
  });

  it('starts the guard once what covered the band goes', () => {
    const shown = stepBandDisplay(NO_BAND, SEEN, 100);
    const covered = stepBandDisplay(shown, { ...SEEN, isCovered: true }, 200);
    expect(stepBandDisplay(covered, SEEN, LONG).openedAt).toBe(LONG);
  });

  it('is the state without a band again once there is no request', () => {
    const shown = stepBandDisplay(NO_BAND, SEEN, 100);
    expect(stepBandDisplay(shown, { ...SEEN, requestId: null }, LONG)).toEqual(NO_BAND);
  });
});
