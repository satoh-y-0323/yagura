import { describe, expect, it } from 'vitest';

import { moreBelow } from './more-below';

describe('moreBelow', () => {
  it.each([
    ['none', 0, 100, 100],
    ['none', 0, 100, 101],
    ['more', 0, 100, 300],
    ['more', 150, 100, 300],
    ['end', 200, 100, 300],
    ['end', 199.4, 100, 300],
  ])('is %s scrolled to %d in %d of %d', (more, scrollTop, clientHeight, scrollHeight) => {
    expect(moreBelow({ scrollTop, clientHeight, scrollHeight })).toBe(more);
  });
});
