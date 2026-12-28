/**
 * When a press on Deny or Allow counts: only once the user has had the buttons before them, in
 * one place, for half a second, so that one that comes up under the pointer is not pressed by
 * reflex. A press is told by its click, which comes when it is let go. Pure: the caller tells each
 * frame, and where the buttons are in it.
 */

const GUARD_MS = 500;
/**
 * The most one frame adds to the time the buttons were seen for. A page that did not draw showed
 * the user nothing new, and what they pressed meanwhile comes in all at once afterwards.
 */
const FRAME_MS = 100;
/** A click said to be older than this, or yet to come, was timed by a clock other than the page's. */
const OLDEST_PRESS_MS = 10_000;

export interface AnswerGuard {
  /** Where the buttons are, `null` while the user cannot see them. */
  readonly where: string | null;
  /** When they were first drawn there, `null` until the frame that drew them is over. */
  readonly drawnAt: number | null;
  readonly lastFrameAt: number;
  /** How long they were seen there. */
  readonly seenMs: number;
}

export const UNSEEN: AnswerGuard = { where: null, drawnAt: null, lastFrameAt: 0, seenMs: 0 };

/** The guard at the start of a frame, `nowMs` on the page's clock, with the buttons at `where`. */
export function stepAnswerGuard(guard: AnswerGuard, where: string, nowMs: number): AnswerGuard {
  if (guard.where !== where) {
    return { where, drawnAt: null, lastFrameAt: nowMs, seenMs: 0 };
  }
  if (guard.drawnAt === null) {
    return { where, drawnAt: nowMs, lastFrameAt: nowMs, seenMs: 0 };
  }
  const seenMs = guard.seenMs + Math.min(FRAME_MS, nowMs - guard.lastFrameAt);
  return { ...guard, lastFrameAt: nowMs, seenMs };
}

export function isSettled({ seenMs }: AnswerGuard): boolean {
  return seenMs >= GUARD_MS;
}

/**
 * Whether a press counts. Its own time is asked as well as the frames, as it may have waited for
 * the page; it is left out where it cannot be from the page's clock.
 * @param clickedAt the `timeStamp` of the click: when the button of the mouse or the key was let go,
 *   or for Enter when it was pressed
 * @param nowMs the time now, on the page's clock
 */
export function acceptsPress(guard: AnswerGuard, clickedAt: number, nowMs: number): boolean {
  if (!isSettled(guard) || guard.drawnAt === null) {
    return false;
  }
  const age = nowMs - clickedAt;
  const isOnPageClock = age >= 0 && age <= OLDEST_PRESS_MS;
  return !isOnPageClock || clickedAt - guard.drawnAt >= GUARD_MS;
}
