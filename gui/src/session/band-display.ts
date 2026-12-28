/**
 * What the permission band shows and since when, stepped each time something about it changes.
 * Pure: the clock is the caller's.
 */

/** What the shell keeps of the band between two steps. */
export interface BandDisplay {
  /** The request drawn in the band, covered or not, `null` while there is no band. */
  readonly drawnId: string | null;
  /** The request the user can see, with where it is, `null` while nothing of it can be read. */
  readonly seenAs: string | null;
  /** Since when it is seen there, for the click guard; never while it is not seen. */
  readonly openedAt: number;
}

/** What the band is now. */
export interface BandNow {
  requestId: string | null;
  /** Whether something lies over the page: a dialog, a menu or a list. */
  isCovered: boolean;
  /** Names where the band is on the page; any other value means that it moved. */
  place: string;
}

/** Later than every click, so that the guard lets none through. */
const NOT_SEEN = Number.POSITIVE_INFINITY;

export const NO_BAND: BandDisplay = { drawnId: null, seenAs: null, openedAt: NOT_SEEN };

/**
 * The band's next state. The guard starts over whenever the band comes into view, out from
 * under what covered it, or to another place, as each can put a button under the pointer.
 */
export function stepBandDisplay(before: BandDisplay, now: BandNow, nowMs: number): BandDisplay {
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
