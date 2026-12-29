/**
 * What is left of a request for permission that ended while the keyboard was on it: it stays in its
 * place, with a button to leave it, so that a key meant to answer it goes nowhere else. Pure: the
 * shell tells where the keyboard is.
 */
import type { FocusSite } from './approval-focus';
import {
  awaitingAnswerCount,
  head,
  isAwaitingAnswer,
  type ApprovalQueueState,
  type AskedIn,
  type AskedPlace,
} from './approval-queue';
import type { HeadlineParts, WithdrawReason } from './approval-types';

/** Why a request ended: as the daemon said, or missing from what waits after a new connection. */
export type EndReason = WithdrawReason | 'reconnected';

export interface EndedRequest {
  requestId: string;
  /** The window whose band it was asked in, `null` for the card. */
  windowId: string | null;
  headline: HeadlineParts;
  reason: EndReason;
}

/** Where the keyboard is, as far as what is asked goes. */
export interface KeyboardPlace {
  /** The request it came to last, `null` once it has gone elsewhere on the page. */
  onRequest: string | null;
  /** Where it is now: a dialog over the request, for one, gives it back. */
  site: FocusSite;
}

/**
 * Whether the end of a request leaves something in its place: only where the keyboard is on it, or
 * comes back to it, and the user has not answered it.
 * @param state the queue that still holds the request
 */
export function staysAfterEnd(
  state: ApprovalQueueState,
  requestId: string,
  drawnIds: readonly (string | null)[],
  { onRequest, site }: KeyboardPlace
): boolean {
  return (
    onRequest === requestId &&
    site !== 'page' &&
    drawnIds.includes(requestId) &&
    isAwaitingAnswer(state, requestId)
  );
}

/**
 * What the two places ask while one of them holds an ended request: nothing there, and in the
 * other its own first request, unless there is no room for it beside the ended one. While the user
 * is in another application nobody can close the ended one, so it gives way to a request it hides.
 * @param endedIn the place of the ended request
 * @param now whether the other place is measured, and the ended request; whether both fit at once;
 *   the ids of the requests in view until now; and whether the application is in front
 * @returns also how many wait where nothing says so but the ended request, and the request it gives
 *   way to, `null` for none
 */
export function askedBesideEnded(
  state: ApprovalQueueState,
  asked: AskedIn,
  endedIn: keyof AskedIn,
  now: {
    isOtherReady: boolean;
    isEndedReady: boolean;
    haveRoom: boolean;
    inView: readonly (string | null)[];
    isInFront: boolean;
  }
): Record<keyof AskedIn, AskedPlace> & { waitingCount: number; givesWayTo: string | null } {
  const other = endedIn === 'band' ? 'card' : 'band';
  const next = head(asked[other]);
  const isShown =
    next !== null &&
    now.isOtherReady &&
    (now.isEndedReady ? now.haveRoom : now.inView.includes(next.request_id));
  const lacksRoom = now.isOtherReady && now.isEndedReady && !now.haveRoom;
  const hidden = head(asked[endedIn]) ?? (lacksRoom ? next : null);
  const waitingCount = awaitingAnswerCount(isShown ? asked[endedIn] : state);
  const places = {
    [endedIn]: { isShown: false, awaitingCount: waitingCount },
    [other]: { isShown, awaitingCount: awaitingAnswerCount(asked[other]) },
  } as Record<keyof AskedIn, AskedPlace>;
  const givesWayTo = now.isInFront ? null : (hidden?.request_id ?? null);
  return { ...places, waitingCount, givesWayTo };
}
