import { describe, expect, it } from 'vitest';

import { formatChatBody, sanitizeForDisplay } from '../display/untrusted-text';
import type { ChatMessage } from '../ipc/session-boundary';
import { GROUP_PAUSE_MS, isToUser, placeMessages, sharedNames } from './message-groups';

const AT = 1_700_000_000_000;

function message(seq: number, overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    seq,
    at_ms: AT,
    from_kind: 'window',
    from_window_id: 'w-a',
    from_name: 'builder',
    displayFromName: sanitizeForDisplay('builder'),
    body: formatChatBody('text'),
    mentions: [],
    broadcast: false,
    deliveries: [],
    ...overrides,
  };
}

const USER = { from_kind: 'user', from_window_id: null, from_name: 'user' } as const;
const SYSTEM = { from_kind: 'system', from_window_id: null, from_name: 'system' } as const;
const EXTERNAL = { from_kind: 'external', from_window_id: null, from_name: 'external' } as const;

/** The seqs of `messages`, group by group. */
function groupsOf(messages: ChatMessage[]): number[][] {
  const groups: number[][] = [];
  let open = false;
  for (const { message: placed, place } of placeMessages(messages)) {
    expect(place.startsGroup, `seq ${placed.seq}`).toBe(!open);
    if (place.startsGroup) {
      groups.push([]);
    }
    groups[groups.length - 1]?.push(placed.seq);
    open = !place.endsGroup;
  }
  expect(open).toBe(false);
  return groups;
}

describe('groups', () => {
  it('has none without messages', () => {
    expect(placeMessages([])).toEqual([]);
  });

  it.each([
    ['one sender in a row', {}, {}, true],
    ['the longest pause', {}, { at_ms: AT + GROUP_PAUSE_MS }, true],
    ['a longer pause', {}, { at_ms: AT + GROUP_PAUSE_MS + 1 }, false],
    ['a clock set back by more', {}, { at_ms: AT - GROUP_PAUSE_MS - 1 }, false],
    ['another window', {}, { from_window_id: 'w-b' }, false],
    ['a window renamed in between', {}, { from_name: 'maker' }, false],
    ['a message to everyone after one that is not', {}, { broadcast: true }, false],
    ['two to everyone', { broadcast: true }, { broadcast: true }, true],
    ['a message to the user after one that is not', {}, { mentions: ['user'] }, false],
    ['two to the user', { mentions: ['user'] }, { mentions: ['user', 'w-b'] }, true],
    ['two to different windows', { mentions: ['w-b'] }, { mentions: ['w-c'] }, true],
    ['two of the user', USER, USER, true],
    ['the user and a caller from outside', USER, EXTERNAL, false],
    ['two notices of yagura', SYSTEM, SYSTEM, false],
  ] as const)('%s', (_, first, second, isOne) => {
    const messages = [
      message(1, first as Partial<ChatMessage>),
      message(2, second as Partial<ChatMessage>),
    ];
    expect(groupsOf(messages)).toEqual(isOne ? [[1, 2]] : [[1], [2]]);
  });

  it('measures the pause from the message before, and ends a group at anyone else', () => {
    const minutes = (count: number): { at_ms: number } => ({ at_ms: AT + count * 60_000 });
    expect(
      groupsOf([
        message(1, minutes(0)),
        message(2, minutes(4)),
        message(3, minutes(8)),
        message(4, { ...SYSTEM, ...minutes(8) }),
        message(5, minutes(9)),
      ])
    ).toEqual([[1, 2, 3], [4], [5]]);
  });

  it("points out the first message of each window's latest group", () => {
    const placed = placeMessages([
      message(1),
      message(2, { from_window_id: 'w-b' }),
      message(3),
      message(4),
      message(5, USER),
    ]);
    expect(placed.map(({ isLatestOfSender }) => isLatestOfSender)).toEqual([
      false,
      true,
      true,
      false,
      false,
    ]);
  });
});

describe('names that tell nobody apart', () => {
  const isShared = (name: string, other: string): boolean =>
    sharedNames(
      [name, other].map((written, index) =>
        message(index + 1, {
          from_window_id: `w-${index}`,
          displayFromName: sanitizeForDisplay(written),
        })
      ),
      [],
      ['You']
    )(name);

  it.each([
    ['builder', ' Builder '],
    ['qa lead', 'qa  lead'],
    ['qa lead', 'qa\u00A0lead'],
    ['qa lead', 'qa\u2800lead'],
    ['qa-lead', 'QA_lead'],
    ['builder', '\uFF42uilder'],
    ['caf\u00E9', 'cafe\u0301'],
  ])('takes %j and %j for the same', (name, other) => {
    expect(isShared(name, other)).toBe(true);
  });

  it('keeps other names apart, and one window under its own name', () => {
    expect(isShared('builder', 'builder 2')).toBe(false);
    expect(isShared('qalead', 'qa lead')).toBe(false);
    expect(sharedNames([message(1), message(2)], [], ['You'])('builder')).toBe(false);
  });

  it('counts the names of the senders that are no window', () => {
    expect(isShared('\uFF39ou', 'builder')).toBe(true);
  });
});

describe('messages to the user', () => {
  const toUserOf = (messages: ChatMessage[]): unknown[] =>
    placeMessages(messages).map(({ place }) => place.toUser);

  it('waits until the user writes in the room, whatever they write', () => {
    const asks = message(1, { mentions: ['w-b', 'user'] });
    const another = message(2, { ...SYSTEM, mentions: ['user'] });
    expect(toUserOf([asks, another])).toEqual(['asks', 'asks']);
    expect(toUserOf([asks, another, message(3, USER)])).toEqual(['asked', 'asked', null]);
    expect(
      toUserOf([asks, message(2, { ...USER, broadcast: true }), message(3, { mentions: ['user'] })])
    ).toEqual(['asked', null, 'asks']);
  });

  it('goes by whom the daemon addressed it to, not by its text', () => {
    expect(isToUser(message(1, { body: formatChatBody('@user asks you') }))).toBe(false);
    expect(isToUser(message(1, { mentions: ['user-2'] }))).toBe(false);
    expect(isToUser(message(1, { ...USER, mentions: ['user'] }))).toBe(false);
    expect(isToUser(message(1, { mentions: ['user'] }))).toBe(true);
  });
});
