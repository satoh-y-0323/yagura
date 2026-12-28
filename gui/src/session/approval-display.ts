/**
 * What each of the two places a permission request is asked in shows, stepped each time something
 * about it changes, and what keeps the user from answering there.
 */

/** What the shell keeps of a place between two steps. */
export interface ApprovalDisplay {
  /** The request drawn there, covered or not, `null` while there is none. */
  readonly drawnId: string | null;
  /** The request the user can see, with where it is, `null` while nothing of it can be read. */
  readonly seenAs: string | null;
}

/** What the place shows now. */
export interface ApprovalDisplayNow {
  requestId: string | null;
  /** Whether something lies over the page: a dialog, a menu or a list. */
  isCovered: boolean;
  /** Names where on the page it is; any other value means that it moved. */
  place: string;
}

export const NOTHING_ASKED: ApprovalDisplay = { drawnId: null, seenAs: null };

/** What can lie over the page. */
export interface PageCovers {
  /** The dialogs that are open, whichever they are; the palette is one. */
  openDialogs: number;
  /** Whether what was chosen in the palette is still to run. */
  isPaletteRunning: boolean;
  isMenuOpen: boolean;
  isNoticeListOpen: boolean;
  /** Whether the strip's list of windows is open. */
  isWindowListOpen: boolean;
}

/** Whether nothing that is asked can be answered, the pages under a menu or a list included. */
export function isAskCovered(covers: PageCovers): boolean {
  return (
    covers.openDialogs > 0 ||
    covers.isPaletteRunning ||
    covers.isMenuOpen ||
    covers.isNoticeListOpen ||
    covers.isWindowListOpen
  );
}

/**
 * The place's next state. `seenAs` is another value whenever the request comes into view, out from
 * under what covered it, or to another place, as each can put a button under the pointer.
 */
export function stepApprovalDisplay(
  before: ApprovalDisplay,
  now: ApprovalDisplayNow
): ApprovalDisplay {
  const { requestId, isCovered, place } = now;
  const seenAs = requestId === null || isCovered ? null : `${requestId} ${place}`;
  return requestId === before.drawnId && seenAs === before.seenAs
    ? before
    : { drawnId: requestId, seenAs };
}
