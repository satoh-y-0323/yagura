import { describe, expect, it } from 'vitest';

import { excerptOf } from './excerpt';

/** The room the texts are drawn in, in narrow letters. */
const ROOM = 20;

/** What a row draws of `text` searched for `words`, with `…` where something is left out. */
function drawn(text: string, ...words: string[]): string {
  return drawnIn(ROOM, text, ...words);
}

function drawnIn(room: number, text: string, ...words: string[]): string {
  const marks = words.map((word) => {
    const start = Array.from(text.slice(0, text.indexOf(word))).length;
    return { start, end: start + Array.from(word).length };
  });
  let shownTo = 0;
  return excerptOf(text, marks, room)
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

  it('counts a full-width letter as two', () => {
    const title = 'ログイン画面の入力の検査とその文言を直す';
    expect(drawn(title, 'ログイン')).toBe(title);
    expect(drawn(title, '入力の')).toBe(title);
    expect(drawn(title, '文言')).toBe('…とその文言を直す');
    expect(drawn(title, 'ログイン', '文言')).toBe('ログイン画面の…とその文言を直す');
  });

  it('brings a match to the front sooner in a narrower room', () => {
    const text = 'Fixing the login form of the shop';
    expect(drawnIn(12, text, 'the')).toBe(text);
    expect(drawnIn(12, text, 'login')).toBe('…g the login form of the shop');
    expect(drawnIn(12, '画面の入力の検査', '入力')).toBe('画面の入力の検査');
    expect(drawnIn(12, '画面の入力の検査', '検査')).toBe('…入力の検査');
  });

  it('counts the next matches from the first letter drawn, over what is left out', () => {
    // The second is close to the first, and still too far from where the drawn text starts.
    const text = 'a bcdefghijklmnopqrstuvwxyz 0123456789 0123456789';
    expect(drawn(text, 'pqr', 'z')).toBe('…jklmnopqrstuvwxyz 0123456789 0123456789');
    // The third would do without a cut, were what is drawn of the first not in front of it.
    expect(drawn('abc 0123456789 0123456789 def 01234567890123 ghi', 'abc', 'def', 'ghi')).toBe(
      'abc 01234…56789 def 01234…90123 ghi'
    );
  });

  it('never cuts inside a character, nor inside one that is written out', () => {
    const family = '👨‍👩‍👧';
    expect(drawn(`0123456789 0123456789 ${family}abc match`, 'match')).toBe(`…${family}abc match`);
    expect(drawn('/srv/0123456789012345\\u{202E}/match', 'match')).toBe('…\\u{202E}/match');
  });
});
