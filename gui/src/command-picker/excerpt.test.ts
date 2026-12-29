import { describe, expect, it } from 'vitest';

import { excerptOf } from './excerpt';

/** What a row draws of `text` searched for `words`, with `…` where something is left out. */
function drawn(text: string, ...words: string[]): string {
  const marks = words.map((word) => {
    const start = Array.from(text.slice(0, text.indexOf(word))).length;
    return { start, end: start + Array.from(word).length };
  });
  let shownTo = 0;
  return excerptOf(text, marks)
    .map(({ start, end }) => {
      const cut = start > shownTo ? '…' : '';
      shownTo = end;
      return cut + Array.from(text).slice(start, end).join('');
    })
    .join('');
}

describe('excerptOf', () => {
  it('leaves a text whole that has no match, or has it near its start', () => {
    expect(drawn('Fixing the login form of the shop')).toBe('Fixing the login form of the shop');
    expect(drawn('Fixing the login form of the shop', 'login')).toBe(
      'Fixing the login form of the shop'
    );
    expect(drawn('')).toBe('');
  });

  it('brings a match further on to the front, and each next one that is far from it', () => {
    expect(drawn('Fixing the login form of the shop', 'shop')).toBe('…f the shop');
    expect(drawn('abc 0123456789 0123456789 def 0123456789 0123456789 ghi', 'abc', 'def')).toBe(
      'abc 01234…56789 def 0123456789 0123456789 ghi'
    );
    expect(drawn('one of two, three', 'one', 'two', 'three')).toBe('one of two, three');
  });

  it('never cuts inside a character, nor inside one that is written out', () => {
    const family = '👨‍👩‍👧';
    expect(drawn(`0123456789 0123456789 ${family}abc match`, 'match')).toBe(`…${family}abc match`);
    expect(drawn('/srv/0123456789012345\\u{202E}/match', 'match')).toBe('…\\u{202E}/match');
  });
});
