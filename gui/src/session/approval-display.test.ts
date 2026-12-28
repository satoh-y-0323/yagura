import { describe, expect, it } from 'vitest';

import {
  isAskCovered,
  NOTHING_ASKED,
  stepApprovalDisplay,
  type ApprovalDisplayNow,
  type PageCovers,
} from './approval-display';

const SEEN: ApprovalDisplayNow = { requestId: 'a', isCovered: false, place: 'top' };

describe('stepApprovalDisplay', () => {
  const shown = stepApprovalDisplay(NOTHING_ASKED, SEEN);

  it('is the same state while nothing changes', () => {
    expect(shown.drawnId).toBe('a');
    expect(stepApprovalDisplay(shown, SEEN)).toBe(shown);
  });

  it.each([
    ['another request', { ...SEEN, requestId: 'b' }],
    ['another place', { ...SEEN, place: 'below' }],
  ])('is seen as something else for %s', (_, now) => {
    const { seenAs } = stepApprovalDisplay(shown, now);
    expect(seenAs).not.toBeNull();
    expect(seenAs).not.toBe(shown.seenAs);
  });

  it('counts a covered request as drawn but not as seen, until what covers it goes', () => {
    const covered = stepApprovalDisplay(shown, { ...SEEN, isCovered: true });
    expect(covered).toEqual({ drawnId: 'a', seenAs: null });
    expect(stepApprovalDisplay(covered, SEEN)).toEqual(shown);
  });

  it('is the empty state again once there is no request', () => {
    expect(stepApprovalDisplay(shown, { ...SEEN, requestId: null })).toEqual(NOTHING_ASKED);
  });
});

describe('isAskCovered', () => {
  const NOTHING_OPEN: PageCovers = {
    openDialogs: 0,
    isPaletteRunning: false,
    isMenuOpen: false,
    isNoticeListOpen: false,
    isWindowListOpen: false,
  };

  it('is false while nothing is open over the page', () => {
    expect(isAskCovered(NOTHING_OPEN)).toBe(false);
  });

  const covers: Record<keyof PageCovers, [string, Partial<PageCovers>]> = {
    openDialogs: ['a dialog or the palette is open', { openDialogs: 1 }],
    isPaletteRunning: ['what the palette was left with is to run', { isPaletteRunning: true }],
    isMenuOpen: ['a menu is open', { isMenuOpen: true }],
    isNoticeListOpen: ['the Notifications list is open', { isNoticeListOpen: true }],
    isWindowListOpen: ['the strip has its list open', { isWindowListOpen: true }],
  };
  it.each(Object.values(covers))('is true while %s', (_, open) => {
    expect(isAskCovered({ ...NOTHING_OPEN, ...open })).toBe(true);
  });
});
