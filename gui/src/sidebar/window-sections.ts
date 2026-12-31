/**
 * The order of the sidebar's window list: the windows that wait for the user
 * first, the longest wait on top, then the ones the user has seen and put off,
 * then the ones at work, then the ones whose status is unknown, then the ones
 * with nothing to do.
 */
import { callsYou, needsYou } from '../status-tone';
import { waitBeganAtMs, type WindowEntry } from '../stores/window-registry';

/** What the order reads from a window entry. */
export type ListedWindow = Pick<
  WindowEntry,
  'windowId' | 'detected' | 'taskReport' | 'statusAtMs' | 'statusDetail'
>;

/** The parts of the list, in the order they are drawn. */
export interface WindowSections<T> {
  /** Calls for the user ({@link callsYou}), the longest wait first. */
  waiting: readonly T[];
  /** Waits for the user, who has seen it and put it off, the longest wait first. */
  seen: readonly T[];
  working: readonly T[];
  /** Apart from the quiet ones, as a wait may hide behind a status nobody can tell. */
  unknown: readonly T[];
  /** Has nothing to do now: idle, interrupted, exited, or waiting for the window it reports to. */
  idle: readonly T[];
}

/**
 * Sorts the windows into {@link WindowSections}. Below the ones that wait each
 * part keeps the user's own order, so a row moves only when its status does.
 *
 * @param entries every open window.
 * @param tabOrder the window ids in the user's order; absent ids come last.
 * @param seen the windows the user has seen and put off, as `observeSeenWindows` decides them.
 */
export function windowSections<T extends ListedWindow>(
  entries: readonly T[],
  tabOrder: readonly string[],
  seen: ReadonlySet<string>
): WindowSections<T> {
  const place = new Map(tabOrder.map((windowId, index) => [windowId, index]));
  const placeOf = (entry: T): number => place.get(entry.windowId) ?? tabOrder.length;
  const ordered = [...entries].sort((a, b) => placeOf(a) - placeOf(b));
  // A wait whose start is not told may have just begun, so it goes below the others.
  const beganAt = (entry: T): number => waitBeganAtMs(entry) ?? Number.MAX_SAFE_INTEGER;

  const waits = ordered.filter(needsYou).sort((a, b) => beganAt(a) - beganAt(b));
  const others = ordered.filter((entry) => !needsYou(entry));
  const isWorking = ({ detected }: T): boolean => detected.status === 'running';
  const isUnknown = ({ detected }: T): boolean => detected.status === 'unknown';
  return {
    waiting: waits.filter((entry) => callsYou(entry, seen)),
    seen: waits.filter((entry) => !callsYou(entry, seen)),
    working: others.filter(isWorking),
    unknown: others.filter(isUnknown),
    idle: others.filter((entry) => !isWorking(entry) && !isUnknown(entry)),
  };
}

/** Which windows the list leaves out. */
export interface ListFilter {
  /** Whether the Needs you filter is on: only what waits, or may wait, for the user stays. */
  onlyNeedsYou: boolean;
  /** The windows of the rooms the user hid. */
  hidden: ReadonlySet<string>;
}

/**
 * The parts of the list the sidebar draws. A window that waits for the user,
 * seen or not, and one that may, is never left out: hiding a room does not mute it.
 */
export function shownSections<T extends ListedWindow>(
  sections: WindowSections<T>,
  { onlyNeedsYou, hidden }: ListFilter
): WindowSections<T> {
  const shown = (part: readonly T[]): T[] =>
    onlyNeedsYou ? [] : part.filter(({ windowId }) => !hidden.has(windowId));
  return { ...sections, working: shown(sections.working), idle: shown(sections.idle) };
}

/** The parts of the list, top to bottom. */
export const LIST_PARTS = ['waiting', 'seen', 'working', 'unknown', 'idle'] as const;

/** The windows of `sections`, top to bottom. */
export function listedWindows<T>(sections: WindowSections<T>): T[] {
  return LIST_PARTS.flatMap((part) => sections[part]);
}

/**
 * One line of the drawn list: the heading of a part, or a window. The `key` of a
 * window is the same in every part, so its row outlasts a move to another one.
 */
export type ListLine<T> = Readonly<
  { key: string; part: keyof WindowSections<unknown> } & (
    | { kind: 'heading'; count: number }
    /** `index` counts the rows of its part from the top. */
    | { kind: 'row'; entry: T; index: number }
  )
>;

/** The lines of the list, top to bottom; a part without a window has no heading either. */
export function listLines<T extends Pick<ListedWindow, 'windowId'>>(
  sections: WindowSections<T>
): ListLine<T>[] {
  return LIST_PARTS.flatMap((part): ListLine<T>[] => {
    const entries = sections[part];
    if (entries.length === 0) {
      return [];
    }
    return [
      { key: `heading:${part}`, part, kind: 'heading', count: entries.length },
      ...entries.map((entry, index): ListLine<T> => ({
        key: `window:${entry.windowId}`,
        part,
        kind: 'row',
        entry,
        index,
      })),
    ];
  });
}

/** From this many waiting windows on, only the longest waits are cards. */
const MANY_WAITING = 6;
const CARDS_OF_MANY = 3;

/** How many of `waiting` windows, from the top, are cards; each of the others is one line. */
export function cardCount(waiting: number): number {
  return waiting < MANY_WAITING ? waiting : CARDS_OF_MANY;
}
