/** The sidebar's "go to the next window that needs you" jump. */
import { describe, expect, it } from 'vitest';

import type { RoomGroup } from '../sidebar/room-groups';
import { formatPathForDisplay } from '../display/untrusted-text';
import { createAttentionNavigation, nextWindowNeedingYou } from './attention-navigation';

interface Win {
  windowId: string;
}

const wins = (...ids: string[]): Win[] => ids.map((windowId) => ({ windowId }));

describe('nextWindowNeedingYou', () => {
  // The longest wait first, as the sidebar lists them.
  const waiting = wins('oldest', 'middle', 'newest');
  const next = (
    parts: { waiting?: readonly Win[]; seen?: readonly Win[] },
    current: string | null,
    isCurrentShown = current !== null
  ): string | undefined =>
    nextWindowNeedingYou(
      { waiting: [], seen: [], ...parts },
      current === null ? null : { windowId: current },
      isCurrentShown
    )?.windowId;

  it('goes to the longest wait from a window that does not wait, or from none', () => {
    expect(next({ waiting }, 'busy')).toBe('oldest');
    expect(next({ waiting }, null)).toBe('oldest');
  });

  it('goes down the waiting windows and wraps to the longest wait', () => {
    expect(next({ waiting }, 'oldest')).toBe('middle');
    expect(next({ waiting }, 'newest')).toBe('oldest');
  });

  it('answers the current window when no other waits, and null when none does', () => {
    expect(next({ waiting: wins('only') }, 'only')).toBe('only');
    expect(next({ seen: wins('only') }, 'only')).toBe('only');
    expect(next({}, 'busy')).toBeUndefined();
  });

  it('goes to no seen window while another is still to be seen', () => {
    const parts = { waiting: wins('new', 'newer'), seen: wins('put-off') };
    expect(next(parts, 'busy')).toBe('new');
    expect(next(parts, 'put-off')).toBe('new');
    expect(next(parts, 'newer')).toBe('new');
  });

  it('goes round the seen windows, the longest wait first, when none is left to be seen', () => {
    const seen = wins('longest', 'long', 'short');
    expect(next({ seen }, 'busy')).toBe('longest');
    expect(next({ seen }, 'longest')).toBe('long');
    expect(next({ seen }, 'short')).toBe('longest');
  });

  it('goes on to the seen windows from the last one to be seen, and first to it while a page hides it', () => {
    const parts = { waiting: wins('last'), seen: wins('put-off') };
    expect(next(parts, 'last')).toBe('put-off');
    expect(next(parts, 'last', false)).toBe('last');
  });
});

function harness(waitingAtFirst: readonly Win[]) {
  const calls: string[] = [];
  const state = { waiting: [...waitingAtFirst], current: 'busy' };
  const group: RoomGroup<Win> = {
    roomId: 'room',
    name: formatPathForDisplay('room'),
    entries: wins('busy', 'a', 'b', 'c'),
    minimized: 0,
    collapsed: true,
    kind: 'room',
  };
  const navigation = createAttentionNavigation<Win>({
    parts: () => ({ waiting: state.waiting, seen: [] }),
    current: () => ({ windowId: state.current }),
    isCurrentShown: () => true,
    showWindows: () => calls.push('show'),
    groups: () => [group],
    expandRoom: (roomId) => calls.push(`expand:${roomId}`),
    goTo: ({ windowId }) => {
      calls.push(`goTo:${windowId}`);
      state.current = windowId;
    },
    focusTerminal: (windowId) => calls.push(`terminal:${windowId}`),
  });
  return { navigation, calls, state };
}

describe('createAttentionNavigation', () => {
  it('shows the window it peeked at, with its room, and gives it the keyboard', () => {
    const { navigation, calls } = harness(wins('a', 'b'));

    const peeked = navigation.peekNextWindowNeedingYou();
    expect(peeked?.windowId).toBe('a');
    expect(calls).toEqual([]);

    expect(navigation.goToNextWindowNeedingYou()).toBe(peeked);
    expect(calls).toEqual(['show', 'expand:room', 'goTo:a', 'terminal:a']);
  });

  it('skips no waiting window when the one it just went to is answered', () => {
    const { navigation, state } = harness(wins('a', 'b', 'c'));

    navigation.goToNextWindowNeedingYou();
    state.waiting = wins('b', 'c');

    expect(navigation.goToNextWindowNeedingYou()?.windowId).toBe('b');
  });

  it('does nothing when no window waits', () => {
    const { navigation, calls } = harness([]);

    expect(navigation.goToNextWindowNeedingYou()).toBeNull();
    expect(calls).toEqual([]);
  });
});
