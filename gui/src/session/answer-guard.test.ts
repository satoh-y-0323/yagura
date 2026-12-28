import { describe, expect, it } from 'vitest';

import { acceptsPress, isSettled, stepAnswerGuard, UNSEEN, type AnswerGuard } from './answer-guard';

/** The guard after a frame at each of `times`, with the buttons in one place. */
function after(times: readonly number[], where = 'a', from: AnswerGuard = UNSEEN): AnswerGuard {
  return times.reduce((guard, time) => stepAnswerGuard(guard, where, time), from);
}

/** A frame every 50 ms from `start` to `end`. */
function frames(start: number, end: number): number[] {
  return Array.from({ length: (end - start) / 50 + 1 }, (_, index) => start + index * 50);
}

describe('stepAnswerGuard', () => {
  it('counts half a second from the frame after the one that drew the buttons', () => {
    expect(isSettled(after(frames(1000, 1500)))).toBe(false);
    const settled = after(frames(1000, 1550));
    expect(isSettled(settled)).toBe(true);
    expect(settled.drawnAt).toBe(1050);
  });

  it('counts again from the start once the buttons are elsewhere, and not while they stay', () => {
    const settled = after(frames(0, 550));
    expect(isSettled(after([600, 650], 'a', settled))).toBe(true);
    const moved = after([600, 650, 700], 'b', settled);
    expect(moved).toMatchObject({ drawnAt: 650, seenMs: 50 });
    expect(isSettled(after(frames(750, 1150), 'b', moved))).toBe(true);
  });

  it('counts little of the time in which the page drew nothing', () => {
    const stalled = after([0, 50, 100, 5_000]);
    expect(stalled.seenMs).toBe(150);
    expect(isSettled(stalled)).toBe(false);
    // However slowly it draws, it gets there.
    expect(isSettled(after([5_300, 5_600, 5_900, 6_200], 'a', stalled))).toBe(true);
  });
});

describe('acceptsPress', () => {
  const settled = after(frames(1000, 1550));

  it('takes no press before the buttons are settled', () => {
    expect(acceptsPress(UNSEEN, 5_000, 5_000)).toBe(false);
    expect(acceptsPress(after(frames(1000, 1500)), 1_510, 1_510)).toBe(false);
  });

  it('goes by when the click came, however late the page gets to it', () => {
    expect(acceptsPress(settled, 1_549, 4_000)).toBe(false);
    expect(acceptsPress(settled, 1_550, 4_000)).toBe(true);
    // It came before the buttons were there at all.
    expect(acceptsPress(settled, 900, 4_000)).toBe(false);
  });

  it.each([
    ['a clock that started long before the page', 80_000_000],
    ['a clock that started long after it', -80_000_000],
    ['no time', 0],
  ])('goes by the frames alone for a click timed by %s', (_, clickedAt) => {
    const later = 60_000;
    expect(acceptsPress(settled, clickedAt, later)).toBe(true);
    expect(acceptsPress(after(frames(1000, 1500)), clickedAt, later)).toBe(false);
  });
});
