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
  /** The folder's name, with as many of the folders above it as tell it from the other shown cards. */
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
  return cwds.map((cwd) => ({
    cwd,
    name: nameApart(
      cwd,
      cwds.filter((other) => other !== cwd)
    ),
    path: formatPathForDisplay(cwd),
  }));
}

/** The shortest name of `cwd` none of `others` has at the same depth, or its longest one. */
function nameApart(cwd: string, others: readonly string[]): DisplayLine {
  let levels = 0;
  let name = formatPathLeafForDisplay(cwd);
  while (others.some((other) => formatPathLeafForDisplay(other, levels) === name)) {
    levels += 1;
    const longer = formatPathLeafForDisplay(cwd, levels);
    if (longer === name) {
      return name;
    }
    name = longer;
  }
  return name;
}
