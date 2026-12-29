/**
 * The queue of approval requests the daemon has handed this GUI to decide,
 * in the order they are asked, together with the record of which of them have
 * already been put in front of the user.
 *
 * Those who ask take turns, so that one that asks a lot does not keep the
 * others waiting. They stand in a line: whoever asks while nothing of theirs
 * waits goes to its end, and so does whoever had a request put on screen, so
 * nobody who comes later gets ahead of one who waits. What one asks for keeps
 * the order it came in, and a request that has been put on screen is never
 * overtaken.
 *
 * Pure state -> state: no IPC, no store, and no clock of its own -- what
 * depends on the time takes `now` from its caller.
 */
import type { UiText } from '../display/ui-text';
import type { DisplayLine } from '../display/untrusted-text';
import type { ApprovalRequest, DecideApprovalOutcome } from '../ipc/session-boundary';

/** The pending requests, and the ids that have been displayed at least once. */
export interface ApprovalQueueState {
  /** Pending requests, in the order they are asked. */
  readonly items: readonly ApprovalRequest[];
  /** Ids of the requests that have already been displayed. */
  readonly shownIds: ReadonlySet<string>;
  /**
   * Ids of the requests whose decision is currently in flight (sent to the
   * daemon, no reply yet). Still counted by {@link size}, but skipped by
   * {@link head}: a decision that is already on its way is not offered again.
   */
  readonly inFlightIds: ReadonlySet<string>;
  /**
   * The line to show for each request whose last decision failed to reach the
   * daemon, by request id. The failure note is shown only while one of these
   * is the displayed request.
   */
  readonly decisionFailures: ReadonlyMap<string, UiText | DisplayLine>;
  /** When the daemon denies each request by itself, on the caller's clock; none for one it did not say of. */
  readonly deadlines: ReadonlyMap<string, number>;
  /**
   * Ids of the pending requests that have been put on screen, in the order they were; one whose
   * decision did not take effect counts from when it is offered again.
   */
  readonly drawnIds: readonly string[];
  /** The line of those who take turns, the next one first; see {@link sourceOf}. */
  readonly turns: readonly string[];
}

/** A queue holding nothing. */
export function emptyQueue(): ApprovalQueueState {
  return {
    items: [],
    shownIds: new Set(),
    inFlightIds: new Set(),
    decisionFailures: new Map(),
    deadlines: new Map(),
    drawnIds: [],
    turns: [],
  };
}

/** Who takes a turn with `request`: its window, or all that is no window together. */
function sourceOf({ requester }: ApprovalRequest): string {
  return requester.kind === 'window' ? `window ${requester.window_id}` : 'no window';
}

/** `state` with its requests in the order they are asked; see the top of this file. */
function arrange(state: ApprovalQueueState): ApprovalQueueState {
  const { items, drawnIds, turns } = state;
  const drawn = drawnIds.flatMap((id) => items.find((entry) => entry.request_id === id) ?? []);
  const ahead = new Map<string, number>();
  const waiting = items
    .filter((entry) => !drawnIds.includes(entry.request_id))
    .map((request) => {
      const source = sourceOf(request);
      const round = ahead.get(source) ?? 0;
      ahead.set(source, round + 1);
      return { request, round, place: turns.indexOf(source) };
    })
    .sort((a, b) => a.round - b.round || a.place - b.place);
  return {
    ...state,
    items: [...drawn, ...waiting.map(({ request }) => request)],
    // Once nobody waits the line starts anew, so that it does not grow without end.
    turns: items.length === 0 ? turns.slice(-1) : turns,
  };
}

/** `turns` with `source` at the end of the line. */
function lineUp(turns: readonly string[], source: string): readonly string[] {
  return [...turns.filter((other) => other !== source), source];
}

/** `state` with `request`, not in its turn yet; whoever asks keeps a place they wait in. */
function add(
  state: ApprovalQueueState,
  request: ApprovalRequest,
  nowMs: number
): ApprovalQueueState {
  const source = sourceOf(request);
  const isWaiting = state.items.some(
    (entry) => sourceOf(entry) === source && !state.drawnIds.includes(entry.request_id)
  );
  return {
    ...state,
    items: [...state.items, request],
    deadlines: withDeadline(state.deadlines, request, nowMs),
    turns: isWaiting ? state.turns : lineUp(state.turns, source),
  };
}

/** `drawnIds` with those of `ids` it holds behind the others. */
function behindDrawn(drawnIds: readonly string[], ids: ReadonlySet<string>): readonly string[] {
  return [...drawnIds.filter((id) => !ids.has(id)), ...drawnIds.filter((id) => ids.has(id))];
}

/** `deadlines` with that of `request`, which was handed over at `nowMs`. */
function withDeadline(
  deadlines: ReadonlyMap<string, number>,
  { request_id, remaining_ms }: ApprovalRequest,
  nowMs: number
): ReadonlyMap<string, number> {
  return remaining_ms === undefined
    ? deadlines
    : new Map([...deadlines, [request_id, nowMs + remaining_ms]]);
}

/**
 * Adds `request` to the queue, in its turn. An id that is already queued is
 * ignored rather than replacing its entry: the daemon resends the whole
 * pending list whenever approver registration completes, so the same request
 * can arrive twice and must keep its place in line.
 * @param state the current queue
 * @param request the request the daemon submitted
 * @param nowMs when it was handed over, on a clock that never goes back
 */
export function enqueue(
  state: ApprovalQueueState,
  request: ApprovalRequest,
  nowMs: number
): ApprovalQueueState {
  if (holds(state, request.request_id)) {
    return state;
  }
  return arrange(add(state, request, nowMs));
}

/**
 * Whether the queue holds a request with `requestId`, in-flight ones included.
 * @param state the current queue
 * @param requestId the request's id
 */
export function holds(state: ApprovalQueueState, requestId: string): boolean {
  return state.items.some((entry) => entry.request_id === requestId);
}

/**
 * The requests a change put in the queue for the first time, in the order
 * `after` holds them. A request arrives by this one rule whichever route
 * changed the queue ({@link enqueue}, {@link reset} or {@link merge}), so a
 * resend of a queued id, or a push of one a pull already merged in, is not
 * an arrival.
 * @param before the queue before the change
 * @param after the queue the change returned
 */
export function newlyHeld(
  before: ApprovalQueueState,
  after: ApprovalQueueState
): ApprovalRequest[] {
  const known = new Set(before.items.map((entry) => entry.request_id));
  return after.items.filter((entry) => !known.has(entry.request_id));
}

/**
 * Removes a request the daemon withdrew (decided elsewhere, timed out, or its
 * requester disconnected).
 * @param state the current queue
 * @param requestId the withdrawn request's id
 */
export function withdraw(state: ApprovalQueueState, requestId: string): ApprovalQueueState {
  return removeRequest(state, requestId);
}

/**
 * Removes a request this GUI has just decided, so the queue stops offering it
 * while the decision is in flight.
 * @param state the current queue
 * @param requestId the decided request's id
 */
export function resolve(state: ApprovalQueueState, requestId: string): ApprovalQueueState {
  return removeRequest(state, requestId);
}

/**
 * Replaces the queue with the daemon's authoritative pending list, keeping
 * whose turn it is and the displayed record of every id that survived the replacement: a request
 * the user is already looking at has been displayed, whichever connection
 * reported it, and forgetting that would count it as never seen once it is
 * withdrawn. In-flight marks are dropped wholesale instead, because a
 * decision's round trip may have been lost with the connection and may be
 * retried; such a request comes behind the ones that are on screen by now.
 * @param state the current queue
 * @param requests the pending list the daemon reported
 * @param nowMs when it was handed over, on the clock of {@link enqueue}
 */
export function reset(
  state: ApprovalQueueState,
  requests: readonly ApprovalRequest[],
  nowMs: number
): ApprovalQueueState {
  const shownIds = new Set(
    requests.map((entry) => entry.request_id).filter((id) => state.shownIds.has(id))
  );
  const kept = requests.filter(({ request_id }) => holds(state, request_id));
  const isKept = (id: string): boolean => kept.some((entry) => entry.request_id === id);
  const survived: ApprovalQueueState = {
    items: kept,
    shownIds,
    inFlightIds: new Set(),
    decisionFailures: new Map(),
    deadlines: kept.reduce<ReadonlyMap<string, number>>(
      (deadlines, request) => withDeadline(deadlines, request, nowMs),
      new Map()
    ),
    drawnIds: behindDrawn(state.drawnIds, state.inFlightIds).filter(isKept),
    turns: state.turns,
  };
  return arrange(
    requests
      .filter(({ request_id }) => !isKept(request_id))
      .reduce((queue, request) => add(queue, request, nowMs), survived)
  );
}

/**
 * Applies a pending list this side pulled, on top of what is already queued:
 * ids the queue does not hold are added in the order given, ids it holds
 * keep their entry and their place, and ids the list does not mention are
 * left alone. The displayed record and the in-flight marks are untouched.
 *
 * Merging rather than replacing ({@link reset}) because a pull and the
 * daemon's own events are separate routes with no guaranteed relative order:
 * a request that arrived by event while the pull was in flight would be
 * dropped by a full replace, while an entry the pull no longer lists is
 * removed by the withdrawal event that reports it.
 * @param state the current queue
 * @param requests the pending list this side pulled
 * @param nowMs when it was handed over, on the clock of {@link enqueue}
 */
export function merge(
  state: ApprovalQueueState,
  requests: readonly ApprovalRequest[],
  nowMs: number
): ApprovalQueueState {
  return requests.reduce((queue, request) => enqueue(queue, request, nowMs), state);
}

/**
 * How long until the daemon denies a request by itself, never below zero: the
 * withdrawal that ends it may take a moment to arrive.
 * @param state the current queue
 * @param requestId the request's id
 * @param nowMs the time now, on the clock of {@link enqueue}
 * @returns `null` when the daemon did not say
 */
export function remainingMs(
  state: ApprovalQueueState,
  requestId: string,
  nowMs: number
): number | null {
  const deadline = state.deadlines.get(requestId);
  return deadline === undefined ? null : Math.max(0, deadline - nowMs);
}

/**
 * Records that a request has been displayed.
 * @param state the current queue
 * @param requestId the displayed request's id
 */
export function markShown(state: ApprovalQueueState, requestId: string): ApprovalQueueState {
  const shownIds = new Set(state.shownIds);
  shownIds.add(requestId);
  return { ...state, shownIds };
}

/**
 * Records that a request was put on screen, covered or not: from now on none is asked before it,
 * and whoever asked has had their turn.
 * @param state the current queue
 * @param requestId the request's id
 */
export function markDrawn(state: ApprovalQueueState, requestId: string): ApprovalQueueState {
  const request = state.items.find((entry) => entry.request_id === requestId);
  if (request === undefined || state.drawnIds.includes(requestId)) {
    return state;
  }
  return arrange({
    ...state,
    drawnIds: [...state.drawnIds, requestId],
    turns: lineUp(state.turns, sourceOf(request)),
  });
}

/**
 * Whether a request has been displayed. Read before removing an entry, it
 * tells a request that expired unseen from one the user watched time out.
 * @param state the current queue
 * @param requestId the request's id
 */
export function wasShown(state: ApprovalQueueState, requestId: string): boolean {
  return state.shownIds.has(requestId);
}

/**
 * The request to display, `null` when the queue is empty or every remaining
 * request is in flight ({@link markInFlight}).
 * @param state the current queue
 */
export function head(state: ApprovalQueueState): ApprovalRequest | null {
  return state.items.find((entry) => !state.inFlightIds.has(entry.request_id)) ?? null;
}

/** Whether the request still needs the user's answer; one that is on its way does not. */
export function isAwaitingAnswer(state: ApprovalQueueState, requestId: string): boolean {
  return holds(state, requestId) && !state.inFlightIds.has(requestId);
}

/** The queue as its two places read it: each with its own requests, in the order asked. */
export interface AskedIn {
  /** The requests of the window that is asked about in its own band. */
  band: ApprovalQueueState;
  /** Every other request, which the card over the work area asks about. */
  card: ApprovalQueueState;
}

/**
 * Says where each request is asked: in the band of the window it came from
 * while that band is in view, else in the card, so that none waits unseen.
 * @param state the current queue
 * @param bandWindowId the window whose band is in view, `null` when there is none
 * @param inView the request each place shows until now, which stays ahead of any other that is
 *   asked there: one that comes over from the other place, or one that is offered again
 */
export function askedIn(
  state: ApprovalQueueState,
  bandWindowId: string | null,
  inView: Record<keyof AskedIn, string | null> = { band: null, card: null }
): AskedIn {
  const isInBand = ({ requester }: ApprovalRequest): boolean =>
    bandWindowId !== null && requester.kind === 'window' && requester.window_id === bandWindowId;
  const isNotInBand = (request: ApprovalRequest): boolean => !isInBand(request);
  const startingWith = (
    items: readonly ApprovalRequest[],
    ids: readonly (string | null)[]
  ): ApprovalQueueState => ({
    ...state,
    items: [
      ...ids.flatMap((id) => items.find((entry) => entry.request_id === id) ?? []),
      ...items.filter((entry) => !ids.includes(entry.request_id)),
    ],
  });
  return {
    band: startingWith(state.items.filter(isInBand), [inView.band, inView.card]),
    card: startingWith(state.items.filter(isNotInBand), [inView.card, inView.band]),
  };
}

/** One of the two places: whether its request is in view, and how many it says there are. */
export interface AskedPlace {
  isShown: boolean;
  awaitingCount: number;
}

/**
 * Which of the two places has its request in view. Where they have no room beside each other, the
 * one that comes first in the queue is asked and the other waits behind it, so that none takes the
 * place of one the user is reading. The one in view then counts both places. Until the first one
 * is measured, one that is in view already stays there, and none comes into view before it.
 * @param state the current queue
 * @param asked the same queue by place
 * @param now which of the two are measured and have a place, whether both fit at once, and the ids
 *   of the requests in view until now
 */
export function askedAtOnce(
  state: ApprovalQueueState,
  asked: AskedIn,
  now: {
    isBandReady: boolean;
    isCardReady: boolean;
    haveRoom: boolean;
    inView: readonly (string | null)[];
  }
): Record<keyof AskedIn, AskedPlace> {
  const [band, card] = [head(asked.band), head(asked.card)];
  const areBothAsked = band !== null && card !== null;
  const areBothReady = now.isBandReady && now.isCardReady;
  const areBothShown = areBothAsked && areBothReady && now.haveRoom;
  const first = state.items.find((request) => request === band || request === card);
  const place = (request: ApprovalRequest | null, isReady: boolean, own: ApprovalQueueState) => ({
    isShown:
      request !== null &&
      isReady &&
      (areBothShown ||
        request === first ||
        (!areBothReady && now.inView.includes(request.request_id))),
    awaitingCount: awaitingAnswerCount(areBothShown ? own : state),
  });
  return {
    band: place(band, now.isBandReady, asked.band),
    card: place(card, now.isCardReady, asked.card),
  };
}

/**
 * How many requests are pending, in-flight ones included: they are still
 * awaiting a settled outcome, just not offered for display right now.
 * @param state the current queue
 */
export function size(state: ApprovalQueueState): number {
  return state.items.length;
}

/**
 * How many requests still need the user's answer: in-flight ones are left out, since the user
 * has already answered them, and one whose decision failed counts again. {@link head} is always
 * the first of these.
 * @param state the current queue
 */
export function awaitingAnswerCount(state: ApprovalQueueState): number {
  return state.items.filter((entry) => !state.inFlightIds.has(entry.request_id)).length;
}

/**
 * The windows that have a request pending, in-flight ones included: the user
 * has not seen the outcome yet. A request that did not come from a window
 * names none.
 * @param state the current queue
 */
export function windowsAwaitingPermission(state: ApprovalQueueState): ReadonlySet<string> {
  return new Set(state.items.flatMap((request) => request.requester.window_id ?? []));
}

/**
 * Marks a request's decision as sent to the daemon, awaiting a reply.
 * @param state the current queue
 * @param requestId the request whose decision is in flight
 */
export function markInFlight(state: ApprovalQueueState, requestId: string): ApprovalQueueState {
  const inFlightIds = new Set(state.inFlightIds);
  inFlightIds.add(requestId);
  return { ...state, inFlightIds };
}

/**
 * Applies the daemon's answer to a decision that was sent. `'decided'` and
 * `'not_pending'` settle the request. `'unconfirmed'` -- the daemon gave no
 * answer, whether or not the decision was written -- leaves it in flight: it
 * may have been applied, so offering it again could answer twice; the next
 * pending list (`reset`) or a withdrawal says which way it went.
 * @param state the current queue
 * @param requestId the request whose decision was sent
 * @param outcome the daemon's answer
 */
export function settleDecision(
  state: ApprovalQueueState,
  requestId: string,
  outcome: DecideApprovalOutcome
): ApprovalQueueState {
  switch (outcome) {
    case 'decided':
    case 'not_pending':
      return resolve(state, requestId);
    case 'unconfirmed':
      return state;
  }
}

/**
 * Records that a request's decision certainly did not take effect: the daemon
 * could not be reached nor started, or it refused the decision. The request
 * is offered again, behind what is on screen by now, and remembered as failed.
 * An id that is not in flight is ignored, so a failure landing after the
 * request was decided or withdrawn cannot mark a later request that reuses the
 * id.
 * @param state the current queue
 * @param requestId the request whose decision failed
 * @param line the line shown for the failure
 */
export function failDecision(
  state: ApprovalQueueState,
  requestId: string,
  line: UiText | DisplayLine
): ApprovalQueueState {
  if (!state.inFlightIds.has(requestId)) {
    return state;
  }
  const inFlightIds = new Set(state.inFlightIds);
  inFlightIds.delete(requestId);
  const decisionFailures = new Map(state.decisionFailures);
  decisionFailures.set(requestId, line);
  return arrange({
    ...state,
    inFlightIds,
    decisionFailures,
    drawnIds: behindDrawn(state.drawnIds, new Set([requestId])),
  });
}

/**
 * The failure line that belongs on `requestId`: its own decision failed.
 * A failure of another request never shows on this one.
 * @param state the current queue
 * @param requestId the displayed request's id
 * @returns the line, or `null` when this request's decision did not fail
 */
export function decisionFailure(
  state: ApprovalQueueState,
  requestId: string
): UiText | DisplayLine | null {
  return state.decisionFailures.get(requestId) ?? null;
}

/**
 * Drops the entry with `requestId`, keeping the order of the rest, and drops
 * what is kept of it too: a decided or withdrawn id must not stay hidden
 * from `head()` forever if it is ever re-enqueued (e.g. after a reconnect
 * that never went through `reset`).
 */
function removeRequest(state: ApprovalQueueState, requestId: string): ApprovalQueueState {
  const inFlightIds = new Set(state.inFlightIds);
  inFlightIds.delete(requestId);
  const decisionFailures = new Map(state.decisionFailures);
  decisionFailures.delete(requestId);
  const deadlines = new Map(state.deadlines);
  deadlines.delete(requestId);
  return arrange({
    ...state,
    items: state.items.filter((entry) => entry.request_id !== requestId),
    inFlightIds,
    decisionFailures,
    deadlines,
    drawnIds: state.drawnIds.filter((id) => id !== requestId),
  });
}
