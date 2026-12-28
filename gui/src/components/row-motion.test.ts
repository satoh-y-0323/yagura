import { describe, expect, it } from 'vitest';

import { millisecondsOf } from './row-motion';

describe('millisecondsOf: the time a slide takes, read from its token', () => {
  it.each([
    ['320ms', 320],
    // A build may shorten the token.
    [' .32s', 320],
    ['0ms', 0],
    ['0s', 0],
    // Nothing to read: no slide rather than one of a guessed length.
    ['', 0],
    ['fast', 0],
  ])('reads %j as %i', (cssTime, expected) => {
    expect(millisecondsOf(cssTime)).toBe(expected);
  });
});
