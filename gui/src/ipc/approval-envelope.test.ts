import { describe, expect, it } from 'vitest';

import { readApprovalPassages } from './approval-envelope';

const FROM = '"from":{"window_id":"A","name":"n","cwd":"c"}';
const chat = (body: string, more = '', mentions = '[]', broadcast = false): string =>
  `[yagura chat] {"from":{"window_id":"A","name":"n"},"room_id":"r","mentions":${mentions},` +
  `"broadcast":${broadcast},"body":${JSON.stringify(body)},` +
  `"reply":{"tool":"send_chat","room_id":"r"}${more}}`;
const handoff = (more = ''): string =>
  `[yagura handoff] {"id":"h1",${FROM},"reference":"docs/a.md","note":"look"${more},` +
  `"reply":{"tool":"send_handoff","window_id":"A"}}`;

describe('readApprovalPassages', () => {
  const body = 'Done.\n\n- "one"\n- \\n two';

  it.each([
    ['["Bob","the api"]', 'Bob\nthe api'],
    ['[]', ''],
  ])('reads whom a post is handed to (%s), then the message as it was written', (names, text) => {
    expect(readApprovalPassages('send_chat', chat(body, '', names))).toEqual([
      { kind: 'mentions', text },
      { kind: 'message', text: body },
    ]);
  });

  it('reads the message of a post to everyone', () => {
    expect(readApprovalPassages('broadcast_chat', chat(body, '', '[]', true))).toEqual([
      { kind: 'message', text: body },
    ]);
  });

  it('reads a handoff, with the lines that name what it opens and its attachment', () => {
    expect(readApprovalPassages('send_handoff', handoff())).toEqual([
      { kind: 'reference', text: 'docs/a.md' },
      { kind: 'base', text: 'c' },
      { kind: 'note', text: 'look' },
    ]);
    const opening = `profile: codex-cli\ncwd: /w\n${handoff(',"attachment_id":"a1"')}`;
    expect(readApprovalPassages('send_handoff', opening)).toEqual([
      { kind: 'opens', text: 'profile: codex-cli\ncwd: /w' },
      { kind: 'reference', text: 'docs/a.md' },
      { kind: 'base', text: 'c' },
      { kind: 'note', text: 'look' },
      { kind: 'attachment', text: 'a1' },
    ]);
  });

  it('reads what comes from outside a window', () => {
    const text = '[yagura handoff] {"from":"external","reference":"/a","note":"b"}';
    expect(readApprovalPassages('send_handoff', text)).toEqual([
      { kind: 'reference', text: '/a' },
      { kind: 'note', text: 'b' },
    ]);
  });

  it.each([
    ['a text that is no envelope', 'send_chat', 'hello'],
    ['the envelope of another tool', 'send_handoff', chat('a')],
    ['a line after the envelope', 'send_handoff', `${handoff()}\nand more`],
    ['a key that is not known', 'send_chat', chat('a', ',"also":"rm"')],
    ['a key inside that is not known', 'send_chat', chat('a').replace('"name"', '"title"')],
    ['a key that comes twice', 'send_chat', chat('a', ',"body":"b"')],
    ['what is written in another way', 'send_chat', chat('a').replace('"a"', '"\\u0061"')],
    ['a part that is no text', 'send_handoff', handoff().replace('"look"', '7')],
    ['a name that is no text', 'send_chat', chat('a', '', '[{"x":"y"}]')],
    ['a name of two lines', 'send_chat', chat('a', '', '["b\\nc"]')],
    ['names that are no list', 'send_chat', chat('a', '', '"b"')],
    ['a post to everyone of the tool for some', 'send_chat', chat('a', '', '[]', true)],
    ['a post to some of the tool for everyone', 'broadcast_chat', chat('a')],
    ['names in a post to everyone', 'broadcast_chat', chat('a', '', '["b"]', true)],
    ['a folder that is no text', 'send_handoff', handoff().replace('"c"', '["c"]')],
    ['a folder that is empty', 'send_handoff', handoff().replace('"c"', '""')],
    ['a window with no folder', 'send_handoff', handoff().replace(',"cwd":"c"', '')],
    ['an ID that is no text', 'send_handoff', handoff().replace('"h1"', '{"x":1}')],
    ['a tool whose text is no envelope', 'send_message', chat('a')],
  ])('leaves %s as it is', (_, tool, text) => {
    expect(readApprovalPassages(tool, text)).toBeNull();
  });
});
