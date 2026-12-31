/**
 * The "go to the next window that needs you" jump. The target is derived from
 * the current state on every press, never from a remembered position: a window
 * stops needing the user the moment it is typed into, so a cursor into the
 * waiting windows would skip the next one.
 */
import type { WindowSections } from '../sidebar/window-sections';
import { revealWindow, type RevealDeps, type RoomMember } from './room-navigation';

/** The windows the jump goes to, each part in the order the sidebar lists it. */
export type WaitingParts<T> = Pick<WindowSections<T>, 'waiting' | 'seen'>;

/** What the jump acts through; the view injects the store and the actions. */
export interface AttentionNavigationDeps<T extends RoomMember> extends RevealDeps<T> {
  /** The window the jump starts from: the one the windows show, the one behind a page included. */
  current: () => { windowId: string } | null;
  /** Whether that window is on screen, no page being shown in its place. */
  isCurrentShown: () => boolean;
  parts: () => WaitingParts<T>;
}

/** The jump, bound to its dependencies. */
export interface AttentionNavigation<T> {
  /** The window the jump would go to now, without moving anything; null when none waits. */
  peekNextWindowNeedingYou: () => T | null;
  /** Jumps to the window {@link peekNextWindowNeedingYou} names; returns it, or null when none waits. */
  goToNextWindowNeedingYou: () => T | null;
}

/** The window below `current` in `part`, else the first of them, the one that has waited longest. */
function below<T extends RoomMember>(
  part: readonly T[],
  current: { windowId: string } | null
): T | null {
  const from = part.findIndex((entry) => entry.windowId === current?.windowId);
  return part[from + 1] ?? part[0] ?? null;
}

/**
 * The window the jump goes to: the next of the ones still to be seen, and once the user looks at
 * the only one of them, or there is none, the next of the seen ones. The window on screen is the
 * answer only when no other waits.
 *
 * @param current the window the jump starts from.
 * @param isCurrentShown whether it is on screen; behind a page it is still to be gone to.
 */
export function nextWindowNeedingYou<T extends RoomMember>(
  { waiting, seen }: WaitingParts<T>,
  current: { windowId: string } | null,
  isCurrentShown: boolean
): T | null {
  const next = below(waiting, current);
  const isThere = isCurrentShown && next?.windowId === current?.windowId;
  return next === null || isThere ? (below(seen, current) ?? next) : next;
}

/** Builds an {@link AttentionNavigation} bound to `deps`. */
export function createAttentionNavigation<T extends RoomMember>(
  deps: AttentionNavigationDeps<T>
): AttentionNavigation<T> {
  const peekNextWindowNeedingYou = (): T | null =>
    nextWindowNeedingYou(deps.parts(), deps.current(), deps.isCurrentShown());
  return {
    peekNextWindowNeedingYou,
    goToNextWindowNeedingYou: () => {
      const target = peekNextWindowNeedingYou();
      if (target !== null) {
        revealWindow(deps, target);
      }
      return target;
    },
  };
}
