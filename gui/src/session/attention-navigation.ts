/**
 * The "go to the next window that needs you" jump. The target is derived from
 * the current state on every press, never from a remembered position: a window
 * stops needing the user the moment it is typed into, so a cursor into the
 * waiting windows would skip the next one.
 */
import { revealWindow, type RevealDeps, type RoomMember } from './room-navigation';

/** What the jump acts through; the view injects the store and the actions. */
export interface AttentionNavigationDeps<T extends RoomMember> extends RevealDeps<T> {
  /** The window the jump starts from: the one the windows show, the one behind a page included. */
  current: () => { windowId: string } | null;
  /** The windows that wait for the user, in the order the sidebar lists them. */
  waiting: () => readonly T[];
}

/** The jump, bound to its dependencies. */
export interface AttentionNavigation<T> {
  /** The window the jump would go to now, without moving anything; null when none waits. */
  peekNextWindowNeedingYou: () => T | null;
  /** Jumps to the window {@link peekNextWindowNeedingYou} names; returns it, or null when none waits. */
  goToNextWindowNeedingYou: () => T | null;
}

/**
 * The window the jump goes to: the one below the current window among the
 * waiting ones, else the first of them, the one that has waited longest. The
 * current window is the answer only when no other waits.
 */
export function nextWindowNeedingYou<T extends RoomMember>(
  waiting: readonly T[],
  current: { windowId: string } | null
): T | null {
  const from = waiting.findIndex((entry) => entry.windowId === current?.windowId);
  return waiting[from + 1] ?? waiting[0] ?? null;
}

/** Builds an {@link AttentionNavigation} bound to `deps`. */
export function createAttentionNavigation<T extends RoomMember>(
  deps: AttentionNavigationDeps<T>
): AttentionNavigation<T> {
  const peekNextWindowNeedingYou = (): T | null =>
    nextWindowNeedingYou(deps.waiting(), deps.current());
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
