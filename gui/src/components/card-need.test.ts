import { describe, expect, it } from 'vitest';

import { cardNeed } from './card-need';

describe('cardNeed', () => {
  const line = 20;

  it('is all of a card whose text is short, or that has none', () => {
    expect(cardNeed({ card: 200, text: 80, line, more: 18 })).toBe(200);
    expect(cardNeed({ card: 120, text: 0, line: 0, more: 0 })).toBe(120);
  });

  it('has four lines of a longer text and the mark that tells of the rest', () => {
    expect(cardNeed({ card: 1120.4, text: 1000, line, more: 18 })).toBe(219);
  });
});
