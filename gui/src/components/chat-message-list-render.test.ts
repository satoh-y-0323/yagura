/**
 * What the messages of a chat room are drawn as: text an agent wrote is given lists and code
 * and nothing else, so no markup, link or picture in it comes to life.
 */
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import {
  createChatRowChunks,
  createChatRowViews,
  emptyChatRoom,
  type ChatRoomState,
} from '../chat/chat-store';
import { formatChatBody, sanitizeForDisplay } from '../display/untrusted-text';
import type { ChatMessage } from '../ipc/session-boundary';
import { chat } from '../ui-messages';

import ChatMessageList from './ChatMessageList.svelte';

function message(seq: number, body: string, overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    seq,
    at_ms: 1_700_000_000_000,
    from_kind: 'window',
    from_window_id: 'w-a',
    from_name: 'builder',
    displayFromName: sanitizeForDisplay('builder'),
    body: formatChatBody(body),
    mentions: [],
    broadcast: false,
    deliveries: [],
    ...overrides,
  };
}

function draw(messages: ChatMessage[], expanded: number[] = []): string {
  const room: ChatRoomState = { ...emptyChatRoom('main'), messages };
  return render(ChatMessageList, {
    props: {
      chunks: createChatRowChunks()(createChatRowViews()(room, new Map())),
      tabStop: messages[messages.length - 1]?.seq ?? null,
      expanded: new Set(expanded),
      onToggle: () => undefined,
    },
  }).body;
}

/** How often `part` is in `body`. */
const count = (body: string, part: string): number => body.split(part).length - 1;

/** The text a reader sees, tags and Svelte's own marks taken out. */
const textOf = (body: string): string => body.replace(/<!--.*?-->|<[^>]*>/gs, '');

describe('ChatMessageList', () => {
  const RISKY =
    '<img src=x onerror=alert(1)> <a href="https://example.com">a</a> [b](javascript:c) ' +
    '![d](https://example.com/e.png) https://example.com \u202Eend';

  it.each([
    ['text', RISKY],
    ['a list', `- ${RISKY}\n1. ${RISKY}`],
    ['code', `\`${RISKY}\``],
    ['a block of code and what is after its fence', `\`\`\`${RISKY}\n${RISKY}\n\`\`\``],
  ])('draws markup, links and pictures in %s as the text they are', (_, body) => {
    const drawn = draw([message(1, body)]);
    expect(drawn).not.toMatch(/<(a|img|script|iframe)\b/);
    expect(drawn).not.toContain('\u202E');
    const shown = textOf(drawn);
    expect(shown).toContain('&lt;img src=x onerror=alert(1)>');
    expect(shown).toContain('[b](javascript:c) ![d](https://example.com/e.png)');
    expect(shown).toContain('\\u{202E}end');
  });

  it('says the name once for a group, and the time of every message', () => {
    const drawn = draw([message(1, 'one'), message(2, 'two'), message(3, 'three')]);
    expect(count(textOf(drawn), 'builder')).toBe(1);
    expect(count(drawn, '<time')).toBe(3);
    expect(count(drawn, 'aria-label="Window w-a, builder, ')).toBe(3);
  });

  it('marks a sender that is no window by its kind, which no name gives a window', () => {
    const own = (from_kind: 'user' | 'external' | 'system'): Partial<ChatMessage> => ({
      from_kind,
      from_window_id: null,
      mentions: from_kind === 'user' ? [] : ['user'],
    });
    for (const [kind, name, word] of [
      ['user', chat.senderYou, chat.kindYou],
      ['external', chat.senderExternal, chat.kindExternal],
      ['system', chat.senderYagura, chat.kindYagura],
    ] as const) {
      const drawn = draw([message(1, 'text', own(kind))]);
      expect(drawn).toContain(`role="img" aria-label="${word}"`);
      expect(drawn).toMatch(new RegExp(`<article[^>]*aria-label="[^"]*${name}, ${word}, `));
      expect(textOf(drawn)).not.toContain(word);

      const called = draw([message(1, 'text', { displayFromName: sanitizeForDisplay(name) })]);
      expect(called).not.toContain('role="img"');
      expect(called).toContain(`aria-label="Window w-a, ${name}, `);
    }
  });

  it('tells windows of one name apart in what every message is called, and once in view', () => {
    const drawn = draw([
      message(1, 'one', { from_window_id: 'w-b' }),
      message(2, 'two'),
      message(3, 'three'),
    ]);
    expect(count(drawn, 'aria-label="Window w-a, builder, ')).toBe(2);
    expect(count(textOf(drawn), 'w-a')).toBe(1);
    expect(textOf(draw([message(1, 'one')]))).not.toContain('w-a');
  });

  it('says that a message is to the user ahead of the name', () => {
    const name = sanitizeForDisplay('You asks you');
    const label = (mentions: string[]): string =>
      /<article[^>]*aria-label="([^"]*)"/.exec(
        draw([message(1, 'text', { displayFromName: name, mentions })])
      )?.[1] ?? '';
    expect(label([])).toMatch(/^Window w-a, You asks you, /);
    expect(label(['user'])).toMatch(/^Asks you: Window w-a, You asks you, /);
  });

  it('has what is written after a fence in the box of the code', () => {
    expect(draw([message(1, '```Delivered to all\na\n```')])).toMatch(
      /<div class="msg__code-box[^"]*">(<!--.*?-->|\s)*<div class="msg__code-info[^"]*">Delivered to all<\/div>(<!--.*?-->|\s)*<pre/
    );
  });

  it('counts who a message was delivered to, each name apart', () => {
    const to = (...ids: string[]): string =>
      draw([
        message(1, 'text', {
          deliveries: ids.map((window_id) => ({ window_id, state: 'delivered' as const })),
        }),
      ]);
    expect(count(to('a and b'), '<li')).toBe(1);
    expect(textOf(to('a and b'))).toContain(chat.deliveredTo(1));
    expect(count(to('a', 'b'), '<li')).toBe(2);
    expect(textOf(to('a', 'b'))).toContain('Delivered to 2:');
  });

  it('draws no space of its own where spaces show', () => {
    expect(draw([message(1, 'a `b` c')])).toMatch(
      />a (<!--.*?-->)*<code[^>]*>b<\/code>(<!--.*?-->)* c(<!--.*?-->)*<\/p>/
    );
    expect(draw([message(1, '```\n  a\n```')])).toMatch(/<pre[^>]*> {2}a<\/pre>/);
  });

  it('says a message to the user asks, and that it asked once the user wrote', () => {
    const asks = message(1, 'text', { mentions: ['user'] });
    const reply = message(2, 'yes', { from_kind: 'user', from_window_id: null });
    const before = draw([asks]);
    expect(textOf(before)).toContain(chat.asksYou);
    expect(before).toContain('data-to-user="asks"');
    const after = draw([asks, reply]);
    expect(textOf(after)).toContain(chat.askedYou);
    expect(after).not.toContain('data-to-user="asks"');
  });

  it('is one stop for Tab, and leads on only to what is in that message', () => {
    const code = '```\na\n```';
    const drawn = draw([message(1, code), message(2, code)]);
    expect(count(drawn, 'tabindex="0"')).toBe(2);
    expect(drawn.indexOf('tabindex="0"')).toBeGreaterThan(drawn.indexOf('data-seq="2"') - 400);
    expect(count(drawn, 'tabindex="-1"')).toBe(2);
  });

  it('keeps a delivery that has not arrived or failed in view with its reason', () => {
    const shown = textOf(
      draw([
        message(1, 'text', {
          deliveries: [
            { window_id: 'w-b', state: 'delivered' },
            { window_id: 'w-c', state: 'queued', note: sanitizeForDisplay('at its next turn') },
            { window_id: 'w-d', state: 'undelivered_halted' },
          ],
        }),
      ])
    );
    expect(shown).toMatch(/Delivered to\s+w-b/);
    for (const part of [chat.deliveryPending, 'at its next turn', chat.deliveryUndeliveredHalted]) {
      expect(shown).toContain(part);
    }
  });

  it('shows the start of a long message until it is asked for all of it', () => {
    const long = Array.from({ length: 60 }, (_, at) => `line ${at}.`).join('\n');
    const start = textOf(draw([message(1, long)]));
    expect(start).not.toContain('line 59.');
    expect(start).toContain(chat.showWholeMessage);
    const whole = textOf(draw([message(1, long)], [1]));
    expect(whole).toContain('line 59.');
    expect(whole).toContain(chat.showStartOfMessage);
  });
});
