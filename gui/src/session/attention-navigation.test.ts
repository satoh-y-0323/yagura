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

  it('goes to the longest wait from a window that does not wait, or from none', () => {
    expect(nextWindowNeedingYou(waiting, { windowId: 'busy' })?.windowId).toBe('oldest');
    expect(nextWindowNeedingYou(waiting, null)?.windowId).toBe('oldest');
  });

  it('goes down the waiting windows and wraps to the longest wait', () => {
    expect(nextWindowNeedingYou(waiting, { windowId: 'oldest' })?.windowId).toBe('middle');
    expect(nextWindowNeedingYou(waiting, { windowId: 'newest' })?.windowId).toBe('oldest');
  });

  it('answers the current window when no other waits, and null when none does', () => {
    expect(nextWindowNeedingYou(wins('only'), { windowId: 'only' })?.windowId).toBe('only');
    expect(nextWindowNeedingYou([], { windowId: 'busy' })).toBeNull();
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
    waiting: () => state.waiting,
    current: () => ({ windowId: state.current }),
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
