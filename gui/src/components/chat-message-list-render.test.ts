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
    expect(count(drawn, 'aria-label="builder, ')).toBe(3);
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
    expect(shown).toContain(chat.deliveredTo([sanitizeForDisplay('w-b')]));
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
