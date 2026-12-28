/**
 * Which sidebar room a window sits in, and how a window is brought on screen.
 * Every jump to a window goes through here, so they all land the same way.
 */

import type { RoomGroup } from '../sidebar/room-groups';

/** The part of a window entry the lookup reads. */
export interface RoomMember {
  windowId: string;
}

/** What bringing a window on screen acts through; the view injects its own functions. */
export interface RevealDeps<T> {
  /** Turns the work area back to the windows, closing a page shown in their place. */
  showWindows: () => void;
  /** The sidebar's rooms as they are currently rendered, top to bottom. */
  groups: () => readonly RoomGroup<T>[];
  /** Opens a room without closing one that is already open. */
  expandRoom: (roomId: string) => void;
  /** Goes to a window in the current work mode. */
  goTo: (entry: T) => void;
  /** Asks for keyboard focus to move into a window's terminal. */
  focusTerminal: (windowId: string) => void;
}

/**
 * The room holding `entry`, or null when no room in `groups` holds it. Windows
 * are matched by id, so an entry the registry has since replaced still resolves.
 */
export function roomOfWindow<T extends RoomMember>(
  groups: readonly RoomGroup<T>[],
  entry: T
): string | null {
  return (
    groups.find((group) => group.entries.some((member) => member.windowId === entry.windowId))
      ?.roomId ?? null
  );
}

/**
 * Brings `entry` on screen: turns the work area back to the windows, opens its
 * room, goes to it and moves keyboard focus into its terminal. Choosing a
 * window is what closes a page over the windows, so every jump closes it alike.
 * The rooms are read at the time of the call.
 */
export function revealWindow<T extends RoomMember>(deps: RevealDeps<T>, entry: T): void {
  deps.showWindows();
  // Hiding a room takes its working and idle windows out of the list. A window that waits or whose
  // status is unknown is listed either way, and its room is shown all the same.
  const roomId = roomOfWindow(deps.groups(), entry);
  if (roomId !== null) {
    deps.expandRoom(roomId);
  }
  deps.goTo(entry);
  deps.focusTerminal(entry.windowId);
}
