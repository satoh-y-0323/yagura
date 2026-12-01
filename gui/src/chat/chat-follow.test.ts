import { describe, it, expect } from 'vitest';

import { followArrived, followScrolled, followShown, isAtBottom } from './chat-follow';

function messages(...seqs: number[]): { seq: number }[] {
  return seqs.map((seq) => ({ seq }));
}

describe('isAtBottom - the list counts as at the bottom within 8px of it', () => {
  it.each([
    // [scrollTop, clientHeight, scrollHeight, expected]
    [600, 400, 1000, true],
    [592, 400, 1000, true],
    [592.5, 400, 1000, true],
    [591, 400, 1000, false],
    [0, 400, 1000, false],
    // content shorter than or equal to the viewport has nothing below it
    [0, 400, 300, true],
    [0, 400, 400, true],
  ])(
    'scrollTop %j, clientHeight %j, scrollHeight %j is %j',
    (scrollTop, clientHeight, scrollHeight, expected) => {
      expect(isAtBottom({ scrollTop, clientHeight, scrollHeight })).toBe(expected);
    }
  );
});

describe('opening the drawer or switching rooms shows the latest message', () => {
  it('opening a room scrolls to the latest with nothing unread', () => {
    const shown = followShown(messages(1, 2, 3));

    expect(shown.scrollToLatest).toBe(true);
    expect(shown.unread).toBe(0);
    expect(shown.follow.atBottom).toBe(true);
  });

  it('switching rooms while reading back in the old one still lands on the latest', () => {
    const away = followScrolled(followShown(messages(1, 2)).follow, false, messages(1, 2));
    const unreadInOldRoom = followArrived(away.follow, messages(1, 2, 3, 4));
    expect(unreadInOldRoom.unread).toBe(2);

    const switched = followShown(messages(10, 11));

    expect(switched.scrollToLatest).toBe(true);
    expect(switched.unread).toBe(0);
  });

  it('in a room with no messages yet, the first arrivals are followed', () => {
    const shown = followShown(messages());
    const arrived = followArrived(shown.follow, messages(1));

    expect(arrived.scrollToLatest).toBe(true);
    expect(arrived.unread).toBe(0);
  });
});

describe('arrivals while at the bottom are followed', () => {
  it('each arrival scrolls to the latest and leaves nothing unread', () => {
    const shown = followShown(messages(1, 2));
    const first = followArrived(shown.follow, messages(1, 2, 3));
    const second = followArrived(first.follow, messages(1, 2, 3, 4, 5));

    expect(first.scrollToLatest).toBe(true);
    expect(first.unread).toBe(0);
    expect(second.scrollToLatest).toBe(true);
    expect(second.unread).toBe(0);
  });
});

describe('arrivals while reading back are not followed and are counted', () => {
  it('stays put and counts each message newer than the last one seen', () => {
    const shown = followShown(messages(1, 2));
    const away = followScrolled(shown.follow, false, messages(1, 2));
    expect(away.scrollToLatest).toBe(false);
    expect(away.unread).toBe(0);

    const first = followArrived(away.follow, messages(1, 2, 3, 4));
    expect(first.scrollToLatest).toBe(false);
    expect(first.unread).toBe(2);

    const second = followArrived(first.follow, messages(1, 2, 3, 4, 5));
    expect(second.scrollToLatest).toBe(false);
    expect(second.unread).toBe(3);
  });

  it('counts messages rather than the distance between seqs, and ignores older ones read in', () => {
    const shown = followShown(messages(4));
    const away = followScrolled(shown.follow, false, messages(4));

    const arrived = followArrived(away.follow, messages(1, 2, 3, 4, 5, 9));

    expect(arrived.unread).toBe(2);
  });

  it('scrolling around above the bottom keeps the count', () => {
    const shown = followShown(messages(1));
    const away = followScrolled(shown.follow, false, messages(1));
    const arrived = followArrived(away.follow, messages(1, 2, 3));

    const stillAway = followScrolled(arrived.follow, false, messages(1, 2, 3));

    expect(stillAway.scrollToLatest).toBe(false);
    expect(stillAway.unread).toBe(2);
  });
});

describe('returning to the bottom clears the count', () => {
  it('nothing is unread once back at the bottom, and later arrivals are followed again', () => {
    const shown = followShown(messages(1));
    const away = followScrolled(shown.follow, false, messages(1));
    const arrived = followArrived(away.follow, messages(1, 2, 3));
    expect(arrived.unread).toBe(2);

    const back = followScrolled(arrived.follow, true, messages(1, 2, 3));
    expect(back.unread).toBe(0);

    const next = followArrived(back.follow, messages(1, 2, 3, 4));
    expect(next.scrollToLatest).toBe(true);
    expect(next.unread).toBe(0);
  });
});
