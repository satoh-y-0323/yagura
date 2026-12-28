/** How bright the lamp of a waiting window is, by how long it has waited. */
import { describe, expect, it } from 'vitest';

import { waitAt } from './lamp';

const BEGAN = 1_800_000_000_000;
const MINUTE = 60_000;

describe('waitAt', () => {
  it.each([
    [0, 0, 'outline'],
    [4 * MINUTE - 1, 3, 'outline'],
    [4 * MINUTE, 4, 'weak'],
    [10 * MINUTE - 1, 9, 'weak'],
    [10 * MINUTE, 10, 'strong'],
    [26 * 60 * MINUTE, 1560, 'strong'],
  ])('after %i ms it says %i minutes with the lamp at %s', (waited, minutes, lamp) => {
    expect(waitAt(BEGAN, BEGAN + waited)).toEqual({ minutes, lamp });
  });

  it('takes a wait that seems to begin in the future as one that has just begun', () => {
    expect(waitAt(BEGAN, BEGAN - 30 * MINUTE)).toEqual({ minutes: 0, lamp: 'outline' });
  });

  it('claims no time and lights no more than the outline when nothing told when it began', () => {
    expect(waitAt(null, BEGAN)).toEqual({ minutes: null, lamp: 'outline' });
  });
});
