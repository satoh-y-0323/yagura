/**
 * `approval-queue.ts` is expected to be pure: no IPC, no svelte store, no
 * clock inside the queue functions themselves (each takes `now` as an
 * argument so a caller supplies it and a test can too).
 *
 * `wasShown` is queried before `withdraw`/`resolve` remove an entry, not
 * folded into their return value: that keeps the queue's four mutators
 * (`enqueue` / `withdraw` / `resolve` / `reset`) uniform (state in, state
 * out) and lets a caller decide, at the call site, whether an expiring
 * request needs to feed `notices/notice-model.ts`'s unseen-approval count.
 */
import { describe, it, expect } from 'vitest';

import {
  emptyQueue,
  enqueue as enqueueAt,
  merge as mergeAt,
  withdraw,
  resolve,
  reset as resetAt,
  markDrawn,
  markShown,
  wasShown,
  head,
  holds,
  size,
  askedAtOnce,
  askedIn,
  awaitingAnswerCount,
  remainingMs,
  markInFlight,
  failDecision,
  settleDecision,
  decisionFailure,
  windowsAwaitingPermission,
  type ApprovalQueueState,
} from './approval-queue';
import { sanitizeForDisplay } from '../display/untrusted-text';
import type { ApprovalRequest } from '../ipc/session-boundary';

// When a request is handed over matters only to how long it still waits.
const enqueue = (state: ApprovalQueueState, request: ApprovalRequest) =>
  enqueueAt(state, request, 0);
const reset = (state: ApprovalQueueState, requests: readonly ApprovalRequest[]) =>
  resetAt(state, requests, 0);
const merge = (state: ApprovalQueueState, requests: readonly ApprovalRequest[]) =>
  mergeAt(state, requests, 0);

/** The line a failed decision is shown with; passed through untouched. */
const LINE = sanitizeForDisplay('Could not send the decision.');

/** A window requester as the boundary narrows one. */
function requesterWindow(windowId: string): ApprovalRequest['requester'] {
  return {
    kind: 'window',
    window_id: windowId,
    displayWindowId: sanitizeForDisplay(windowId),
    name: sanitizeForDisplay('requester window'),
    profile: null,
    status: 'running',
    mark: { cells: 0b101_000_110_011_100, hue: 9 },
  };
}

function makeRequest(requestId: string, overrides: Partial<ApprovalRequest> = {}): ApprovalRequest {
  const tool = overrides.tool ?? 'close_window';
  return {
    request_id: requestId,
    tool,
    displayTool: sanitizeForDisplay(tool),
    requester: requesterWindow('w-req'),
    target: {
      window_id: 'w-target',
      displayWindowId: sanitizeForDisplay('w-target'),
      name: sanitizeForDisplay('target window'),
      status: 'running',
      profile: null,
      mark: { cells: 0b010_111_001_100_011, hue: 4 },
    },
    text: null,
    ...overrides,
  };
}

describe('emptyQueue', () => {
  it('starts with no items and no failed request', () => {
    const state = emptyQueue();
    expect(size(state)).toBe(0);
    expect(head(state)).toBeNull();
    expect(state.decisionFailures.size).toBe(0);
  });
});

describe('enqueue: ordering', () => {
  it('appends in the order requests arrive, oldest first', () => {
    const a = makeRequest('req-a');
    const b = makeRequest('req-b');
    const c = makeRequest('req-c');

    let state = emptyQueue();
    state = enqueue(state, a);
    state = enqueue(state, b);
    state = enqueue(state, c);

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-a', 'req-b', 'req-c']);
  });

  it('the first-enqueued request is the display target (head)', () => {
    const a = makeRequest('req-a');
    const b = makeRequest('req-b');

    let state = emptyQueue();
    state = enqueue(state, a);
    state = enqueue(state, b);

    expect(head(state)).toEqual(a);
  });

  it('does not mutate the state object passed in', () => {
    const before = emptyQueue();
    enqueue(before, makeRequest('req-a'));
    expect(size(before)).toBe(0);
  });
});

describe('enqueue: duplicate id is ignored', () => {
  it('a second enqueue with the same request_id does not add a second entry', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a', { tool: 'close_window' }));
    state = enqueue(state, makeRequest('req-a', { tool: 'interrupt_window' }));

    expect(size(state)).toBe(1);
  });

  it('keeps the first-enqueued request unchanged rather than overwriting it', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a', { tool: 'close_window' }));
    state = enqueue(state, makeRequest('req-a', { tool: 'interrupt_window' }));

    expect(head(state)?.tool).toBe('close_window');
  });

  it('does not disturb the position of an existing entry among others', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));
    state = enqueue(state, makeRequest('req-a'));

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-a', 'req-b']);
  });
});

describe('withdraw: removes the matching request', () => {
  it('removes the entry with the given request_id', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));

    state = withdraw(state, 'req-a');

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-b']);
  });

  it('leaves the remaining entries in their original order', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));
    state = enqueue(state, makeRequest('req-c'));

    state = withdraw(state, 'req-b');

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-a', 'req-c']);
  });

  it('is a no-op when the request_id is not present', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));

    state = withdraw(state, 'req-missing');

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-a']);
  });
});

describe('resolve (a decision was made): removes the matching request', () => {
  it('removes the entry with the given request_id', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));

    state = resolve(state, 'req-a');

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-b']);
  });

  it('is a no-op when the request_id is not present', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));

    state = resolve(state, 'req-missing');

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-a']);
  });
});

describe('reset: full replace', () => {
  it('replaces the entire queue with the given list, in the given order', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));

    state = reset(state, [makeRequest('req-x'), makeRequest('req-y'), makeRequest('req-z')]);

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-x', 'req-y', 'req-z']);
  });

  it('replaces a non-empty queue with an empty list', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));

    state = reset(state, []);

    expect(size(state)).toBe(0);
    expect(head(state)).toBeNull();
  });

  it('keeps the displayed record of a surviving id, drops it for a vanished one, and clears every in-flight mark', () => {
    // A reconnect resends the same pending list, so a request the user is
    // already looking at must not be counted as never displayed once it is
    // withdrawn; only the record of an id the daemon no longer reports is
    // stale. In-flight marks are cleared regardless: the decision's round
    // trip may have been lost with the connection, so it may be retried.
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-gone'));
    state = markShown(state, 'req-a');
    state = markShown(state, 'req-gone');
    state = markInFlight(state, 'req-a');

    state = reset(state, [makeRequest('req-a')]);

    expect(wasShown(state, 'req-a')).toBe(true);
    expect(wasShown(state, 'req-gone')).toBe(false);
    expect(state.inFlightIds.size).toBe(0);
  });
});

describe('head and size', () => {
  it('size counts every entry currently in the queue', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));
    state = enqueue(state, makeRequest('req-c'));

    expect(size(state)).toBe(3);
  });

  it('head is null once every entry has been removed', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = withdraw(state, 'req-a');

    expect(head(state)).toBeNull();
  });
});

describe('markShown / wasShown: the displayed-once record', () => {
  it('a freshly enqueued request has not been shown', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));

    expect(wasShown(state, 'req-a')).toBe(false);
  });

  it('markShown makes wasShown return true for that id', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = markShown(state, 'req-a');

    expect(wasShown(state, 'req-a')).toBe(true);
  });

  it('wasShown is false for an id that was never enqueued', () => {
    const state = emptyQueue();
    expect(wasShown(state, 'req-never-seen')).toBe(false);
  });

  it('marking one request shown does not mark a different request shown', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));
    state = markShown(state, 'req-a');

    expect(wasShown(state, 'req-b')).toBe(false);
  });

  /**
   * The scenario this queue exists to support: a caller reads `wasShown`
   * immediately before removing an entry, so a request that expired without
   * ever being displayed is distinguishable from one the user saw and let
   * time out.
   */
  it('distinguishes a withdrawn-while-unseen request from a withdrawn-after-shown request', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-unseen'));
    state = enqueue(state, makeRequest('req-seen'));
    state = markShown(state, 'req-seen');

    const unseenWasShown = wasShown(state, 'req-unseen');
    const seenWasShown = wasShown(state, 'req-seen');

    state = withdraw(state, 'req-unseen');
    state = withdraw(state, 'req-seen');

    expect(unseenWasShown).toBe(false);
    expect(seenWasShown).toBe(true);
    expect(size(state)).toBe(0);
  });
});

// ---------------------------------------------------------------------------
// In-flight tracking: `decideApproval` marks a
// request in-flight before invoking `decide_approval` and passes it through
// `failDecision` on failure, so the dialog does not re-offer a request whose decision is still
// in transit, without needing an optimistic removal that a failed round trip
// would then have to undo.
// ---------------------------------------------------------------------------

describe('markInFlight / failDecision: head() and size()', () => {
  it('head() skips an in-flight request and offers the next one instead', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));
    state = markInFlight(state, 'req-a');

    expect(head(state)?.request_id).toBe('req-b');
  });

  it('head() is null when every remaining request is in-flight', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = markInFlight(state, 'req-a');

    expect(head(state)).toBeNull();
  });

  it('size() counts an in-flight request (it is still pending, just not offered), awaitingAnswerCount() does not', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));
    expect(awaitingAnswerCount(state)).toBe(2);
    state = markInFlight(state, 'req-a');

    expect(size(state)).toBe(2);
    expect(awaitingAnswerCount(state)).toBe(1);
  });

  it('failDecision makes head() offer the request again, and awaitingAnswerCount() count it again', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = markInFlight(state, 'req-a');
    expect(awaitingAnswerCount(state)).toBe(0);
    state = failDecision(state, 'req-a', LINE);

    expect(head(state)?.request_id).toBe('req-a');
    expect(awaitingAnswerCount(state)).toBe(1);
  });

  it('awaitingAnswerCount() falls by one per answer, and a reply that removes an answered request does not move it', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));
    state = enqueue(state, makeRequest('req-c'));
    const answerHead = (queue: ApprovalQueueState): ApprovalQueueState => {
      const shown = head(queue);
      expect(shown).not.toBeNull();
      return markInFlight(queue, shown?.request_id ?? '');
    };
    expect(awaitingAnswerCount(state)).toBe(3);

    state = answerHead(state);
    expect(awaitingAnswerCount(state)).toBe(2);
    state = answerHead(state);
    expect(awaitingAnswerCount(state)).toBe(1);
    state = settleDecision(state, 'req-a', 'decided');
    expect(awaitingAnswerCount(state)).toBe(1);
    state = settleDecision(state, 'req-b', 'unconfirmed');
    expect(awaitingAnswerCount(state)).toBe(1);

    state = answerHead(state);
    expect(awaitingAnswerCount(state)).toBe(0);
    state = resolve(state, 'req-c');
    expect(awaitingAnswerCount(state)).toBe(0);
    expect(size(state)).toBe(1);
  });

  it('marking one request in-flight does not affect another', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = enqueue(state, makeRequest('req-b'));
    state = markInFlight(state, 'req-a');

    expect(head(state)?.request_id).toBe('req-b');
    state = failDecision(state, 'req-b', LINE);
    expect(head(state)?.request_id).toBe('req-b');
  });
});

// ---------------------------------------------------------------------------
// `settleDecision` applies the answer to a decision that reached the daemon.
// 'unconfirmed' means the write failed or the connection ended before the
// daemon answered, so it may have been applied: it is neither offered again
// nor marked failed until the daemon's pending list (`reset`) or a withdrawal
// settles it.
// ---------------------------------------------------------------------------

describe('settleDecision: the answer to a decision that was sent', () => {
  const from = (windowId: string) => ({ requester: requesterWindow(windowId) });

  /** A (from w-1) and B (from w-2) pending, A's decision in flight. */
  function sendingA(): ApprovalQueueState {
    const state = enqueue(
      enqueue(emptyQueue(), makeRequest('req-a', from('w-1'))),
      makeRequest('req-b', from('w-2'))
    );
    return markInFlight(state, 'req-a');
  }

  it.each(['decided', 'not_pending'] as const)('removes the request on %s', (outcome) => {
    const state = settleDecision(sendingA(), 'req-a', outcome);

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-b']);
    expect(state.inFlightIds.has('req-a')).toBe(false);
    expect(decisionFailure(state, 'req-a')).toBeNull();
    expect([...windowsAwaitingPermission(state)]).toEqual(['w-2']);
  });

  it('keeps an unconfirmed decision in flight: not offered again, no failure note, its window still marked', () => {
    const state = settleDecision(sendingA(), 'req-a', 'unconfirmed');

    expect(size(state)).toBe(2);
    expect(head(state)?.request_id).toBe('req-b');
    expect(decisionFailure(state, 'req-a')).toBeNull();
    expect([...windowsAwaitingPermission(state)].sort()).toEqual(['w-1', 'w-2']);

    const alone = markInFlight(enqueue(emptyQueue(), makeRequest('req-a')), 'req-a');
    expect(head(settleDecision(alone, 'req-a', 'unconfirmed'))).toBeNull();
  });
});

describe('resolve / withdraw: also drop the id from inFlightIds', () => {
  it('resolve removes an in-flight id from inFlightIds as well as from items', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = markInFlight(state, 'req-a');

    state = resolve(state, 'req-a');

    expect(size(state)).toBe(0);
    // If the id were left in inFlightIds, re-enqueuing the same id (e.g.
    // after a reconnect that never went through reset) would wrongly stay
    // hidden from head() forever.
    state = enqueue(state, makeRequest('req-a'));
    expect(head(state)?.request_id).toBe('req-a');
  });

  it('withdraw removes an in-flight id from inFlightIds as well as from items', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = markInFlight(state, 'req-a');

    state = withdraw(state, 'req-a');
    state = enqueue(state, makeRequest('req-a'));

    expect(head(state)?.request_id).toBe('req-a');
  });
});

describe('reset: empties inFlightIds', () => {
  it('a request that survives a reset (daemon resent the same id) is offered again, not hidden as in-flight', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = markInFlight(state, 'req-a');

    state = reset(state, [makeRequest('req-a')]);

    expect(head(state)?.request_id).toBe('req-a');
  });
});

// ---------------------------------------------------------------------------
// `merge` applies a list this side pulled, rather than one the daemon pushed.
// The pull and the push are separate routes with no
// guaranteed relative order, so a request that arrived by push while the pull
// was in flight must survive the pull's result being applied -- which rules
// out the full replace `reset` performs.
// ---------------------------------------------------------------------------

describe('merge: applies a pulled list on top of what is already queued', () => {
  it('adds no second entry for an id that is already queued', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a', { tool: 'close_window' }));

    state = merge(state, [makeRequest('req-a', { tool: 'interrupt_window' })]);

    expect(size(state)).toBe(1);
    expect(head(state)?.tool).toBe('close_window');
  });

  it('appends an id the queue does not hold yet, at the end', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));

    state = merge(state, [makeRequest('req-a'), makeRequest('req-b')]);

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-a', 'req-b']);
  });

  it('keeps an id that is queued locally but absent from the merged list', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-pushed'));
    state = enqueue(state, makeRequest('req-b'));

    state = merge(state, [makeRequest('req-b')]);

    expect(state.items.map((entry) => entry.request_id)).toEqual(['req-pushed', 'req-b']);
  });

  it('changes neither the displayed record nor the in-flight marks', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-a'));
    state = markShown(state, 'req-a');
    state = markInFlight(state, 'req-a');

    state = merge(state, [makeRequest('req-a'), makeRequest('req-b')]);

    expect(wasShown(state, 'req-a')).toBe(true);
    expect([...state.inFlightIds]).toEqual(['req-a']);
    expect(head(state)?.request_id).toBe('req-b');
  });
});

describe('reset: which requests count as displayed', () => {
  it('keeps the displayed record of requests that survive and starts a request that is new as not displayed', () => {
    let state = emptyQueue();
    state = enqueue(state, makeRequest('req-old'));
    state = enqueue(state, makeRequest('req-gone'));
    state = markShown(state, 'req-old');
    state = markShown(state, 'req-gone');

    state = reset(state, [makeRequest('req-old'), makeRequest('req-new')]);

    expect(wasShown(state, 'req-old')).toBe(true);
    expect(wasShown(state, 'req-new')).toBe(false);
    expect(wasShown(state, 'req-gone')).toBe(false);
  });

  it('drops every in-flight mark', () => {
    let state = enqueue(emptyQueue(), makeRequest('req-a'));
    state = markInFlight(state, 'req-a');

    state = reset(state, [makeRequest('req-a')]);

    expect(head(state)?.request_id).toBe('req-a');
  });
});

describe('in-flight marks: edges', () => {
  it('clears only the named request, and ignores one that was never marked', () => {
    let state = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-b'));
    state = markInFlight(markInFlight(state, 'req-a'), 'req-b');

    state = failDecision(state, 'req-a', LINE);
    state = failDecision(state, 'req-unknown', LINE);

    expect(head(state)?.request_id).toBe('req-a');
    state = markInFlight(state, 'req-a');
    expect(head(state)).toBeNull();
  });

  it('releases the in-flight mark of a request that is withdrawn, so it can be offered if it returns', () => {
    let state = markInFlight(enqueue(emptyQueue(), makeRequest('req-a')), 'req-a');

    state = withdraw(state, 'req-a');
    state = enqueue(state, makeRequest('req-a'));

    expect(head(state)?.request_id).toBe('req-a');
  });

  it('keeps the in-flight mark of the other requests when one is withdrawn', () => {
    let state = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-b'));
    state = markInFlight(state, 'req-b');

    state = withdraw(state, 'req-a');

    expect(head(state)).toBeNull();
    expect(size(state)).toBe(1);
  });
});

// ---------------------------------------------------------------------------
// A failed decision is remembered per request, because `head` skips in-flight
// requests: while one decision is being sent the dialog shows another request,
// and a note about the failure must only ever appear on the request whose
// decision did not get through.
// ---------------------------------------------------------------------------

describe('failDecision / decisionFailure: which request carries the failure note', () => {
  /** A and B pending, A's decision in flight, so the dialog shows B. */
  function sendingA(): ApprovalQueueState {
    let state = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-b'));
    state = markInFlight(state, 'req-a');
    expect(head(state)?.request_id).toBe('req-b');
    return state;
  }

  it('puts no note on the request that was shown while the failed one was in flight', () => {
    const state = failDecision(sendingA(), 'req-a', LINE);

    expect(decisionFailure(state, 'req-b')).toBeNull();
  });

  it('puts no note on the head while the failed request is being sent again', () => {
    let state = failDecision(sendingA(), 'req-a', LINE);
    state = markInFlight(state, 'req-a');

    const shown = head(state);
    expect(shown?.request_id).toBe('req-b');
    expect(decisionFailure(state, shown?.request_id ?? '')).toBeNull();
  });

  it('puts the note on the failed request once it is the head again', () => {
    let state = failDecision(sendingA(), 'req-a', LINE);
    state = resolve(state, 'req-b');

    const shown = head(state);
    expect(shown?.request_id).toBe('req-a');
    expect(decisionFailure(state, shown?.request_id ?? '')).toBe(LINE);
  });

  it('remembers two failures, and shows each note when that request is the head', () => {
    let state = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-b'));
    state = markInFlight(markInFlight(state, 'req-a'), 'req-b');
    state = failDecision(failDecision(state, 'req-a', LINE), 'req-b', LINE);

    expect(head(state)?.request_id).toBe('req-a');
    expect(decisionFailure(state, 'req-a')).toBe(LINE);
    state = resolve(state, 'req-a');
    expect(head(state)?.request_id).toBe('req-b');
    expect(decisionFailure(state, 'req-b')).toBe(LINE);
  });

  it('ignores a failure for a request whose decision is not in flight', () => {
    const state = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-b'));

    const after = failDecision(state, 'req-b', LINE);

    expect(decisionFailure(after, 'req-b')).toBeNull();
    expect(head(after)?.request_id).toBe('req-a');
  });

  it('ignores a failure that lands after the request was withdrawn, so a later request with that id has no note', () => {
    let state = withdraw(sendingA(), 'req-a');

    state = failDecision(state, 'req-a', LINE);

    expect(holds(state, 'req-a')).toBe(false);
    state = enqueue(state, makeRequest('req-a'));
    expect(decisionFailure(state, 'req-a')).toBeNull();
  });

  it('drops the note when the failed request is decided, and keeps the note of another', () => {
    let state = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-b'));
    state = markInFlight(markInFlight(state, 'req-a'), 'req-b');
    state = failDecision(failDecision(state, 'req-a', LINE), 'req-b', LINE);

    state = resolve(state, 'req-a');
    state = enqueue(state, makeRequest('req-a'));

    expect(decisionFailure(state, 'req-a')).toBeNull();
    expect(decisionFailure(state, 'req-b')).toBe(LINE);
  });

  it('drops the note when the failed request is withdrawn, and keeps the note of another', () => {
    let state = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-b'));
    state = markInFlight(markInFlight(state, 'req-a'), 'req-b');
    state = failDecision(failDecision(state, 'req-a', LINE), 'req-b', LINE);

    state = withdraw(state, 'req-a');
    state = enqueue(state, makeRequest('req-a'));

    expect(decisionFailure(state, 'req-a')).toBeNull();
    expect(decisionFailure(state, 'req-b')).toBe(LINE);
  });

  it('drops every note on reset, even for an id the replacement list still holds', () => {
    let state = failDecision(sendingA(), 'req-a', LINE);

    state = reset(state, [makeRequest('req-a'), makeRequest('req-b')]);

    expect(decisionFailure(state, 'req-a')).toBeNull();
    expect(state.decisionFailures.size).toBe(0);
  });

  it('keeps the note across a merge, which removes no request', () => {
    let state = failDecision(sendingA(), 'req-a', LINE);

    state = merge(state, [makeRequest('req-b'), makeRequest('req-c')]);

    expect(decisionFailure(state, 'req-a')).toBe(LINE);
  });
});

describe('windowsAwaitingPermission: which windows wear the permission mark', () => {
  const from = (windowId: string | null) => ({
    requester:
      windowId === null
        ? { kind: 'external' as const, window_id: null, name: null }
        : requesterWindow(windowId),
  });

  it('holds the window that asked, and leaves out a request that did not come from a window', () => {
    let state = enqueue(emptyQueue(), makeRequest('req-a', from('w-1')));
    state = enqueue(state, makeRequest('req-b', from(null)));
    state = enqueue(state, makeRequest('req-c', from('w-2')));

    expect([...windowsAwaitingPermission(state)].sort()).toEqual(['w-1', 'w-2']);
  });

  it('counts a window once however many of its requests are pending, and still while one is in flight', () => {
    let state = enqueue(emptyQueue(), makeRequest('req-a', from('w-1')));
    state = enqueue(state, makeRequest('req-b', from('w-1')));
    state = markInFlight(state, 'req-a');

    expect([...windowsAwaitingPermission(state)]).toEqual(['w-1']);
  });

  it('drops the window when its request is withdrawn, and is empty for an empty queue', () => {
    const state = enqueue(emptyQueue(), makeRequest('req-a', from('w-1')));

    expect(windowsAwaitingPermission(withdraw(state, 'req-a')).size).toBe(0);
    expect(windowsAwaitingPermission(emptyQueue()).size).toBe(0);
  });
});

// ---------------------------------------------------------------------------
// A request arrives when a change to the queue puts its id there for the first
// time, whichever of the three routes made the change. `holds` only keeps
// `enqueue` from adding an id twice.
// ---------------------------------------------------------------------------

describe('holds: whether the queue already has a request', () => {
  it('is false for an id the queue does not hold and true once it is enqueued', () => {
    const state = emptyQueue();
    expect(holds(state, 'req-a')).toBe(false);
    expect(holds(enqueue(state, makeRequest('req-a')), 'req-a')).toBe(true);
    expect(holds(enqueue(state, makeRequest('req-a')), 'req-b')).toBe(false);
  });

  it('holds a request whose decision is in flight, and not one that was resolved or withdrawn', () => {
    let state = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-b'));
    state = markInFlight(state, 'req-a');

    expect(holds(state, 'req-a')).toBe(true);
    expect(holds(resolve(state, 'req-a'), 'req-a')).toBe(false);
    expect(holds(withdraw(state, 'req-b'), 'req-b')).toBe(false);
  });
});

describe('newlyHeld: the requests a change put in the queue for the first time', () => {
  async function newlyHeldOf() {
    const { newlyHeld } = await import('./approval-queue');
    return (before: ApprovalQueueState, after: ApprovalQueueState): string[] =>
      newlyHeld(before, after).map((request) => request.request_id);
  }

  it('returns a pushed request that is new, and nothing for a resend of one already queued', async () => {
    const arrivals = await newlyHeldOf();
    const empty = emptyQueue();
    const withA = enqueue(empty, makeRequest('req-a'));

    expect(arrivals(empty, withA)).toEqual(['req-a']);
    expect(arrivals(withA, enqueue(withA, makeRequest('req-a')))).toEqual([]);
    expect(arrivals(withA, enqueue(withA, makeRequest('req-b')))).toEqual(['req-b']);
  });

  it('hands back the queued request itself', async () => {
    const { newlyHeld } = await import('./approval-queue');
    const request = makeRequest('req-a', { tool: 'open_window' });
    const after = enqueue(emptyQueue(), request);

    expect(newlyHeld(emptyQueue(), after)).toEqual([request]);
  });

  it('returns every request of a reset that starts from an empty queue, in the order the reset gave', async () => {
    const arrivals = await newlyHeldOf();
    const empty = emptyQueue();

    expect(
      arrivals(
        empty,
        reset(empty, [makeRequest('req-c'), makeRequest('req-a'), makeRequest('req-b')])
      )
    ).toEqual(['req-c', 'req-a', 'req-b']);
  });

  it('returns only the requests a reset adds, in its order, and none that were queued before it', async () => {
    const arrivals = await newlyHeldOf();
    let before = enqueue(enqueue(emptyQueue(), makeRequest('req-a')), makeRequest('req-x'));
    before = markInFlight(before, 'req-x');
    const after = reset(before, [
      makeRequest('req-b'),
      makeRequest('req-a'),
      makeRequest('req-x'),
      makeRequest('req-c'),
    ]);

    expect(arrivals(before, after)).toEqual(['req-b', 'req-c']);
  });

  it('returns nothing for the resend that follows a registration reset', async () => {
    const arrivals = await newlyHeldOf();
    const afterReset = reset(enqueue(emptyQueue(), makeRequest('req-a')), [
      makeRequest('req-a'),
      makeRequest('req-b'),
    ]);
    const afterA = enqueue(afterReset, makeRequest('req-a'));

    expect(arrivals(afterReset, afterA)).toEqual([]);
    expect(arrivals(afterA, enqueue(afterA, makeRequest('req-b')))).toEqual([]);
  });

  it('returns only the requests a merge adds, in its order', async () => {
    const arrivals = await newlyHeldOf();
    const before = enqueue(emptyQueue(), makeRequest('req-a'));
    const after = merge(before, [makeRequest('req-c'), makeRequest('req-a'), makeRequest('req-b')]);

    expect(arrivals(before, after)).toEqual(['req-c', 'req-b']);
  });

  it('returns nothing for a push of a request a pull already merged in after a WebView reload', async () => {
    const arrivals = await newlyHeldOf();
    const merged = merge(emptyQueue(), [makeRequest('req-a')]);

    expect(arrivals(emptyQueue(), merged)).toEqual(['req-a']);
    expect(arrivals(merged, enqueue(merged, makeRequest('req-a')))).toEqual([]);
    expect(arrivals(merged, enqueue(merged, makeRequest('req-new')))).toEqual(['req-new']);
  });
});

describe('whose request is asked next', () => {
  const from = (windowId: string, requestId: string) =>
    makeRequest(requestId, { requester: requesterWindow(windowId) });
  const queueOf = (...requests: ApprovalRequest[]) => requests.reduce(enqueue, emptyQueue());
  const idsOf = (state: ApprovalQueueState) => state.items.map((entry) => entry.request_id);
  /** The queue with its first request put on screen. */
  const drawFirst = (state: ApprovalQueueState) =>
    markDrawn(state, head(state)?.request_id ?? 'nothing to draw');

  it('keeps the order requests come in while each is from another window', () => {
    const queue = queueOf(from('a', 'a1'), from('b', 'b1'), from('c', 'c1'));

    expect(idsOf(queue)).toEqual(['a1', 'b1', 'c1']);
    expect(idsOf(drawFirst(queue))).toEqual(['a1', 'b1', 'c1']);
  });

  it('takes one request of each in turn, those of one window in the order they came', () => {
    let queue = queueOf(
      from('a', 'a1'),
      from('a', 'a2'),
      from('a', 'a3'),
      from('b', 'b1'),
      from('b', 'b2')
    );

    const asked: string[] = [];
    while (size(queue) > 0) {
      queue = drawFirst(queue);
      const { request_id } = head(queue) ?? { request_id: 'none' };
      asked.push(request_id);
      queue = resolve(queue, request_id);
    }

    expect(asked).toEqual(['a1', 'b1', 'a2', 'b2', 'a3']);
  });

  it('lets one request at most of a window that asks again each time go ahead of another window, after the one on screen', () => {
    let queue = drawFirst(queueOf(...[1, 2, 3, 4].map((n) => from('a', `a${n}`))));
    queue = enqueue(queue, from('b', 'b1'));

    const asked: string[] = [];
    for (let n = 5; n < 12; n += 1) {
      const { request_id } = head(queue) ?? { request_id: 'none' };
      asked.push(request_id);
      queue = drawFirst(enqueue(resolve(queue, request_id), from('a', `a${n}`)));
    }

    expect(asked.indexOf('b1')).toBe(2);
  });

  /** What is asked while each request that is settled is followed by one from a window not seen before. */
  const askedWithNewcomers = (start: ApprovalQueueState, count: number): string[] => {
    const asked: string[] = [];
    let queue = start;
    for (let n = 0; n < count; n += 1) {
      queue = drawFirst(queue);
      const { request_id } = head(queue) ?? { request_id: 'none' };
      asked.push(request_id);
      queue = enqueue(resolve(queue, request_id), from(`new-${n}`, `new-${n}`));
    }
    return asked;
  };

  it('puts new windows behind the second request of one that has had a turn, however many come', () => {
    const queue = queueOf(from('a', 'a1'), from('b', 'b1'), from('a', 'a2'), from('a', 'a3'));

    // The third stands behind those who came before the second was on screen, and no others.
    expect(askedWithNewcomers(queue, 7)).toEqual([
      'a1',
      'b1',
      'a2',
      'new-0',
      'new-1',
      'a3',
      'new-2',
    ]);
  });

  it('puts new windows behind one that asked again after its turn', () => {
    const queue = drawFirst(queueOf(from('a', 'a1'), from('b', 'b1')));
    const again = enqueue(resolve(queue, 'a1'), from('a', 'a2'));

    expect(askedWithNewcomers(again, 4)).toEqual(['b1', 'a2', 'new-0', 'new-1']);
  });

  it('puts a window that asks again behind one that waits, also when nobody waited in between', () => {
    for (const queue of [
      drawFirst(queueOf(from('a', 'a1'))),
      resolve(drawFirst(queueOf(from('a', 'a1'))), 'a1'),
    ]) {
      const next = [from('b', 'b1'), from('a', 'a2')].reduce(enqueue, queue);
      expect(idsOf(next).filter((id) => id !== 'a1')).toEqual(['b1', 'a2']);
    }
  });

  it.each([
    ['a decision that failed', (queue: ApprovalQueueState) => failDecision(queue, 'a1', LINE)],
    [
      'a new connection',
      (queue: ApprovalQueueState) => reset(queue, [from('a', 'a1'), from('b', 'b1')]),
    ],
  ])('offers a request again behind the one on screen by then, after %s', (_, offerAgain) => {
    const sent = markInFlight(drawFirst(queueOf(from('a', 'a1'), from('b', 'b1'))), 'a1');

    expect(idsOf(offerAgain(drawFirst(sent)))).toEqual(['b1', 'a1']);
  });

  it('keeps no line but its last one, once nobody waits', () => {
    let queue = emptyQueue();
    for (const windowId of ['a', 'b', 'c']) {
      queue = drawFirst(enqueue(queue, from(windowId, windowId)));
    }
    queue = ['a', 'b', 'c'].reduce(resolve, queue);

    expect(queue.turns).toHaveLength(1);
    expect(queue.drawnIds).toEqual([]);
  });

  it('counts all that is no window as one', () => {
    const client = (requestId: string, kind: 'external' | 'unknown') =>
      makeRequest(requestId, { requester: { kind } as ApprovalRequest['requester'] });
    const queue = queueOf(client('x1', 'external'), client('x2', 'unknown'), from('a', 'a1'));

    expect(idsOf(queue)).toEqual(['x1', 'a1', 'x2']);
  });

  it('puts nothing ahead of a request that is on screen, nor of one on screen in the other place', () => {
    const queue = markDrawn(
      drawFirst(queueOf(from('a', 'a1'), from('a', 'a2'), from('b', 'b1'))),
      'b1'
    );

    expect(idsOf([from('c', 'c1'), from('d', 'd1')].reduce(enqueue, queue)).slice(0, 2)).toEqual([
      'a1',
      'b1',
    ]);
  });

  it.each([
    ['a whole new list', reset],
    ['a list that was pulled', merge],
  ])('asks in turn, and leaves what is on screen there, after %s', (_, take) => {
    const queue = markDrawn(queueOf(from('a', 'a1'), from('a', 'a2'), from('b', 'b1')), 'b1');

    const next = take(queue, [
      from('a', 'a1'),
      from('a', 'a2'),
      from('b', 'b1'),
      from('b', 'b2'),
      from('c', 'c1'),
    ]);

    expect(idsOf(next)).toEqual(['b1', 'a1', 'b2', 'c1', 'a2']);
  });
});

describe('askedIn', () => {
  const external: ApprovalRequest['requester'] = { kind: 'external', window_id: null, name: null };
  const queued = [
    makeRequest('other', { requester: requesterWindow('w-other') }),
    makeRequest('shown-1', { requester: requesterWindow('w-shown') }),
    makeRequest('client', { requester: external }),
    makeRequest('shown-2', { requester: requesterWindow('w-shown') }),
  ].reduce(enqueue, emptyQueue());
  const idsOf = (state: ApprovalQueueState): string[] => state.items.map((r) => r.request_id);

  it('asks in the band only for the window in view, and for all else in the card', () => {
    const asked = askedIn(queued, 'w-shown');

    expect(idsOf(asked.band)).toEqual(['shown-1', 'shown-2']);
    expect(idsOf(asked.card)).toEqual(['other', 'client']);
  });

  it('asks for everything in the card while no band is in view', () => {
    const asked = askedIn(queued, null);

    expect(idsOf(asked.band)).toEqual([]);
    expect(asked.card.items).toEqual(queued.items);
  });

  it('leaves the request the card shows there when one comes over from a band', () => {
    const queue = markDrawn(markDrawn(queued, 'shown-1'), 'other');

    const inView = { band: 'shown-1', card: 'other' };
    expect(idsOf(askedIn(queue, null, inView).card).slice(0, 2)).toEqual(['other', 'shown-1']);
    // One that is asked in the band by now does not stay.
    const moved = askedIn(queue, 'w-shown', { band: null, card: 'shown-1' });
    expect(idsOf(moved.card)[0]).toBe('other');
  });

  it('leaves the request a band shows there when one before it is offered again', () => {
    const sent = markInFlight(queued, 'shown-1');
    const failed = failDecision(sent, 'shown-1', LINE);
    const inView = { band: 'shown-2', card: null };

    expect(idsOf(askedIn(failed, 'w-shown', inView).band)).toEqual(['shown-2', 'shown-1']);
  });

  it('goes on to the next request of the window while the first is on its way, and back if it failed', () => {
    const sent = markInFlight(queued, 'shown-1');
    expect(head(askedIn(sent, 'w-shown').band)?.request_id).toBe('shown-2');
    expect(awaitingAnswerCount(askedIn(sent, 'w-shown').band)).toBe(1);

    const failed = failDecision(sent, 'shown-1', LINE);
    expect(head(askedIn(failed, 'w-shown').band)?.request_id).toBe('shown-1');
  });
});

describe('askedAtOnce', () => {
  const inBand = requesterWindow('w-shown');
  const elsewhere = requesterWindow('w-other');
  const queueOf = (...places: ('band' | 'card')[]): ApprovalQueueState =>
    places
      .map((place, index) =>
        makeRequest(`${index}`, { requester: place === 'band' ? inBand : elsewhere })
      )
      .reduce(enqueue, emptyQueue());
  const READY = { isBandReady: true, isCardReady: true, haveRoom: true, inView: [] };
  const at = (isShown: boolean, awaitingCount: number) => ({ isShown, awaitingCount });

  it.each([
    ['the band alone', ['band', 'band'], {}, at(true, 2), at(false, 2)],
    ['the card alone', ['card'], {}, at(false, 1), at(true, 1)],
    ['both where there is room', ['card', 'band', 'card'], {}, at(true, 1), at(true, 2)],
    [
      'the band, when its request is older',
      ['band', 'card', 'card'],
      { haveRoom: false },
      at(true, 3),
      at(false, 3),
    ],
    [
      'the card, when its request is older',
      ['card', 'band', 'band'],
      { haveRoom: false },
      at(false, 3),
      at(true, 3),
    ],
    [
      'the older band while the card is not measured',
      ['band', 'card'],
      { isCardReady: false },
      at(true, 2),
      at(false, 2),
    ],
    [
      'nothing yet while the older card is not measured',
      ['card', 'band'],
      { isCardReady: false },
      at(false, 2),
      at(false, 2),
    ],
    [
      'the band that is in view until the older card is measured',
      ['card', 'band'],
      { isCardReady: false, inView: ['1', null] },
      at(true, 2),
      at(false, 2),
    ],
    [
      'the card that is in view until the older band is measured',
      ['band', 'card'],
      { isBandReady: false, inView: [null, '1'] },
      at(false, 2),
      at(true, 2),
    ],
    [
      'only the older card once it is measured, whatever was in view',
      ['card', 'band'],
      { haveRoom: false, inView: ['1', null] },
      at(false, 2),
      at(true, 2),
    ],
  ] as const)('shows %s', (_, places, now, band, card) => {
    const state = queueOf(...places);
    expect(askedAtOnce(state, askedIn(state, 'w-shown'), { ...READY, ...now })).toEqual({
      band,
      card,
    });
  });

  it('goes on to the other place once the older request is answered', () => {
    const sent = markInFlight(queueOf('band', 'card'), '0');
    expect(askedAtOnce(sent, askedIn(sent, 'w-shown'), { ...READY, haveRoom: false })).toEqual({
      band: at(false, 1),
      card: at(true, 1),
    });
  });
});

describe('how long a request still waits', () => {
  const asked = (id: string, remaining_ms?: number) =>
    makeRequest(id, remaining_ms === undefined ? {} : { remaining_ms });

  it('counts down from when the request was handed over, and stops at zero', () => {
    const state = enqueueAt(emptyQueue(), asked('req-a', 60_000), 1_000);
    expect(remainingMs(state, 'req-a', 1_000)).toBe(60_000);
    expect(remainingMs(state, 'req-a', 14_000)).toBe(47_000);
    expect(remainingMs(state, 'req-a', 90_000)).toBe(0);
  });

  it('is not known for a request the daemon did not say it of, nor for one that is gone', () => {
    const state = enqueueAt(enqueueAt(emptyQueue(), asked('req-a'), 0), asked('req-b', 5_000), 0);
    expect(remainingMs(state, 'req-a', 0)).toBeNull();
    expect(remainingMs(withdraw(state, 'req-b'), 'req-b', 0)).toBeNull();
  });

  it('keeps counting when a pull lists the request again, and takes what a whole new list says', () => {
    const state = enqueueAt(emptyQueue(), asked('req-a', 60_000), 0);
    const pulled = mergeAt(state, [asked('req-a', 60_000), asked('req-b', 30_000)], 10_000);
    expect(remainingMs(pulled, 'req-a', 10_000)).toBe(50_000);
    expect(remainingMs(pulled, 'req-b', 10_000)).toBe(30_000);

    const replaced = resetAt(pulled, [asked('req-a', 45_000)], 20_000);
    expect(remainingMs(replaced, 'req-a', 20_000)).toBe(45_000);
    expect(remainingMs(replaced, 'req-b', 20_000)).toBeNull();
  });
});
