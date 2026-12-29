import { describe, expect, it } from 'vitest';

import { formatChatBody, sanitizeForDisplay } from '../display/untrusted-text';
import type { ChatMessage, ChatMessages } from '../ipc/session-boundary';
import { FIRST_PAGE, NEXT_PAGE, NEXT_PAGES_MAX, readToLatest } from './read-to-latest';

function message(seq: number): ChatMessage {
  return {
    seq,
    at_ms: 0,
    from_kind: 'window',
    from_window_id: 'w-a',
    from_name: 'builder',
    displayFromName: sanitizeForDisplay('builder'),
    body: formatChatBody('text'),
    mentions: [],
    broadcast: false,
    deliveries: [],
  };
}

/** A room of the messages 1 to `last` that notes what was asked of it. */
function roomOf(last: number): {
  read: (afterSeq: number | undefined, limit: number) => Promise<ChatMessages>;
  asked: (number | undefined)[];
} {
  const asked: (number | undefined)[] = [];
  return {
    asked,
    read: (afterSeq, limit) => {
      asked.push(afterSeq);
      const from = afterSeq ?? Math.max(0, last - limit);
      const count = Math.max(0, Math.min(limit, last - from));
      return Promise.resolve({
        room_id: 'main',
        messages: Array.from({ length: count }, (_, at) => message(from + at + 1)),
        next_after_seq: from + count,
        halted: null,
        needs_user: false,
        roster: [],
      });
    },
  };
}

const always = (): boolean => true;
const from = (afterSeq: number, heldTo = afterSeq): { afterSeq: number; heldTo: number } => ({
  afterSeq,
  heldTo,
});
const seqsOf = (page: ChatMessages | null | undefined): number[] =>
  page?.messages.map(({ seq }) => seq) ?? [];
const range = (first: number, last: number): number[] =>
  Array.from({ length: last - first + 1 }, (_, at) => first + at);

/** The most messages that are read one after the other. */
const REACH = FIRST_PAGE + NEXT_PAGES_MAX * NEXT_PAGE;

describe('readToLatest', () => {
  it('reads the newest page of a room nothing is held of', async () => {
    const room = roomOf(300);
    const read = await readToLatest(room.read, null, always);
    expect(room.asked).toEqual([undefined]);
    expect(read?.next).toBeNull();
    expect(seqsOf(read?.newest)).toEqual(range(300 - FIRST_PAGE + 1, 300));
  });

  it('asks once when little arrived', async () => {
    const room = roomOf(12);
    const read = await readToLatest(room.read, from(10), always);
    expect(room.asked).toEqual([10]);
    expect(seqsOf(read?.next)).toEqual([11, 12]);
    expect(read?.newest).toBeNull();
  });

  it.each([FIRST_PAGE, FIRST_PAGE + 1, FIRST_PAGE + NEXT_PAGE, REACH - 1])(
    'reads all of %i messages that arrived',
    async (count) => {
      const read = await readToLatest(roomOf(10 + count).read, from(10), always);
      expect(seqsOf(read?.next)).toEqual(range(11, 10 + count));
      expect(read?.next?.next_after_seq).toBe(10 + count);
      expect(read?.newest).toBeNull();
    }
  );

  it('goes on to the newest page when more arrived than it reads one after the other', async () => {
    const room = roomOf(10_000);
    const read = await readToLatest(room.read, from(10), always);
    expect(room.asked).toHaveLength(NEXT_PAGES_MAX + 2);
    expect(seqsOf(read?.next)).toEqual(range(11, 10 + REACH));
    expect(seqsOf(read?.newest)).toEqual(range(10_000 - NEXT_PAGE + 1, 10_000));
  });

  it('ends within what is held when messages held are read again', async () => {
    const room = roomOf(1_000);
    await readToLatest(room.read, from(99, 1_000), always);
    expect(room.asked).toEqual([99]);
  });

  it('ends when a full page moves the cursor nowhere', async () => {
    const { read } = roomOf(1_000);
    let asked = 0;
    const stuck = async (afterSeq: number | undefined, limit: number): Promise<ChatMessages> => {
      asked += 1;
      return { ...(await read(afterSeq, limit)), next_after_seq: 10 };
    };
    expect((await readToLatest(stuck, from(10), always))?.newest).toBeNull();
    expect(asked).toBe(1);
  });

  it('stops asking and brings nothing once it is not wanted any more', async () => {
    const room = roomOf(1_000);
    expect(await readToLatest(room.read, from(10), () => room.asked.length < 2)).toBeNull();
    expect(room.asked).toHaveLength(2);
  });

  it('brings what was read before a failure, and the failure', async () => {
    const room = roomOf(1_000);
    const error = new Error('gone');
    const failing = (afterSeq: number | undefined, limit: number): Promise<ChatMessages> =>
      room.asked.length === 2 ? Promise.reject(error) : room.read(afterSeq, limit);
    const read = await readToLatest(failing, from(10), always);
    expect(seqsOf(read?.next)).toEqual(range(11, 10 + FIRST_PAGE + NEXT_PAGE));
    expect(read?.failure).toEqual({ error });
  });
});
