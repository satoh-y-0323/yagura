import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { ApprovalRequest } from '../ipc/session-boundary';
import { askedBesideEnded, staysAfterEnd } from './approval-ended';
import { askedIn, emptyQueue, enqueue, markInFlight } from './approval-queue';

function requestFrom(windowId: string, requestId: string): ApprovalRequest {
  return {
    request_id: requestId,
    tool: 'close_window',
    displayTool: sanitizeForDisplay('close_window'),
    requester: {
      kind: 'window',
      window_id: windowId,
      displayWindowId: sanitizeForDisplay(windowId),
      name: sanitizeForDisplay(windowId),
      profile: null,
      status: 'running',
      mark: { cells: 1, hue: 1 },
    },
    text: null,
  };
}

const queueOf = (...requests: ApprovalRequest[]) =>
  requests.reduce((queue, request) => enqueue(queue, request, 0), emptyQueue());

describe('staysAfterEnd', () => {
  const queue = queueOf(requestFrom('a', 'a1'), requestFrom('b', 'b1'));
  const drawn = ['a1', 'b1'];

  it.each([
    ['in it', 'asked'],
    ['in a dialog or a menu over it', 'over'],
    ['on nothing since', 'nowhere'],
  ] as const)('keeps the place of a request with the keyboard %s', (_, site) => {
    expect(staysAfterEnd(queue, 'a1', drawn, { onRequest: 'a1', site })).toBe(true);
  });

  it('lets go of one the keyboard is not on', () => {
    expect(staysAfterEnd(queue, 'a1', drawn, { onRequest: null, site: 'page' })).toBe(false);
    expect(staysAfterEnd(queue, 'a1', drawn, { onRequest: null, site: 'over' })).toBe(false);
    expect(staysAfterEnd(queue, 'a1', drawn, { onRequest: 'b1', site: 'asked' })).toBe(false);
  });

  it('lets go of one the user has answered, and of one that is out of view', () => {
    const onIt = { onRequest: 'a1', site: 'asked' } as const;

    expect(staysAfterEnd(markInFlight(queue, 'a1'), 'a1', drawn, onIt)).toBe(false);
    expect(staysAfterEnd(queue, 'a1', ['b1', null], onIt)).toBe(false);
  });
});

describe('askedBesideEnded', () => {
  const state = queueOf(
    requestFrom('shown', 's1'),
    requestFrom('shown', 's2'),
    requestFrom('other', 'o1')
  );
  const asked = askedIn(state, 'shown');
  const READY = {
    isOtherReady: true,
    isEndedReady: true,
    haveRoom: true,
    inView: [],
    isInFront: true,
  };

  it('asks nothing in the place of the ended request, and goes on in the other', () => {
    expect(askedBesideEnded(state, asked, 'band', READY)).toEqual({
      band: { isShown: false, awaitingCount: 2 },
      card: { isShown: true, awaitingCount: 1 },
      waitingCount: 2,
      givesWayTo: null,
    });
    expect(askedBesideEnded(state, asked, 'card', READY)).toEqual({
      band: { isShown: true, awaitingCount: 2 },
      card: { isShown: false, awaitingCount: 1 },
      waitingCount: 1,
      givesWayTo: null,
    });
  });

  it('counts all that wait where the other place has no room or is not measured', () => {
    for (const now of [{ haveRoom: false }, { isOtherReady: false }]) {
      const { card, waitingCount } = askedBesideEnded(state, asked, 'band', { ...READY, ...now });
      expect([card.isShown, waitingCount]).toEqual([false, 3]);
    }
  });

  it('gives way to a request it hides, only while the user is in another application', () => {
    const cardOnly = queueOf(requestFrom('other', 'o1'));
    const givesWayTo = (queue: typeof state, now: Partial<typeof READY>) =>
      askedBesideEnded(queue, askedIn(queue, 'shown'), 'band', { ...READY, ...now }).givesWayTo;

    expect(givesWayTo(state, { isInFront: false })).toBe('s1');
    expect(givesWayTo(state, {})).toBeNull();
    // One in the other place is only hidden where it has no room.
    expect(givesWayTo(cardOnly, { isInFront: false })).toBeNull();
    expect(givesWayTo(cardOnly, { isInFront: false, isOtherReady: false })).toBeNull();
    expect(givesWayTo(cardOnly, { isInFront: false, haveRoom: false })).toBe('o1');
    expect(givesWayTo(emptyQueue(), { isInFront: false })).toBeNull();
  });

  it('leaves what is in view there until the ended request is measured', () => {
    const now = { ...READY, isEndedReady: false };

    expect(askedBesideEnded(state, asked, 'band', now).card.isShown).toBe(false);
    expect(
      askedBesideEnded(state, asked, 'band', { ...now, inView: [null, 'o1'] }).card.isShown
    ).toBe(true);
  });
});
