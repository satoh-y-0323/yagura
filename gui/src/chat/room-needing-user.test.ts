import { describe, expect, it, vi } from 'vitest';

import { roomNeedingUser } from './room-needing-user';
import {
  formatChatBody,
  formatPathForDisplay,
  sanitizeForDisplay,
} from '../display/untrusted-text';
import type { ChatMessage, ChatMessages, ChatRoomInfo } from '../ipc/session-boundary';

function room(roomId: string, needsUser: boolean, lastAtMs: number | null = null): ChatRoomInfo {
  return {
    room_id: roomId,
    name: roomId,
    displayName: formatPathForDisplay(roomId),
    participant_count: 0,
    needs_user: needsUser,
    halted: null,
    last_at_ms: lastAtMs,
  };
}

function post(atMs: number, overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    seq: atMs,
    at_ms: atMs,
    from_kind: 'window',
    from_window_id: 'w-a',
    from_name: 'builder',
    displayFromName: sanitizeForDisplay('builder'),
    body: formatChatBody('body'),
    mentions: [],
    broadcast: false,
    deliveries: [],
    ...overrides,
  };
}

const call = (atMs: number): ChatMessage => post(atMs, { mentions: ['w-b', 'user'] });

/** Answers each room's page from `messages`; a room missing there refuses the read. */
function reader(messages: Record<string, ChatMessage[]>) {
  return vi.fn((roomId: string): Promise<ChatMessages> => {
    const held = messages[roomId];
    return held === undefined
      ? Promise.reject(new Error('refused'))
      : Promise.resolve({
          room_id: roomId,
          messages: held,
          next_after_seq: 0,
          halted: null,
          needs_user: true,
          roster: [],
        });
  });
}

describe('roomNeedingUser', () => {
  it('names no room, and reads none, while no room needs the user', async () => {
    const read = reader({});

    expect(await roomNeedingUser([], read)).toBeNull();
    expect(await roomNeedingUser([room('main', false, 9), room('r-a', false)], read)).toBeNull();
    expect(read).not.toHaveBeenCalled();
  });

  it('names the only room that needs the user without reading it', async () => {
    const read = reader({});

    expect(await roomNeedingUser([room('main', false, 9), room('r-a', true, 1)], read)).toBe('r-a');
    expect(read).not.toHaveBeenCalled();
  });

  it('names the room of the newest message to the user, not the room last posted to', async () => {
    const rooms = [room('main', true, 10), room('r-a', true, 50), room('r-b', true, 30)];
    const read = reader({ main: [call(10)], 'r-a': [call(20), post(50)], 'r-b': [call(30)] });

    expect(await roomNeedingUser(rooms, read)).toBe('r-b');
  });

  it("does not count the user's own posts as addressed to the user", async () => {
    const own = post(50, { from_kind: 'user', from_window_id: null, mentions: ['user'] });
    const read = reader({ 'r-a': [own], 'r-b': [call(30)] });

    expect(await roomNeedingUser([room('r-a', true), room('r-b', true)], read)).toBe('r-b');
  });

  it('puts a room that cannot be read or shows no such message after one that shows one', async () => {
    const rooms = [room('r-gone', true), room('r-chatter', true), room('r-b', true)];

    expect(
      await roomNeedingUser(rooms, reader({ 'r-chatter': [post(50)], 'r-b': [call(1)] }))
    ).toBe('r-b');
  });

  it('keeps the list order between equals, even when no room can be read', async () => {
    const rooms = [room('r-a', true), room('r-b', true)];

    expect(await roomNeedingUser(rooms, reader({ 'r-a': [call(5)], 'r-b': [call(5)] }))).toBe(
      'r-a'
    );
    expect(await roomNeedingUser(rooms, reader({}))).toBe('r-a');
  });
});
