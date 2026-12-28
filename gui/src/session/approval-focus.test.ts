import { describe, expect, it } from 'vitest';

import { originAfterMove, type FocusSite } from './approval-focus';

/** The place held after the focus went to each of `sites`, called by the step it was taken in. */
function originAfter(...sites: FocusSite[]): number | null {
  return sites.reduce<{ origin: number | null; from: FocusSite }>(
    ({ origin, from }, to, step) => ({
      origin: originAfterMove(origin, { from, to }, () => step),
      from: to,
    }),
    { origin: null, from: 'nowhere' }
  ).origin;
}

describe('originAfterMove', () => {
  it('takes the place the focus comes to a request from', () => {
    expect(originAfter('page', 'asked')).toBe(1);
    expect(originAfter('asked')).toBe(0);
  });

  it('keeps it from one request, and one button, to the next', () => {
    expect(originAfter('page', 'asked', 'asked', 'asked')).toBe(1);
  });

  it.each<[string, FocusSite]>([
    ['another application', 'nowhere'],
    ['a dialog, the palette, a menu or a list', 'over'],
  ])('keeps it through %s', (_, site) => {
    expect(originAfter('page', 'asked', site, 'asked')).toBe(1);
    // As a dialog closes, the focus can be on nothing before it is back.
    expect(originAfter('page', 'asked', site, 'nowhere', 'asked')).toBe(1);
  });

  it('forgets it once the user goes elsewhere on the page', () => {
    expect(originAfter('page', 'asked', 'page')).toBeNull();
    expect(originAfter('page', 'asked', 'over', 'page', 'asked')).toBe(4);
  });

  it('leaves a move inside a request to the one that brought the focus there', () => {
    expect(originAfterMove(null, { from: 'asked', to: 'asked' }, () => 1)).toBeNull();
  });
});
