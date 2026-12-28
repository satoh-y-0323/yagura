/**
 * What one of the two places a permission request is asked in shows and since when, stepped each
 * time something about it changes. Pure: the clock is the caller's.
 */

/** What the shell keeps of a place between two steps. */
export interface ApprovalDisplay {
  /** The request drawn there, covered or not, `null` while there is none. */
  readonly drawnId: string | null;
  /** The request the user can see, with where it is, `null` while nothing of it can be read. */
  readonly seenAs: string | null;
  /** Since when it is seen there, for the click guard; never while it is not seen. */
  readonly openedAt: number;
}

/** What the place shows now. */
export interface ApprovalDisplayNow {
  requestId: string | null;
  /** Whether something lies over the page: a dialog, a menu or a list. */
  isCovered: boolean;
  /** Names where on the page it is; any other value means that it moved. */
  place: string;
}

/** Later than every click, so that the guard lets none through. */
const NOT_SEEN = Number.POSITIVE_INFINITY;

export const NOTHING_ASKED: ApprovalDisplay = { drawnId: null, seenAs: null, openedAt: NOT_SEEN };

/**
 * The place's next state. The guard starts over whenever the request comes into view, out from
 * under what covered it, or to another place, as each can put a button under the pointer.
 */
export function stepApprovalDisplay(
  before: ApprovalDisplay,
  now: ApprovalDisplayNow,
  nowMs: number
): ApprovalDisplay {
  const { requestId, isCovered, place } = now;
  const seenAs = requestId === null || isCovered ? null : `${requestId} ${place}`;
  if (requestId === before.drawnId && seenAs === before.seenAs) {
    return before;
  }
  return {
    drawnId: requestId,
    seenAs,
    openedAt: seenAs === null ? NOT_SEEN : seenAs === before.seenAs ? before.openedAt : nowMs,
  };
}
