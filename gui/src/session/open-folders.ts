/**
 * The "Open folders" cards of the New window dialog: the working directories
 * of the open windows, offered as places to open the next one.
 */

import {
  formatPathForDisplay,
  formatPathLeafForDisplay,
  type DisplayLine,
} from '../display/untrusted-text';
import { groupByRoom, windowsInDisplayOrder } from '../sidebar/room-groups';

/** The most cards offered; the rest of the directories are left out. */
const MAX_OPEN_FOLDER_CARDS = 6;

const NO_COLLAPSED_ROOMS: ReadonlySet<string> = new Set();

/** The part of a registry window a card is drawn from. */
interface OpenFolderSource {
  windowId: string;
  cwd: string;
  displayCwd: DisplayLine;
  room: { roomId: string; displayName: DisplayLine } | null;
  display: { isMinimized: boolean };
}

/** One directory offered as the next window's folder. */
export interface OpenFolderCard {
  /** The directory as the daemon holds it; what a pressed card puts into the Folder field. */
  cwd: string;
  /** The folder's name, with its parent's added when another shown card has the same name. */
  name: DisplayLine;
  /** The whole directory, written out. */
  path: DisplayLine;
}

/**
 * Builds the cards: one per working directory, in the order the sidebar shows
 * the windows, cut to {@link MAX_OPEN_FOLDER_CARDS}.
 *
 * Directories are merged only when their strings are equal: the daemon
 * already resolves each one to a single spelling, so folding case or
 * separators here would merge POSIX folders that differ only in case. Names
 * are compared among the shown cards only, since a collision with a card that
 * was cut off is not one anybody sees.
 *
 * @param windows the open windows
 * @param tabOrder the window ids in their tab order, as the sidebar orders a room
 */
export function openFolderCards(
  windows: readonly OpenFolderSource[],
  tabOrder: readonly string[]
): OpenFolderCard[] {
  const ordered = windowsInDisplayOrder(groupByRoom(windows, NO_COLLAPSED_ROOMS, tabOrder));
  const cwds = [...new Set(ordered.map((window) => window.cwd))].slice(0, MAX_OPEN_FOLDER_CARDS);
  const leaves = cwds.map((cwd) => formatPathLeafForDisplay(cwd));
  return cwds.map((cwd, index) => {
    const collides = leaves.filter((leaf) => leaf === leaves[index]).length > 1;
    return {
      cwd,
      name: formatPathLeafForDisplay(cwd, collides),
      path: formatPathForDisplay(cwd),
    };
  });
}
