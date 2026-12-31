/**
 * The window list while the pointer is on it. Every row keeps its place and its
 * size then, whatever its window does, so that what the user is about to press
 * is not another window by the time of the press.
 */
import type { WindowSections } from './window-sections';

/** The size a row is held at, as CSS lengths. */
export interface RowSize {
  width: string;
  height: string;
}

/** What the list was when the pointer came to it. */
export interface HeldList<T> {
  sections: WindowSections<T>;
  /** By window id. */
  sizes: ReadonlyMap<string, RowSize>;
}

/**
 * The parts of a held list, as they are drawn: the windows and their places are
 * the held ones, what is told of each is the news of `entries`. A window that is
 * gone keeps its place with what was last told of it, and one that is new has none.
 */
export function heldSections<T extends { windowId: string }>(
  held: WindowSections<T>,
  entries: readonly T[]
): WindowSections<T> {
  const byId = new Map(entries.map((entry) => [entry.windowId, entry]));
  const latest = (part: readonly T[]): T[] =>
    part.map((entry) => byId.get(entry.windowId) ?? entry);
  return {
    waiting: latest(held.waiting),
    seen: latest(held.seen),
    working: latest(held.working),
    unknown: latest(held.unknown),
    idle: latest(held.idle),
  };
}
