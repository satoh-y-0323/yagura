import { describe, expect, it } from 'vitest';

import { formatChatBody } from '../display/untrusted-text';
import {
  chatBodyPreview,
  formatChatBlocks,
  LONG_BODY_ROWS,
  PREVIEW_ROWS,
  type ChatBlock,
  type ChatRun,
} from './message-format';

const blocksOf = (body: string): readonly ChatBlock[] => formatChatBlocks(formatChatBody(body));

/** Runs as one string: `<code>` and `{mention}` set off from the text. */
const line = (runs: readonly ChatRun[]): string =>
  runs
    .map(({ kind, text }) =>
      kind === 'code' ? `<${text}>` : kind === 'mention' ? `{${text}}` : text
    )
    .join('');

/** Blocks as short lines: `p:` text, `-` or a number an entry, one `>` for each level, `code:`. */
function sketch(body: string): string[] {
  return blocksOf(body).flatMap((block) => {
    switch (block.kind) {
      case 'text':
        return [`p:${line(block.runs)}`];
      case 'list':
        return block.items.map(
          ({ marker, depth, runs }) => `${'>'.repeat(depth)}${marker ?? '-'} ${line(runs)}`
        );
      case 'code':
        return [`code${block.info === null ? '' : `(${block.info})`}:${block.text}`];
    }
  });
}

describe('text', () => {
  it.each([
    ['one line'],
    ['several\nlines\n\nand a gap'],
    ['# no heading, **no bold**, _none_, ~~none~~, > none, | none |'],
    ['[a link](https://example.com) https://example.com <https://example.com>'],
    ['![a picture](https://example.com/a.png) <b onclick="x()">html</b> &amp;'],
    ['+ an added line\n-5 degrees\n*no* item\n1.no item\n01. no item\n1234567890. none\n---'],
    ['an `open code and a `` pair'],
    ['`code over\nlines`'],
  ])('leaves %j as it was written', (body) => {
    expect(sketch(body)).toEqual([`p:${body}`]);
  });

  it('sets mentions apart, bare or quoted, including one at the end', () => {
    expect(sketch('hi @builder, and @"qa lead" please @reviewer')).toEqual([
      'p:hi {@builder,} and {@"qa lead"} please {@reviewer}',
    ]);
    expect(sketch('@ alone, @"open')).toEqual(['p:@ alone, {@"open}']);
  });
});

describe('code in the text', () => {
  it.each([
    ['run `npm test` now', 'run <npm test> now'],
    ['``a ` b``', '<a ` b>'],
    ['`` `a` ``', '<`a`>'],
    ['` a`', '< a>'],
    ['`  `', '<  >'],
    ['`one``two`', '<one``two>'],
    ['ask @bob`x`', 'ask {@bob}<x>'],
    ['`@bob <b>`', '<@bob <b>>'],
  ])('reads %j as %j', (body, expected) => {
    expect(sketch(body)).toEqual([`p:${expected}`]);
  });
});

describe('lists', () => {
  it('has entries with the text around them, numbers as written', () => {
    expect(sketch('Two things:\n- one `x`\n* two\n\n3. three\n3) four\nDone.')).toEqual([
      'p:Two things:',
      '- one <x>',
      '- two',
      '3. three',
      '3) four',
      'p:Done.',
    ]);
  });

  it('nests by the indentation, as deep as it can be told apart', () => {
    expect(sketch('- a\n  - b\n   - b2\n    1. c\n      - d\n        - e\n- f')).toEqual([
      '- a',
      '>- b',
      '>- b2',
      '>>1. c',
      '>>>- d',
      '>>>- e',
      '- f',
    ]);
  });

  it('takes an indented line into the entry above it, and nothing else', () => {
    expect(sketch('- a\n  goes on\n\n  and on\nnot this')).toEqual([
      '- a\ngoes on\nand on',
      'p:not this',
    ]);
  });

  it('takes no more off such a line than the text of its entry is in', () => {
    expect(sketch('1. a\n     x = 1\n       y\n   z\n  w')).toEqual(['1. a\n  x = 1\n    y\nz\nw']);
    expect(sketch('- a\n  - b\n      c')).toEqual(['- a', '>- b\n  c']);
  });

  it.each([
    ['- old\n+ new'],
    ['+ new\n- old\n- older'],
    ['- one\n-\n- two\n+\n+ three'],
    ['  - old\n  + new'],
  ])('is none in %j, a pasted change', (body) => {
    expect(sketch(body)).toEqual([`p:${body}`]);
  });

  it('is one where a line with `+` is further in, or less, than the entry beside it', () => {
    expect(sketch('- parent\n  + child')).toEqual(['- parent\n+ child']);
    expect(sketch('- a\n  - b\n+ c')).toEqual(['- a', '>- b', 'p:+ c']);
    expect(sketch('- a\n  - old\n  + new\n- b')).toEqual(['- a\n- old\n+ new', '- b']);
  });

  it('is one where the added line is not next to it, and beside a change', () => {
    expect(sketch('- a\n- b\n\n+ c')).toEqual(['- a', '- b', 'p:+ c']);
    expect(sketch('* a\n- old\n+ new')).toEqual(['- a', 'p:- old\n+ new']);
    expect(sketch('1. do\n   - old\n   + new')).toEqual(['1. do\n- old\n+ new']);
  });

  it('is read the same with the line breaks of Windows', () => {
    expect(sketch('a\r\n- b\r\n```\r\nc\r\n```')).toEqual(['p:a', '- b', 'code:c']);
  });
});

describe('fenced code', () => {
  it('keeps the code as it is and shows what was written after the fence', () => {
    expect(sketch('See\n```ts title\n- no item\n\n  `no code` @nobody\n```\nthen')).toEqual([
      'p:See',
      'code(ts title):- no item\n\n  `no code` @nobody',
      'p:then',
    ]);
  });

  it('ends at a fence at least as long as the one that opened it', () => {
    expect(sketch('````\n```\na\n```\n`````\nb')).toEqual(['code:```\na\n```', 'p:b']);
  });

  it('takes the indentation of its fence off its lines, and no more', () => {
    expect(sketch('1. do\n   ```\n   a\n     b\n c\n   ```\n2. then')).toEqual([
      '1. do',
      'code:a\n  b\nc',
      '2. then',
    ]);
  });

  it('takes the rest of the message when it is never closed', () => {
    expect(sketch('a\n```\nb\n- c')).toEqual(['p:a', 'code:b\n- c']);
  });

  it('is text when nothing comes after it, or when it is opened and closed on one line', () => {
    expect(sketch('a\n```\n')).toEqual(['p:a\n```']);
    expect(sketch('```a```')).toEqual(['p:<a>']);
  });
});

describe('what the preparation wrote out', () => {
  it('stays written out in every shape', () => {
    expect(sketch('- a\u202Eb\n`c\u200Bd`\n```e\u2066\nf\u202E\n```')).toEqual([
      '- a\\u{202E}b',
      'p:<c\\u{200B}d>',
      'code(e\\u{2066}):f\\u{202E}',
    ]);
  });

  it('writes out a mark that lost what it was drawn onto, in every shape', () => {
    expect(sketch('- \u0301a')).toEqual(['- \\u{0301}a']);
    expect(sketch('- a\n  \u0301b')).toEqual(['- a\n\\u{0301}b']);
    expect(sketch('x `\u0301\u20DDa`\u0301')).toEqual(['p:x <\\u{0301}\\u{20DD}a>\\u{0301}']);
    expect(sketch('``` \u0301e\n \u0301f\n```')).toEqual(['code(\\u{0301}e): \u0301f']);
    expect(sketch('  ```\n  \u0301f\n  ```')).toEqual(['code:\\u{0301}f']);
    expect(sketch('e\u0301 `e\u0301`')).toEqual(['p:e\u0301 <e\u0301>']);
  });

  it('makes no marks: a hidden character before one keeps it text', () => {
    expect(sketch('\u200B- a\n\u200B```\nb')).toEqual(['p:\\u{200B}- a\n\\u{200B}```\nb']);
  });
});

describe('the start of a long message', () => {
  const previewOf = (body: string): string | null => chatBodyPreview(formatChatBody(body));
  const numbered = (count: number): string =>
    Array.from({ length: count }, (_, at) => `row ${at + 1}`).join('\n');

  it('is not needed up to the longest that is shown whole', () => {
    expect(previewOf('short')).toBeNull();
    expect(previewOf(numbered(LONG_BODY_ROWS))).toBeNull();
    expect(previewOf('word '.repeat(LONG_BODY_ROWS * 8))).toBeNull();
  });

  it('is as many lines as fit', () => {
    expect(previewOf(numbered(LONG_BODY_ROWS + 1))?.trimEnd()).toBe(numbered(PREVIEW_ROWS));
  });

  it('is cut between words in one long line, and anywhere in one without', () => {
    const cut = previewOf('word '.repeat(400));
    expect(cut).toMatch(/^(word )+word$/);
    expect(cut?.length).toBeLessThanOrEqual(PREVIEW_ROWS * 40);
    expect(previewOf('x'.repeat(2000))).toBe('x'.repeat(PREVIEW_ROWS * 40));
    expect(previewOf(`a ${'x'.repeat(2000)}`)?.length).toBe(PREVIEW_ROWS * 40);
  });

  it('counts wide letters twice and cuts no written-out character in half', () => {
    expect(previewOf('\u6f22'.repeat(LONG_BODY_ROWS * 20))).toBeNull();
    expect(previewOf('\u6f22'.repeat(LONG_BODY_ROWS * 20 + 1))?.length).toBe(PREVIEW_ROWS * 20);
    expect(previewOf('\u202E'.repeat(400))).toMatch(/^(\\u\{202E\})+$/);
  });

  it('leaves code that is cut in the preview code', () => {
    const start = chatBodyPreview(formatChatBody(`\`\`\`\n${numbered(60)}\n\`\`\`\nend`));
    expect(start === null ? [] : formatChatBlocks(start).map(({ kind }) => kind)).toEqual(['code']);
  });
});
