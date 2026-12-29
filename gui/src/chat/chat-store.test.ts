/**
 * The chat panel's read model: folding one `read_chat` page into what the
 * panel already holds, and deciding from a `chat_changed` push whether a
 * re-read is needed. Both are pure, so the merge order, the cursor arithmetic
 * and the "is this stale" rule are settled here instead of inside a component.
 */
import { describe, it, expect } from 'vitest';

import {
  CHAT_HELD_MAX,
  CHAT_ROW_CHUNK,
  anyNeedsUser,
  applyChatChangedToRooms,
  applyChatHistoryCleared,
  applyRoomsList,
  chatDisplayNames,
  chatReloadAfterSeq,
  chatRoomGeneration,
  createChatRowChunks,
  createChatRowViews,
  emptyChatRoom,
  foldChatRead,
  mergeChatMessages,
  namedRooms,
  roomAfterRemoval,
  type ChatHistory,
  type ChatRoomState,
  type ChatRowChunk,
  type ChatRowView,
} from './chat-store';
import {
  formatChatBody,
  formatPathForDisplay,
  sanitizeForDisplay,
} from '../display/untrusted-text';
import { chat, describeDeliveryState } from '../ui-messages';
import type {
  ChatChanged,
  ChatMessage,
  ChatMessages,
  ChatParticipant,
  ChatRoomInfo,
  WindowStatus,
} from '../ipc/session-boundary';

/** A window-posted message with the given sequence number. */
function message(seq: number, overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    seq,
    at_ms: 1_700_000_000_000 + seq,
    from_kind: 'window',
    from_window_id: 'w-a',
    from_name: 'builder',
    displayFromName: sanitizeForDisplay('builder'),
    body: formatChatBody(`body ${seq}`),
    mentions: [],
    broadcast: false,
    deliveries: [],
    ...overrides,
  };
}

/** One `read_chat` page, empty unless overridden. */
function page(overrides: Partial<ChatMessages> = {}): ChatMessages {
  return {
    room_id: 'main',
    messages: [],
    next_after_seq: 0,
    halted: null,
    needs_user: false,
    roster: [],
    ...overrides,
  };
}

const ROSTER: ChatParticipant[] = [
  {
    window_id: 'w-a',
    displayWindowId: sanitizeForDisplay('w-a'),
    name: 'builder',
    displayName: sanitizeForDisplay('builder'),
  },
  {
    window_id: 'w-b',
    displayWindowId: sanitizeForDisplay('w-b'),
    name: 'reviewer',
    displayName: sanitizeForDisplay('reviewer'),
  },
];

/** A `chat_changed` payload for the room `main`. */
function changed(overrides: Partial<ChatChanged> = {}): ChatChanged {
  return { room_id: 'main', seq: 1, needs_user: false, ...overrides };
}

/** One `list_chat_rooms` row, unremarkable unless overridden. */
function roomInfo(overrides: Partial<ChatRoomInfo> = {}): ChatRoomInfo {
  return {
    room_id: 'main',
    name: 'main',
    displayName: formatPathForDisplay('main'),
    participant_count: 0,
    needs_user: false,
    halted: null,
    last_at_ms: null,
    ...overrides,
  };
}

describe('emptyChatRoom', () => {
  it('starts with no messages, a zero cursor, no halt, no attention and an empty roster', () => {
    expect(emptyChatRoom('main')).toEqual({
      roomId: 'main',
      messages: [],
      skipsEarlier: false,
      nextAfterSeq: 0,
      halted: null,
      needsUser: false,
      roster: [],
    });
  });
});

describe('mergeChatMessages: message list', () => {
  it('takes the messages of a first page into an empty room', () => {
    const merged = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(1), message(2)], next_after_seq: 2 })
    );
    expect(merged.messages.map((entry) => entry.seq)).toEqual([1, 2]);
  });

  it('appends a later page after what the room already holds', () => {
    const first = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(1), message(2)], next_after_seq: 2 })
    );
    const second = mergeChatMessages(
      first,
      page({ messages: [message(3), message(4)], next_after_seq: 4 })
    );
    expect(second.messages.map((entry) => entry.seq)).toEqual([1, 2, 3, 4]);
  });

  it('keeps one entry per seq and lets the page replace what the room holds (delivery states move on)', () => {
    const first = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: [message(1, { deliveries: [{ window_id: 'w-b', state: 'queued' }] })],
        next_after_seq: 1,
      })
    );
    const second = mergeChatMessages(
      first,
      page({
        messages: [message(1, { deliveries: [{ window_id: 'w-b', state: 'delivered' }] })],
        next_after_seq: 1,
      })
    );
    expect(second.messages).toHaveLength(1);
    expect(second.messages[0]?.deliveries).toEqual([{ window_id: 'w-b', state: 'delivered' }]);
  });

  it('sorts a page that arrives out of order', () => {
    const merged = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(3), message(1), message(2)], next_after_seq: 3 })
    );
    expect(merged.messages.map((entry) => entry.seq)).toEqual([1, 2, 3]);
  });

  it('collapses a seq repeated inside one page, keeping the last occurrence', () => {
    const merged = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: [
          message(1, { body: formatChatBody('first') }),
          message(1, { body: formatChatBody('second') }),
        ],
        next_after_seq: 1,
      })
    );
    expect(merged.messages).toHaveLength(1);
    expect(merged.messages[0]?.body).toBe('second');
  });

  it('merges an older page into a room that already holds newer messages', () => {
    const newer = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(5)], next_after_seq: 5 })
    );
    const merged = mergeChatMessages(
      newer,
      page({ messages: [message(2), message(3)], next_after_seq: 3 })
    );
    expect(merged.messages.map((entry) => entry.seq)).toEqual([2, 3, 5]);
  });

  it('leaves the state it was given untouched', () => {
    const before = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(1)], next_after_seq: 1 })
    );
    const snapshot = before.messages;
    mergeChatMessages(
      before,
      page({ messages: [message(2)], next_after_seq: 2, needs_user: true })
    );
    expect(before.messages).toBe(snapshot);
    expect(before.messages.map((entry) => entry.seq)).toEqual([1]);
    expect(before.needsUser).toBe(false);
  });
});

describe('mergeChatMessages: identity and cap', () => {
  const heldRoom = (): ChatRoomState =>
    mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(1), message(2), message(3)], next_after_seq: 3 })
    );

  it('keeps the held message objects and the held array when a re-read brings the same content', () => {
    const held = heldRoom();
    const merged = mergeChatMessages(
      held,
      page({ messages: [message(1), message(2), message(3)], next_after_seq: 3 })
    );
    expect(merged.messages).toBe(held.messages);
    merged.messages.forEach((entry, index) => expect(entry).toBe(held.messages[index]));
  });

  it('keeps the held object of every unchanged row when a read_tail style page starts mid-history and ends past it', () => {
    const held = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [1, 2, 3, 4, 5].map((seq) => message(seq)), next_after_seq: 5 })
    );
    const merged = mergeChatMessages(
      held,
      page({ messages: [3, 4, 5, 6, 7].map((seq) => message(seq)), next_after_seq: 7 })
    );
    expect(merged.messages.map((entry) => entry.seq)).toEqual([1, 2, 3, 4, 5, 6, 7]);
    [0, 1, 2, 3, 4].forEach((index) => expect(merged.messages[index]).toBe(held.messages[index]));
  });

  it('replaces only the message whose delivery moved on', () => {
    const held = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: [
          message(1, { deliveries: [{ window_id: 'w-b', state: 'queued' }] }),
          message(2, { deliveries: [{ window_id: 'w-b', state: 'queued' }] }),
        ],
        next_after_seq: 2,
      })
    );
    const merged = mergeChatMessages(
      held,
      page({
        messages: [
          message(1, { deliveries: [{ window_id: 'w-b', state: 'delivered' }] }),
          message(2, { deliveries: [{ window_id: 'w-b', state: 'queued' }] }),
        ],
        next_after_seq: 2,
      })
    );
    expect(merged.messages[0]).not.toBe(held.messages[0]);
    expect(merged.messages[0]?.deliveries).toEqual([{ window_id: 'w-b', state: 'delivered' }]);
    expect(merged.messages[1]).toBe(held.messages[1]);
    expect(merged.messages).not.toBe(held.messages);
  });

  it('keeps the newest heldMax messages and leaves the cursor, roster and halt alone', () => {
    const halt = { reason: 'repetition', since_ms: 1_700_000_000_000 };
    const merged = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: [1, 2, 3, 4, 5].map((seq) => message(seq)),
        next_after_seq: 5,
        roster: ROSTER,
        halted: halt,
      }),
      3
    );
    expect(merged.messages.map((entry) => entry.seq)).toEqual([3, 4, 5]);
    expect(merged.nextAfterSeq).toBe(5);
    expect(merged.roster).toEqual(ROSTER);
    expect(merged.halted).toEqual(halt);
  });

  it('cuts again from the old side when later pages append past the cap', () => {
    const first = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [1, 2, 3].map((seq) => message(seq)), next_after_seq: 3 }),
      3
    );
    const second = mergeChatMessages(
      first,
      page({ messages: [4, 5].map((seq) => message(seq)), next_after_seq: 5 }),
      3
    );
    expect(second.messages.map((entry) => entry.seq)).toEqual([3, 4, 5]);
    expect(second.messages[0]).toBe(first.messages[2]);
    expect(second.nextAfterSeq).toBe(5);
  });

  it('holds CHAT_HELD_MAX messages by default', () => {
    const merged = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: Array.from({ length: CHAT_HELD_MAX + 1 }, (_, index) => message(index + 1)),
        next_after_seq: CHAT_HELD_MAX + 1,
      })
    );
    expect(merged.messages).toHaveLength(CHAT_HELD_MAX);
    expect(merged.messages[0]?.seq).toBe(2);
    expect(merged.messages[merged.messages.length - 1]?.seq).toBe(CHAT_HELD_MAX + 1);
  });

  it('appends a strictly ascending page past the held end in order, without a duplicate', () => {
    const merged = mergeChatMessages(
      heldRoom(),
      page({ messages: [4, 5].map((seq) => message(seq)), next_after_seq: 5 })
    );
    const seqs = merged.messages.map((entry) => entry.seq);
    expect(seqs).toEqual([1, 2, 3, 4, 5]);
    expect(new Set(seqs).size).toBe(seqs.length);
  });

  it('still sorts and collapses a page that is not strictly ascending past the held end', () => {
    const unsorted = mergeChatMessages(
      heldRoom(),
      page({ messages: [5, 4].map((seq) => message(seq)), next_after_seq: 5 })
    );
    expect(unsorted.messages.map((entry) => entry.seq)).toEqual([1, 2, 3, 4, 5]);
    const repeated = mergeChatMessages(
      heldRoom(),
      page({
        messages: [
          message(4, { body: formatChatBody('first') }),
          message(4, { body: formatChatBody('second') }),
        ],
        next_after_seq: 4,
      })
    );
    expect(repeated.messages.map((entry) => entry.seq)).toEqual([1, 2, 3, 4]);
    expect(repeated.messages[3]?.body).toBe('second');
  });

  it('does not take the append path for a page of another room, however far past the held end it starts', () => {
    const merged = mergeChatMessages(
      heldRoom(),
      page({ room_id: 'other', messages: [4, 5].map((seq) => message(seq)), next_after_seq: 5 })
    );
    expect(merged.roomId).toBe('other');
    expect(merged.messages.map((entry) => entry.seq)).toEqual([4, 5]);
  });

  it('does not return the held array for a page of another room, empty or equal in content', () => {
    const held = heldRoom();
    const empty = mergeChatMessages(held, page({ room_id: 'other' }));
    expect(empty.roomId).toBe('other');
    expect(empty.messages).not.toBe(held.messages);
    expect(empty.messages).toEqual([]);
    const equal = mergeChatMessages(
      held,
      page({
        room_id: 'other',
        messages: [1, 2, 3].map((seq) => message(seq)),
        next_after_seq: 3,
      })
    );
    expect(equal.roomId).toBe('other');
    expect(equal.messages).not.toBe(held.messages);
  });
});

describe('mergeChatMessages: cursor', () => {
  it('advances the cursor to the page cursor', () => {
    const merged = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(1), message(2)], next_after_seq: 2 })
    );
    expect(merged.nextAfterSeq).toBe(2);
  });

  it('does not move the cursor back when a page reports an older cursor', () => {
    const ahead = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(9)], next_after_seq: 9 })
    );
    const merged = mergeChatMessages(ahead, page({ messages: [message(4)], next_after_seq: 4 }));
    expect(merged.nextAfterSeq).toBe(9);
  });

  it('keeps the cursor where it was when an empty page comes back', () => {
    const ahead = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(7)], next_after_seq: 7 })
    );
    const merged = mergeChatMessages(ahead, page({ next_after_seq: 7 }));
    expect(merged.nextAfterSeq).toBe(7);
    expect(merged.messages).toBe(ahead.messages);
  });
});

describe('mergeChatMessages: halt, attention and roster', () => {
  it('takes the halt the page reports', () => {
    const merged = mergeChatMessages(
      emptyChatRoom('main'),
      page({ halted: { reason: 'repetition', since_ms: 1_700_000_000_000 } })
    );
    expect(merged.halted).toEqual({ reason: 'repetition', since_ms: 1_700_000_000_000 });
  });

  it('clears a halt the room held once a page reports none', () => {
    const halted = mergeChatMessages(
      emptyChatRoom('main'),
      page({ halted: { reason: 'repetition', since_ms: 1_700_000_000_000 } })
    );
    expect(mergeChatMessages(halted, page()).halted).toBeNull();
  });

  it('takes the attention flag the page reports, in both directions', () => {
    const raised = mergeChatMessages(emptyChatRoom('main'), page({ needs_user: true }));
    expect(raised.needsUser).toBe(true);
    expect(mergeChatMessages(raised, page({ needs_user: false })).needsUser).toBe(false);
  });

  it('replaces the roster with the page roster, including an emptied one', () => {
    const withRoster = mergeChatMessages(emptyChatRoom('main'), page({ roster: ROSTER }));
    expect(withRoster.roster).toEqual(ROSTER);
    expect(mergeChatMessages(withRoster, page({ roster: [] })).roster).toEqual([]);
  });
});

describe('mergeChatMessages: another room', () => {
  it('drops what it held and follows the page when the page is for a different room', () => {
    const held = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(1), message(2)], next_after_seq: 2, needs_user: true })
    );
    const merged = mergeChatMessages(
      held,
      page({ room_id: 'other', messages: [message(1)], next_after_seq: 1 })
    );
    expect(merged.roomId).toBe('other');
    expect(merged.messages.map((entry) => entry.seq)).toEqual([1]);
    expect(merged.nextAfterSeq).toBe(1);
    expect(merged.needsUser).toBe(false);
  });
});

describe('chatReloadAfterSeq', () => {
  const held = mergeChatMessages(
    emptyChatRoom('main'),
    page({ messages: [message(1), message(2)], next_after_seq: 2 })
  );

  it('reads from the cursor when the push carries a seq past it', () => {
    expect(chatReloadAfterSeq(held, changed({ seq: 3 }))).toBe(2);
  });

  it('reads the row again when the push carries the cursor itself', () => {
    expect(chatReloadAfterSeq(held, changed({ seq: 2 }))).toBe(1);
  });

  it('reads the row again when the push carries an older seq the room still holds', () => {
    expect(chatReloadAfterSeq(held, changed({ seq: 1 }))).toBe(0);
  });

  it('reads the row again when a push repeats a seq whose attention flag has not moved', () => {
    const raised = mergeChatMessages(held, page({ next_after_seq: 2, needs_user: true }));
    expect(chatReloadAfterSeq(raised, changed({ seq: 2, needs_user: true }))).toBe(1);
  });

  it('reads from the start when the first push arrives into a room holding nothing', () => {
    const empty = mergeChatMessages(emptyChatRoom('main'), page());
    expect(chatReloadAfterSeq(empty, changed({ seq: 1 }))).toBe(0);
  });

  it('reads from the cursor when a push older than everything held moves the attention flag', () => {
    const evicted = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(5), message(9)], next_after_seq: 9 })
    );
    expect(chatReloadAfterSeq(evicted, changed({ seq: 3, needs_user: true }))).toBe(9);
  });

  it('does not read for a push older than everything held that carries the same attention flag', () => {
    const evicted = mergeChatMessages(
      emptyChatRoom('main'),
      page({ messages: [message(5), message(9)], next_after_seq: 9 })
    );
    expect(chatReloadAfterSeq(evicted, changed({ seq: 3 }))).toBeNull();
  });

  it('ignores a push for another room, however far ahead its seq is', () => {
    expect(chatReloadAfterSeq(held, changed({ room_id: 'other', seq: 99, needs_user: true }))).toBe(
      null
    );
  });

  it('ignores every push while no room has been read yet', () => {
    expect(chatReloadAfterSeq(emptyChatRoom(''), changed({ seq: 1, needs_user: true }))).toBeNull();
  });
});

/** The name `chatDisplayNames(state)` gives `windowId`. */
function nameOf(state: ChatRoomState, windowId: string): string {
  return chatDisplayNames(state)(windowId);
}

describe('chatDisplayNames', () => {
  it("returns the roster's name for a current participant", () => {
    const state = mergeChatMessages(emptyChatRoom('main'), page({ roster: ROSTER }));
    expect(nameOf(state, 'w-a')).toBe('builder');
  });

  it('falls back to a held message from_name for a window no longer in the roster', () => {
    const state = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: [
          message(1, {
            from_window_id: 'w-c',
            from_name: 'closed-window',
            displayFromName: sanitizeForDisplay('closed-window'),
          }),
        ],
        next_after_seq: 1,
        roster: ROSTER,
      })
    );
    expect(nameOf(state, 'w-c')).toBe('closed-window');
  });

  it('prefers the roster over stale history when both name the same window', () => {
    const state = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: [
          message(1, {
            from_window_id: 'w-a',
            from_name: 'stale-name',
            displayFromName: sanitizeForDisplay('stale-name'),
          }),
        ],
        next_after_seq: 1,
        roster: ROSTER,
      })
    );
    expect(nameOf(state, 'w-a')).toBe('builder');
  });

  it('falls back to the window id when neither the roster nor any held message names it', () => {
    const state = mergeChatMessages(emptyChatRoom('main'), page({ roster: ROSTER }));
    expect(nameOf(state, 'w-z')).toBe('w-z');
  });

  it('names a participant and a closed window by their display fields, not the raw names', () => {
    const state = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: [
          message(1, {
            from_window_id: 'w-c',
            from_name: 'clo\u202Esed\u200B',
            displayFromName: sanitizeForDisplay('closed'),
          }),
        ],
        next_after_seq: 1,
        roster: [
          {
            window_id: 'w-a',
            displayWindowId: sanitizeForDisplay('w-a'),
            name: 'bui\u2066lder',
            displayName: sanitizeForDisplay('builder'),
          },
        ],
      })
    );
    expect(nameOf(state, 'w-a')).toBe('builder');
    expect(nameOf(state, 'w-c')).toBe('closed');
  });
});

const statuses = new Map<string, WindowStatus>([
  ['w-a', 'running'],
  ['w-b', 'idle'],
]);

/** Rows: 1 from w-a to w-b, 2 from w-b to w-a, 3 from w-a to w-b. */
const rows = (): ChatMessage[] => [
  message(1, { deliveries: [{ window_id: 'w-b', state: 'delivered' }] }),
  message(2, {
    from_window_id: 'w-b',
    from_name: 'reviewer',
    displayFromName: sanitizeForDisplay('reviewer'),
    deliveries: [{ window_id: 'w-a', state: 'delivered' }],
  }),
  message(3, { deliveries: [{ window_id: 'w-b', state: 'queued' }] }),
];

const roomWith = (messages: ChatMessage[], roster = ROSTER): ChatRoomState =>
  mergeChatMessages(
    emptyChatRoom('main'),
    page({ messages, next_after_seq: messages[messages.length - 1]?.seq ?? 0, roster })
  );

describe('createChatRowViews', () => {
  /** The seqs whose view is not the same object in `before` and `after`. */
  const replacedSeqs = (
    before: readonly ChatRowView[],
    after: readonly ChatRowView[]
  ): number[] => {
    const earlier = new Map(before.map((view) => [view.message.seq, view]));
    return after
      .filter((view) => earlier.get(view.message.seq) !== view)
      .map((view) => view.message.seq);
  };

  it('returns the same view for every row when its input is the same', () => {
    const state = roomWith(rows());
    const viewsOf = createChatRowViews();
    const first = viewsOf(state, statuses);
    const second = viewsOf(state, statuses);
    expect(second.map((view) => view.message.seq)).toEqual([1, 2, 3]);
    expect(replacedSeqs(first, second)).toEqual([]);
  });

  it('returns the same views for a new status map with the same values', () => {
    const state = roomWith(rows());
    const viewsOf = createChatRowViews();
    const first = viewsOf(state, statuses);
    const second = viewsOf(state, new Map(statuses));
    expect(replacedSeqs(first, second)).toEqual([]);
  });

  it('replaces only the rows addressed to a renamed window', () => {
    const viewsOf = createChatRowViews();
    const held = roomWith(rows());
    const first = viewsOf(held, statuses);
    const renamed = ROSTER.map((entry) =>
      entry.window_id === 'w-b' ? { ...entry, displayName: sanitizeForDisplay('qa') } : entry
    );
    const second = viewsOf(
      mergeChatMessages(held, page({ next_after_seq: 3, roster: renamed })),
      statuses
    );
    expect(replacedSeqs(first, second)).toEqual([1, 3]);
  });

  it("replaces only the latest row a window sent when that window's status changes", () => {
    const state = roomWith(rows());
    const viewsOf = createChatRowViews();
    const first = viewsOf(state, statuses);
    const second = viewsOf(state, new Map(statuses).set('w-a', 'waiting_input'));
    expect(replacedSeqs(first, second)).toEqual([3]);
    expect(second.map((view) => view.status)).toEqual([undefined, 'idle', 'waiting_input']);
  });

  it('replaces only the row whose delivery moved on and reuses the parts of its body', () => {
    const viewsOf = createChatRowViews();
    const held = roomWith(rows());
    const first = viewsOf(held, statuses);
    const moved = mergeChatMessages(
      held,
      page({
        messages: [message(3, { deliveries: [{ window_id: 'w-b', state: 'delivered' }] })],
        next_after_seq: 3,
        roster: ROSTER,
      })
    );
    const second = viewsOf(moved, statuses);
    expect(replacedSeqs(first, second)).toEqual([3]);
    expect(second[2]?.blocks).toBe(first[2]?.blocks);
  });

  it('marks the first and the last row of a group, and renews the rows an arrival or a loss makes other', () => {
    const viewsOf = createChatRowViews();
    const flagsOf = (views: readonly ChatRowView[]): [boolean, boolean][] =>
      views.map((view) => [view.startsGroup, view.endsGroup]);
    const held = roomWith([message(1), message(2)]);
    const first = viewsOf(held, statuses);
    expect(flagsOf(first)).toEqual([
      [true, false],
      [false, true],
    ]);

    const arrived = viewsOf(
      mergeChatMessages(
        held,
        page({ messages: [message(3)], next_after_seq: 3, roster: ROSTER }),
        2
      ),
      statuses
    );
    expect(flagsOf(arrived)).toEqual([
      [true, false],
      [false, true],
    ]);
    expect(replacedSeqs(first, arrived)).toEqual([2, 3]);
  });

  it("puts a sender's status on the first row of its latest group, where its name is", () => {
    const messages = [...rows(), message(4), message(5)];
    const views = createChatRowViews()(roomWith(messages), statuses);
    expect(views.map((view) => view.status)).toEqual([
      undefined,
      'idle',
      'running',
      undefined,
      undefined,
    ]);
  });

  it('has the id of every window, and whether its name is also that of another sender', () => {
    const named = (seq: number, windowId: string, name: string): ChatMessage =>
      message(seq, {
        from_window_id: windowId,
        from_name: name,
        displayFromName: sanitizeForDisplay(name),
      });
    const messages = [
      named(1, 'w-a', 'builder'),
      named(2, 'w-old', 'Builder '),
      named(3, 'w-b', 'reviewer'),
      named(4, 'w-c', 'You'),
      message(5, { from_kind: 'user', from_window_id: null, from_name: 'user' }),
    ];
    const views = createChatRowViews(['You'])(roomWith(messages), statuses);
    expect(views.map((view) => view.senderId)).toEqual(['w-a', 'w-old', 'w-b', 'w-c', null]);
    expect(views.map((view) => view.isNameShared)).toEqual([true, true, false, true, false]);
  });

  it('tells on every row of a group that the name is shared, and beside a window a message went to', () => {
    const roster = ROSTER.map((entry) => ({ ...entry, displayName: sanitizeForDisplay('twin') }));
    const deliveries: ChatMessage['deliveries'] = [{ window_id: 'w-b', state: 'delivered' }];
    const twin = { displayFromName: sanitizeForDisplay('twin'), deliveries };
    const viewsOf = createChatRowViews();
    const apart = roomWith([message(1, twin), message(2, twin)]);
    const before = viewsOf(apart, statuses);
    expect(before.map((view) => view.isNameShared)).toEqual([false, false]);
    expect(before.map((view) => view.deliveries[0]?.targetId)).toEqual([null, null]);

    const after = viewsOf({ ...apart, roster }, statuses);
    expect(after.map((view) => view.isNameShared)).toEqual([true, true]);
    expect(after.map((view) => view.deliveries[0]?.targetId)).toEqual(['w-b', 'w-b']);
  });

  it('renews only the messages to the user once the user writes, and keeps that they were', () => {
    const viewsOf = createChatRowViews();
    const held = roomWith([message(1), message(2, { mentions: ['user'] })]);
    const first = viewsOf(held, statuses);
    expect(first.map((view) => view.toUser)).toEqual([null, 'asks']);
    const reply = message(3, { from_kind: 'user', from_window_id: null, from_name: 'user' });
    const second = viewsOf(
      mergeChatMessages(held, page({ messages: [reply], next_after_seq: 3, roster: ROSTER })),
      statuses
    );
    expect(second.map((view) => view.toUser)).toEqual([null, 'asked', null]);
    expect(replacedSeqs(first, second)).toEqual([2, 3]);
  });

  it('holds the start of a long body beside the whole, and none for a short one', () => {
    const long = formatChatBody(Array.from({ length: 40 }, (_, at) => `line ${at}`).join('\n'));
    const views = createChatRowViews()(
      roomWith([message(1), message(2, { body: long })]),
      statuses
    );
    expect(views[0]?.preview).toBeNull();
    const [start] = views[1]?.preview ?? [];
    const [whole] = views[1]?.blocks ?? [];
    expect(JSON.stringify(start)).toContain('line 13');
    expect(JSON.stringify(start)).not.toContain('line 14');
    expect(JSON.stringify(whole)).toContain('line 39');
  });

  it('keeps no view for a message the cap dropped: handing its seq back builds a new view', () => {
    const [one, two, three] = rows() as [ChatMessage, ChatMessage, ChatMessage];
    const viewsOf = createChatRowViews();
    const before = viewsOf(roomWith([one, two, three]), statuses);
    const capped = mergeChatMessages(
      roomWith([one, two, three]),
      page({ messages: [message(4), message(5)], next_after_seq: 5, roster: ROSTER }),
      3
    );
    const during = viewsOf(capped, statuses);
    expect(replacedSeqs(before, during)).toEqual([3, 4, 5]);
    const again = viewsOf(roomWith([one]), statuses);
    expect(again[0]?.message).toBe(one);
    expect(again[0]).not.toBe(before[0]);
  });

  it('does not reuse a view of the previous room for the same seq and message', () => {
    const [one] = rows() as [ChatMessage];
    const viewsOf = createChatRowViews();
    const inMain = viewsOf(roomWith([one]), statuses);
    const other = mergeChatMessages(
      emptyChatRoom('other'),
      page({ room_id: 'other', messages: [one], next_after_seq: 1, roster: ROSTER })
    );
    const inOther = viewsOf(other, statuses);
    expect(inOther[0]?.message).toBe(one);
    expect(inOther[0]).not.toBe(inMain[0]);
  });
});

describe('createChatRowChunks', () => {
  const seqsOf = (chunks: readonly ChatRowChunk[]): number[][] =>
    chunks.map((chunk) => chunk.views.map((view) => view.message.seq));

  /** The keys whose chunk is not the same object in `before` and `after`. */
  const replacedKeys = (
    before: readonly ChatRowChunk[],
    after: readonly ChatRowChunk[]
  ): number[] => {
    const earlier = new Map(before.map((chunk) => [chunk.key, chunk]));
    return after.filter((chunk) => earlier.get(chunk.key) !== chunk).map((chunk) => chunk.key);
  };

  /** Seqs 1 to 7: rows() then 4 to 7, so size 3 gives [1, 2] [3, 4, 5] [6, 7]. */
  const sevenRows = (four: ChatMessage = message(4)): ChatMessage[] => [
    ...rows(),
    four,
    message(5),
    message(6),
    message(7),
  ];

  it('puts each row in the chunk keyed floor(seq / size), in seq order, gaps included', () => {
    const views = createChatRowViews()(
      roomWith([...rows(), message(4), message(5), message(7), message(10)]),
      statuses
    );
    const chunks = createChatRowChunks(3)(views);
    expect(chunks.map((chunk) => chunk.key)).toEqual([0, 1, 2, 3]);
    expect(seqsOf(chunks)).toEqual([[1, 2], [3, 4, 5], [7], [10]]);
    const joined = chunks.flatMap((chunk) => [...chunk.views]);
    expect(joined).toHaveLength(views.length);
    joined.forEach((view, index) => expect(view).toBe(views[index]));

    const atEdge = createChatRowViews()(
      roomWith([message(CHAT_ROW_CHUNK - 1), message(CHAT_ROW_CHUNK)]),
      statuses
    );
    expect(createChatRowChunks()(atEdge).map((chunk) => chunk.key)).toEqual([0, 1]);
  });

  it('returns the same chunk objects for the same views, even in a new array', () => {
    const views = createChatRowViews()(roomWith([...rows(), message(4)]), statuses);
    const chunksOf = createChatRowChunks(2);
    const first = chunksOf(views);
    const second = chunksOf(views);
    const third = chunksOf([...views]);
    expect(seqsOf(second)).toEqual([[1], [2, 3], [4]]);
    expect(replacedKeys(first, second)).toEqual([]);
    expect(replacedKeys(first, third)).toEqual([]);
  });

  it('renews only the head and tail chunks when an arrival pushes the oldest row out, and drops a chunk the cap emptied', () => {
    const viewsOf = createChatRowViews();
    const chunksOf = createChatRowChunks(3);
    const held = roomWith(sevenRows());
    const first = chunksOf(viewsOf(held, statuses));

    const arrived = mergeChatMessages(
      held,
      page({ messages: [message(8)], next_after_seq: 8, roster: ROSTER }),
      7
    );
    const second = chunksOf(viewsOf(arrived, statuses));
    expect(seqsOf(second)).toEqual([[2], [3, 4, 5], [6, 7, 8]]);
    expect(replacedKeys(first, second)).toEqual([0, 2]);

    const emptied = mergeChatMessages(
      arrived,
      page({ messages: [message(9)], next_after_seq: 9, roster: ROSTER }),
      7
    );
    const third = chunksOf(viewsOf(emptied, statuses));
    expect(third.map((chunk) => chunk.key)).toEqual([1, 2, 3]);
    expect(replacedKeys(second, third)).toEqual([2, 3]);
  });

  it('renews only the chunk of a middle row whose delivery moved on', () => {
    const viewsOf = createChatRowViews();
    const chunksOf = createChatRowChunks(3);
    const held = roomWith(
      sevenRows(message(4, { deliveries: [{ window_id: 'w-b', state: 'queued' }] }))
    );
    const first = chunksOf(viewsOf(held, statuses));
    const moved = mergeChatMessages(
      held,
      page({
        messages: [message(4, { deliveries: [{ window_id: 'w-b', state: 'delivered' }] })],
        next_after_seq: 7,
        roster: ROSTER,
      })
    );
    const second = chunksOf(viewsOf(moved, statuses));
    expect(seqsOf(second)).toEqual([
      [1, 2],
      [3, 4, 5],
      [6, 7],
    ]);
    expect(replacedKeys(first, second)).toEqual([1]);
  });

  it('builds a new chunk for a key that left the table, and for the same rows as new views of another room', () => {
    const viewsOf = createChatRowViews();
    const chunksOf = createChatRowChunks(2);
    const messages = rows();
    const inMain = viewsOf(roomWith(messages), statuses);
    const first = chunksOf(inMain);
    const without = chunksOf(inMain.slice(1));
    expect(without.map((chunk) => chunk.key)).toEqual([1]);
    expect(without[0]).toBe(first[1]);

    const back = chunksOf(inMain);
    expect(back.map((chunk) => chunk.key)).toEqual([0, 1]);
    expect(back[0]).not.toBe(first[0]);
    expect(back[0]?.views[0]).toBe(inMain[0]);

    const other = mergeChatMessages(
      emptyChatRoom('other'),
      page({ room_id: 'other', messages, next_after_seq: 3, roster: ROSTER })
    );
    const inOther = chunksOf(viewsOf(other, statuses));
    expect(seqsOf(inOther)).toEqual([[1], [2, 3]]);
    expect(inOther[0]?.views[0]?.message).toBe(messages[0]);
    expect(replacedKeys(back, inOther)).toEqual([0, 1]);
  });

  it('returns no chunks for no views', () => {
    const chunksOf = createChatRowChunks(2);
    expect(chunksOf([])).toEqual([]);
    chunksOf(createChatRowViews()(roomWith(rows()), statuses));
    expect(chunksOf([])).toEqual([]);
  });
});

describe('applyRoomsList', () => {
  it('keeps the wire order (main first, then by recency) rather than re-sorting', () => {
    const wire = [
      roomInfo({ room_id: 'main', name: 'main' }),
      roomInfo({ room_id: 'r-yagura', name: 'yagura' }),
      roomInfo({ room_id: 'r-test', name: 'yagura_test' }),
    ];
    const rooms = applyRoomsList(wire);
    expect([...rooms.values()].map((entry) => entry.room_id)).toEqual([
      'main',
      'r-yagura',
      'r-test',
    ]);
  });

  it('keys each row by its room_id', () => {
    const row = roomInfo({ room_id: 'r-yagura', name: 'yagura', participant_count: 3 });
    const rooms = applyRoomsList([row]);
    expect(rooms.get('r-yagura')).toEqual(row);
  });

  it('accepts an empty list', () => {
    expect(applyRoomsList([]).size).toBe(0);
  });

  it('holds nothing left over from an earlier call (a fresh list fully replaces what came before)', () => {
    const first = applyRoomsList([roomInfo({ room_id: 'main' }), roomInfo({ room_id: 'r-old' })]);
    expect(first.has('r-old')).toBe(true);
    const second = applyRoomsList([roomInfo({ room_id: 'main' })]);
    expect(second.has('r-old')).toBe(false);
    expect(second.size).toBe(1);
  });
});

describe('namedRooms', () => {
  it('keeps the rooms with a name to draw, under that name, and drops the unnamed and empty-named ones', () => {
    const rows = [
      roomInfo({ room_id: 'r-new', name: '', displayName: null }),
      roomInfo({
        room_id: 'r-yagura',
        name: 'yagura',
        displayName: formatPathForDisplay('yagura'),
      }),
      roomInfo({ room_id: 'r-blank', name: '', displayName: sanitizeForDisplay('') }),
    ];
    expect(namedRooms(rows)).toEqual([
      {
        room_id: 'r-yagura',
        name: 'yagura',
        displayName: 'yagura',
        participant_count: 0,
        needs_user: false,
        halted: null,
        last_at_ms: null,
      },
    ]);
  });
});

describe('anyNeedsUser', () => {
  it('is false for an empty map', () => {
    expect(anyNeedsUser(new Map())).toBe(false);
  });

  it('is false when every room reports needs_user false', () => {
    const rooms = applyRoomsList([
      roomInfo({ room_id: 'main', needs_user: false }),
      roomInfo({ room_id: 'r-yagura', needs_user: false }),
    ]);
    expect(anyNeedsUser(rooms)).toBe(false);
  });

  it('is true when exactly one room needs the user, regardless of its position', () => {
    const rooms = applyRoomsList([
      roomInfo({ room_id: 'main', needs_user: false }),
      roomInfo({ room_id: 'r-yagura', needs_user: false }),
      roomInfo({ room_id: 'r-test', needs_user: true }),
    ]);
    expect(anyNeedsUser(rooms)).toBe(true);
  });

  it('is true when every room needs the user', () => {
    const rooms = applyRoomsList([
      roomInfo({ room_id: 'main', needs_user: true }),
      roomInfo({ room_id: 'r-yagura', needs_user: true }),
    ]);
    expect(anyNeedsUser(rooms)).toBe(true);
  });
});

describe('applyChatChangedToRooms: a room already in the list', () => {
  it('updates only needs_user, leaving name, participant_count, halted and last_at_ms untouched', () => {
    const rooms = applyRoomsList([
      roomInfo({
        room_id: 'r-yagura',
        name: 'yagura',
        displayName: formatPathForDisplay('yagura'),
        participant_count: 3,
        needs_user: false,
        halted: { reason: 'repetition', since_ms: 1_700_000_000_000 },
        last_at_ms: 42,
      }),
    ]);
    const updated = applyChatChangedToRooms(
      rooms,
      changed({ room_id: 'r-yagura', seq: 9, needs_user: true })
    );
    expect(updated.get('r-yagura')).toEqual({
      room_id: 'r-yagura',
      name: 'yagura',
      displayName: 'yagura',
      participant_count: 3,
      needs_user: true,
      halted: { reason: 'repetition', since_ms: 1_700_000_000_000 },
      last_at_ms: 42,
    });
  });

  it('leaves a room the push does not name untouched', () => {
    const rooms = applyRoomsList([
      roomInfo({ room_id: 'main', needs_user: false }),
      roomInfo({ room_id: 'r-yagura', needs_user: false }),
    ]);
    const updated = applyChatChangedToRooms(rooms, changed({ room_id: 'r-yagura' }));
    expect(updated.get('main')).toEqual(rooms.get('main'));
  });

  it('does not mutate the map it was given', () => {
    const rooms = applyRoomsList([roomInfo({ room_id: 'r-yagura', needs_user: false })]);
    const updated = applyChatChangedToRooms(
      rooms,
      changed({ room_id: 'r-yagura', needs_user: true })
    );
    expect(rooms.get('r-yagura')?.needs_user).toBe(false);
    expect(updated).not.toBe(rooms);
  });
});

describe('applyChatChangedToRooms: a room not yet in the list', () => {
  it('adds a minimal row: empty name, no display name, zero participants, needs_user from the payload, no halted key', () => {
    const rooms = applyRoomsList([roomInfo({ room_id: 'main' })]);
    const updated = applyChatChangedToRooms(
      rooms,
      changed({ room_id: 'r-new', seq: 1, needs_user: true })
    );
    const added = updated.get('r-new');
    expect(added).toEqual({
      room_id: 'r-new',
      name: '',
      displayName: null,
      participant_count: 0,
      needs_user: true,
      last_at_ms: null,
    });
    if (added === undefined) {
      throw new Error('the push did not add a row for the unseen room');
    }
    expect('halted' in added).toBe(false);
  });

  it('keeps the rooms the push did not name, alongside the new minimal row', () => {
    const rooms = applyRoomsList([roomInfo({ room_id: 'main', name: 'main' })]);
    const updated = applyChatChangedToRooms(rooms, changed({ room_id: 'r-new' }));
    expect(updated.get('main')).toEqual(rooms.get('main'));
    expect(updated.size).toBe(2);
  });

  it('raises the aggregate badge for a push from a room the list has never reported', () => {
    const rooms = applyRoomsList([roomInfo({ room_id: 'main', needs_user: false })]);
    expect(anyNeedsUser(rooms)).toBe(false);
    const updated = applyChatChangedToRooms(rooms, changed({ room_id: 'r-new', needs_user: true }));
    expect(anyNeedsUser(updated)).toBe(true);
  });
});

describe('chatReloadAfterSeq: rooms with nothing held', () => {
  it('does not read for a push at the cursor of a room that holds nothing and has the same attention flag', () => {
    const empty = emptyChatRoom('main');
    expect(chatReloadAfterSeq(empty, changed({ seq: 0 }))).toBeNull();
  });

  it('reads from the cursor for such a push when the attention flag moved', () => {
    const empty = emptyChatRoom('main');
    expect(chatReloadAfterSeq(empty, changed({ seq: 0, needs_user: true }))).toBe(0);
  });

  it('ignores a push that names no room while no room has been read yet', () => {
    expect(chatReloadAfterSeq(emptyChatRoom(''), changed({ room_id: '', seq: 1 }))).toBeNull();
  });
});

describe('chatDisplayNames: the most recent message wins', () => {
  it('names a closed window by what it called itself last', () => {
    const state = mergeChatMessages(
      emptyChatRoom('main'),
      page({
        messages: [
          message(1, {
            from_window_id: 'w-c',
            from_name: 'first-name',
            displayFromName: sanitizeForDisplay('first-name'),
          }),
          message(2, {
            from_window_id: 'w-d',
            from_name: 'other',
            displayFromName: sanitizeForDisplay('other'),
          }),
          message(3, {
            from_window_id: 'w-c',
            from_name: 'renamed',
            displayFromName: sanitizeForDisplay('renamed'),
          }),
          message(4, {
            from_window_id: 'w-d',
            from_name: 'other-later',
            displayFromName: sanitizeForDisplay('other-later'),
          }),
        ],
        next_after_seq: 4,
      })
    );
    expect(nameOf(state, 'w-c')).toBe('renamed');
  });
});

/** The rooms after one page that follows what is held. */
const foldChatPage = (
  history: ChatHistory,
  roomId: string,
  generation: number,
  next: ChatMessages
): Map<string, ChatRoomState> => foldChatRead(history, roomId, generation, { next, newest: null });

/** What the panel holds after reading `pages` into an otherwise empty history. */
function historyWith(...pages: ChatMessages[]): ChatHistory {
  let history: ChatHistory = { states: new Map(), generations: new Map() };
  for (const read of pages) {
    const generation = chatRoomGeneration(history.generations, read.room_id);
    history = { ...history, states: foldChatPage(history, read.room_id, generation, read) };
  }
  return history;
}

describe('applyChatHistoryCleared', () => {
  it('drops what the cleared room held, its cursor included', () => {
    const before = historyWith(
      page({ room_id: 'r-a', messages: [message(1), message(2)], next_after_seq: 2 })
    );
    const after = applyChatHistoryCleared(before, 'r-a');
    expect(after.states.has('r-a')).toBe(false);
  });

  it('leaves the other rooms as they were', () => {
    const before = historyWith(
      page({ room_id: 'r-a', messages: [message(1)], next_after_seq: 1 }),
      page({ room_id: 'r-b', messages: [message(5)], next_after_seq: 5 })
    );
    const after = applyChatHistoryCleared(before, 'r-a');
    expect(after.states.get('r-b')).toEqual(before.states.get('r-b'));
    expect(chatRoomGeneration(after.generations, 'r-b')).toBe(
      chatRoomGeneration(before.generations, 'r-b')
    );
  });

  it('moves the room to a new generation every time, a room never read included', () => {
    const empty: ChatHistory = { states: new Map(), generations: new Map() };
    const once = applyChatHistoryCleared(empty, 'r-a');
    const twice = applyChatHistoryCleared(once, 'r-a');
    const start = chatRoomGeneration(empty.generations, 'r-a');
    expect(chatRoomGeneration(once.generations, 'r-a')).not.toBe(start);
    expect(chatRoomGeneration(twice.generations, 'r-a')).not.toBe(
      chatRoomGeneration(once.generations, 'r-a')
    );
  });

  it('leaves the history it was given unchanged', () => {
    const before = historyWith(page({ room_id: 'r-a', messages: [message(1)], next_after_seq: 1 }));
    const generation = chatRoomGeneration(before.generations, 'r-a');
    applyChatHistoryCleared(before, 'r-a');
    expect(before.states.has('r-a')).toBe(true);
    expect(chatRoomGeneration(before.generations, 'r-a')).toBe(generation);
  });
});

describe('foldChatRead', () => {
  it('merges a page read in the current generation into what the room holds', () => {
    const before = historyWith(page({ room_id: 'r-a', messages: [message(1)], next_after_seq: 1 }));
    const states = foldChatPage(
      before,
      'r-a',
      chatRoomGeneration(before.generations, 'r-a'),
      page({ room_id: 'r-a', messages: [message(2)], next_after_seq: 2 })
    );
    expect(states.get('r-a')?.messages.map((entry) => entry.seq)).toEqual([1, 2]);
    expect(states.get('r-a')?.nextAfterSeq).toBe(2);
  });

  it('drops a page read before the room was cleared, so cleared messages do not come back', () => {
    const before = historyWith(page({ room_id: 'r-a', messages: [message(1)], next_after_seq: 1 }));
    const issued = chatRoomGeneration(before.generations, 'r-a');
    const cleared = applyChatHistoryCleared(before, 'r-a');
    const states = foldChatPage(
      cleared,
      'r-a',
      issued,
      page({ room_id: 'r-a', messages: [message(1), message(2)], next_after_seq: 2 })
    );
    expect(states.has('r-a')).toBe(false);
  });

  it('takes a page read after the clear into the emptied room', () => {
    const before = historyWith(page({ room_id: 'r-a', messages: [message(1)], next_after_seq: 1 }));
    const cleared = applyChatHistoryCleared(before, 'r-a');
    const states = foldChatPage(
      cleared,
      'r-a',
      chatRoomGeneration(cleared.generations, 'r-a'),
      page({ room_id: 'r-a', messages: [message(7)], next_after_seq: 7 })
    );
    expect(states.get('r-a')?.messages.map((entry) => entry.seq)).toEqual([7]);
  });

  it('keeps a stale page for one room from touching another', () => {
    const before = historyWith(
      page({ room_id: 'r-a', messages: [message(1)], next_after_seq: 1 }),
      page({ room_id: 'r-b', messages: [message(3)], next_after_seq: 3 })
    );
    const issued = chatRoomGeneration(before.generations, 'r-a');
    const cleared = applyChatHistoryCleared(before, 'r-a');
    const states = foldChatPage(cleared, 'r-a', issued, page({ room_id: 'r-a' }));
    expect(states.get('r-b')).toEqual(before.states.get('r-b'));
  });
});

describe('foldChatRead: the newest page', () => {
  const pageOf = (...seqs: number[]): ChatMessages =>
    page({ messages: seqs.map((seq) => message(seq)), next_after_seq: seqs[seqs.length - 1] ?? 0 });
  const readNewest = (history: ChatHistory, newest: ChatMessages): ChatRoomState | undefined =>
    foldChatRead(history, 'main', 0, { next: null, newest }).get('main');
  const seqsOf = (state: ChatRoomState | undefined): number[] | undefined =>
    state?.messages.map(({ seq }) => seq);

  it('is all there is of a room nothing is held of', () => {
    const state = readNewest(historyWith(), pageOf(8, 9));
    expect(seqsOf(state)).toEqual([8, 9]);
    expect(state?.skipsEarlier).toBe(false);
  });

  it('joins on to what is held when it follows it', () => {
    const state = readNewest(historyWith(pageOf(1, 2)), pageOf(3, 4));
    expect(seqsOf(state)).toEqual([1, 2, 3, 4]);
    expect(state?.skipsEarlier).toBe(false);
  });

  it('takes the place of what is held after a gap, says so, and no later read opens a gap', () => {
    const states = foldChatRead(historyWith(pageOf(1, 2)), 'main', 0, {
      next: pageOf(3),
      newest: pageOf(8, 9),
    });
    const state = states.get('main');
    expect(seqsOf(state)).toEqual([8, 9]);
    expect(state?.nextAfterSeq).toBe(9);
    expect(state?.skipsEarlier).toBe(true);

    const after = foldChatPage({ states, generations: new Map() }, 'main', 0, pageOf(4, 5, 9, 10));
    expect(seqsOf(after.get('main'))).toEqual([8, 9, 10]);
    expect(after.get('main')?.skipsEarlier).toBe(true);
  });

  it('leaves the rooms as they were when nothing was read', () => {
    const before = historyWith(pageOf(1));
    const nothing = { next: null, newest: null };
    expect(foldChatRead(before, 'main', 0, nothing)).toEqual(before.states);
    expect(foldChatRead(before, 'other', 0, nothing).has('other')).toBe(false);
  });
});

describe('roomAfterRemoval', () => {
  const listed = applyRoomsList([
    roomInfo({ room_id: 'main', name: 'main' }),
    roomInfo({ room_id: 'r-a', name: 'yagura' }),
  ]);

  it('keeps a room that is still listed', () => {
    expect(roomAfterRemoval('r-a', listed)).toBe('r-a');
  });

  it('moves to main when the shown room is no longer listed', () => {
    expect(roomAfterRemoval('r-gone', listed)).toBe('main');
  });

  it('leaves no room selected while none was', () => {
    expect(roomAfterRemoval('', listed)).toBe('');
  });
});

/**
 * The chip each delivery shows in the panel: the two states the daemon
 * reports for a post that is waiting or handed over each read from a wording
 * of their own, never the fallback for a state this build does not know.
 */
describe('the delivery chip wording', () => {
  /** Every plain wording the chat resource holds. */
  const chatWords = new Set(Object.values(chat).filter((value) => typeof value === 'string'));

  it.each(['queued', 'delivered'])('words the %s state from its own resource entry', (state) => {
    const word = describeDeliveryState(state);

    expect(chatWords.has(word)).toBe(true);
    expect(word).not.toBe(chat.deliveryUnknown);
  });

  it('words a queued delivery and a delivered one differently', () => {
    expect(describeDeliveryState('queued')).not.toBe(describeDeliveryState('delivered'));
  });
});
