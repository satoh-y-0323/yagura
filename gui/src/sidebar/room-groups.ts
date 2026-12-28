/**
 * Bundling of window entries into the sidebar's rooms. Pure functions with no
 * DOM, IPC or Svelte dependency: the room order comes from `entries`, and the
 * order within a room follows `tabOrder`'s position (a window id absent from
 * `tabOrder` sorts to the end), so the sidebar never re-derives either.
 */

import type { DisplayLine } from '../display/untrusted-text';

/**
 * The part of a window entry that decides which room it belongs to. A window
 * without a room stands for a room of its own, keyed by its working directory.
 */
interface RoomMember {
  cwd: string;
  displayCwd: DisplayLine;
  room: { roomId: string; displayName: DisplayLine } | null;
}

/** One room's windows, with the counts its heading shows. */
export interface RoomGroup<T> {
  /** Identifier of the room, or the working directory when it has no room. */
  roomId: string;
  /** Display name of the room, or the displayed working directory when it has no room. */
  name: DisplayLine;
  /** The room's windows, ordered by their position in `tabOrder` (absent ids last). */
  entries: readonly T[];
  /** Number of minimized windows. */
  minimized: number;
  /** Whether the room's windows are hidden behind its heading. */
  collapsed: boolean;
  /** `room` when the windows belong to a room; `folder` when they only share a working directory. */
  kind: 'room' | 'folder';
}

function roomIdOf(entry: RoomMember): string {
  return entry.room?.roomId ?? entry.cwd;
}

/** The name a window's place is shown by: its room's, or its working directory without one. */
export function roomNameOf(entry: RoomMember): DisplayLine {
  return entry.room?.displayName ?? entry.displayCwd;
}

/** `windowId`'s position in `tabOrder`, or `tabOrder.length` when absent (total order). */
function tabOrderIndex(tabOrder: readonly string[], windowId: string): number {
  const index = tabOrder.indexOf(windowId);
  return index === -1 ? tabOrder.length : index;
}

/**
 * Orders `entries` by their position in `tabOrder`. Ids absent from
 * `tabOrder` sort to the end, keeping their relative input order among
 * themselves (the explicit index tie-breaker, rather than relying on
 * `Array.prototype.sort`'s stability alone).
 */
function orderByTabPosition<T extends { windowId: string }>(
  entries: readonly T[],
  tabOrder: readonly string[]
): T[] {
  return entries
    .map((entry, index) => ({ entry, index, position: tabOrderIndex(tabOrder, entry.windowId) }))
    .sort((a, b) => a.position - b.position || a.index - b.index)
    .map(({ entry }) => entry);
}

/**
 * Bundles window entries into their rooms, in the order the rooms first appear
 * in `entries`. A room with no window does not appear. The input is not
 * mutated.
 *
 * @param entries the windows to bundle.
 * @param collapsed the room ids that are currently collapsed.
 * @param tabOrder the window ids in their current tab position; decides the
 * order of entries within each room, independently of the room order.
 */
export function groupByRoom<
  T extends RoomMember & {
    windowId: string;
    display: { isMinimized: boolean };
  },
>(
  entries: readonly T[],
  collapsed: ReadonlySet<string>,
  tabOrder: readonly string[]
): RoomGroup<T>[] {
  const rooms = new Map<string, { name: DisplayLine; entries: T[] }>();
  for (const entry of entries) {
    const roomId = roomIdOf(entry);
    const room = rooms.get(roomId);
    if (room) {
      room.entries.push(entry);
    } else {
      rooms.set(roomId, { name: roomNameOf(entry), entries: [entry] });
    }
  }
  return Array.from(rooms, ([roomId, room]) => {
    const ordered = orderByTabPosition(room.entries, tabOrder);
    return {
      roomId,
      name: room.name,
      entries: ordered,
      minimized: ordered.filter((entry) => entry.display.isMinimized).length,
      collapsed: collapsed.has(roomId),
      kind: ordered.some((entry) => entry.room !== null) ? 'room' : 'folder',
    };
  });
}

/**
 * `groups` with the rooms of `before` first, in the order they have there, and the others after
 * them. {@link groupByRoom} moves a room when its first window closes; giving it the last order
 * back keeps every room in place for as long as it holds a window.
 *
 * @param before the room ids in the order last shown.
 */
export function keepRoomOrder<T>(
  before: readonly string[],
  groups: readonly RoomGroup<T>[]
): RoomGroup<T>[] {
  const kept = before.flatMap((roomId) => groups.filter((group) => group.roomId === roomId));
  return [...kept, ...groups.filter((group) => !kept.includes(group))];
}

/**
 * The folder a new window of a room opens in: the one most of its windows run in, and of
 * several such the one that was opened in first.
 */
export function folderOfRoom({ entries }: Pick<RoomGroup<RoomMember>, 'entries'>): string {
  const counts = new Map<string, number>();
  for (const { cwd } of entries) {
    counts.set(cwd, (counts.get(cwd) ?? 0) + 1);
  }
  let folder = '';
  let most = 0;
  for (const [cwd, count] of counts) {
    if (count > most) {
      folder = cwd;
      most = count;
    }
  }
  return folder;
}

/**
 * The windows of every room in the order the sidebar renders them, top to
 * bottom: the rooms in group order, each room in its own order. A collapsed
 * room's windows are included -- collapsing hides a room, it does not drop
 * its windows. The entries themselves are returned, not copies.
 *
 * @param groups the rooms as {@link groupByRoom} bundled them.
 */
export function windowsInDisplayOrder<T>(groups: readonly RoomGroup<T>[]): T[] {
  return groups.flatMap((group) => group.entries);
}

/**
 * Collects the ids of the windows belonging to one room, in input order.
 *
 * @param entries the windows to read.
 * @param roomId the room to collect for.
 */
export function windowIdsOfRoom<T extends RoomMember & { windowId: string }>(
  entries: readonly T[],
  roomId: string
): string[] {
  return entries.filter((entry) => roomIdOf(entry) === roomId).map((entry) => entry.windowId);
}

/**
 * Collects the ids of the rooms that currently hold a window.
 *
 * @param entries the windows to read.
 */
export function roomIdsOf(entries: readonly RoomMember[]): Set<string> {
  return new Set(entries.map(roomIdOf));
}

/**
 * Drops the room ids that no longer hold a window. The single place that
 * decides what survives; the store's `prune` delegates here.
 *
 * @param collapsed the currently collapsed room ids.
 * @param live the room ids that currently hold a window.
 * @returns a new set, leaving `collapsed` unchanged.
 */
export function pruneCollapsed(
  collapsed: ReadonlySet<string>,
  live: ReadonlySet<string>
): Set<string> {
  return new Set(Array.from(collapsed).filter((roomId) => live.has(roomId)));
}
