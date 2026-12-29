/**
 * What of a chat message's body is given a shape: bulleted and numbered lists,
 * `code in the text` and fenced code. Everything else stays as it was written,
 * links, images and HTML included.
 *
 * It reads a body that is already prepared for display and only cuts it into
 * parts, so nothing here can bring back what the preparation wrote out. Pure.
 */

import {
  displayTextPart,
  joinDisplayBlocks,
  sliceDisplayText,
  type DisplayBlock,
} from '../display/untrusted-text';

/** A run of text drawn in one way. */
export interface ChatRun {
  readonly kind: 'text' | 'mention' | 'code';
  /** The run's text, without the marks around code. */
  readonly text: DisplayBlock;
}

/** One entry of a list. */
export interface ChatListItem {
  /** The number as it was written (`3.` or `3)`), `null` for a bullet. */
  readonly marker: DisplayBlock | null;
  /** How deep the entry is nested, 0 at the outside. */
  readonly depth: number;
  readonly runs: readonly ChatRun[];
}

/** One part of a body, drawn below the part before it. */
export type ChatBlock =
  | { readonly kind: 'text'; readonly runs: readonly ChatRun[] }
  | { readonly kind: 'list'; readonly items: readonly ChatListItem[] }
  | {
      readonly kind: 'code';
      /** What was written after the opening fence, which is not hidden; `null` for nothing. */
      readonly info: DisplayBlock | null;
      readonly text: DisplayBlock;
    };

/** A line of the body: where it starts, where its text ends and where the next one starts. */
interface Line {
  readonly start: number;
  readonly end: number;
  readonly next: number;
}

interface Range {
  readonly kind: ChatRun['kind'];
  readonly start: number;
  readonly end: number;
}

interface OpenItem {
  readonly marker: DisplayBlock | null;
  readonly depth: number;
  /** How far in the entry's own text starts on its line. */
  readonly textIndent: number;
  readonly ranges: Range[];
}

/** The deepest nesting told apart; a deeper entry is drawn at this one. */
const MAX_DEPTH = 3;

/** Spaces that make an entry a child of the one above, or a line a part of its entry. */
const NESTING_INDENT = 2;

const LINE_BREAK = /\r\n|\n|\r/g;
const BLANK = /^\s*$/;
// The rest of an opening line may hold no backtick, or code within one line would open a block.
const FENCE = /^( *)(`{3,})([^`]*)$/;
const FENCE_END = /^ *(`{3,}) *$/;
// A `+` is left alone: in a pasted change it tells an added line from a removed one, see `inChange`.
const LIST_ITEM = /^( *)(?:[-*]|((?:0|[1-9]\d{0,8})[.)])) +(?=\S)/;
const REMOVED_LINE = /^( *)-(?: |$)/;
const ADDED_LINE = /^( *)\+(?: |$)/;
const MENTION = /@(?:"[^"\r\n]*"|[^\s`]+)/y;
const CODE_OR_MENTION = /[`@]/g;
const BACKTICKS = /`+/y;

/**
 * Cuts a prepared body into the parts to draw, in order. Every character of the
 * body is in one of them but the marks of what was given a shape, line breaks
 * between the parts and the indentation of a list or a fence.
 *
 * @param body the body, prepared for display
 */
export function formatChatBlocks(body: DisplayBlock): readonly ChatBlock[] {
  const lines = linesOf(body);
  const texts = lines.map(({ start, end }) => body.slice(start, end));
  const isChange = inChange(texts);
  const blocks: ChatBlock[] = [];
  let paragraph = null as { start: number; end: number } | null;
  let items: OpenItem[] = [];
  let indents: number[] = [];

  const endParagraph = (): void => {
    if (paragraph !== null) {
      const { start, end } = paragraph;
      blocks.push({ kind: 'text', runs: runsOf(body, inlineRanges(body, start, end)) });
      paragraph = null;
    }
  };
  const endList = (): void => {
    if (items.length > 0) {
      blocks.push({
        kind: 'list',
        items: items.map(({ marker, depth, ranges }) => ({
          marker,
          depth,
          runs: runsOf(body, ranges),
        })),
      });
    }
    items = [];
    indents = [];
  };

  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    const text = texts[index];
    if (line === undefined || text === undefined) {
      break;
    }

    const fence = FENCE.exec(text);
    const code = fence === null ? null : fencedCode(body, lines, index, fence);
    if (code !== null) {
      endParagraph();
      endList();
      blocks.push(code.block);
      index = code.last;
      continue;
    }

    const item = isChange[index] === true ? null : LIST_ITEM.exec(text);
    if (item !== null) {
      endParagraph();
      const indent = item[1]?.length ?? 0;
      const number = item[2];
      indents = nestedAt(indents, indent);
      items.push({
        marker:
          number === undefined
            ? null
            : displayTextPart(body, line.start + indent, line.start + indent + number.length),
        depth: Math.min(indents.length - 1, MAX_DEPTH),
        textIndent: item[0].length,
        ranges: inlineRanges(body, line.start + item[0].length, line.end),
      });
      continue;
    }

    if (BLANK.test(text)) {
      // A blank line ends nothing by itself: what follows decides.
      continue;
    }

    const open = items[items.length - 1];
    const indent = text.length - text.trimStart().length;
    if (open !== undefined && indent >= NESTING_INDENT) {
      const before = lines[index - 1];
      if (before !== undefined) {
        open.ranges.push({ kind: 'text', start: before.end, end: before.next });
      }
      // What is further in than the entry's own text is meant: steps, or columns.
      const own = Math.min(indent, open.textIndent);
      open.ranges.push(...inlineRanges(body, line.start + own, line.end));
      continue;
    }
    endList();
    paragraph = { start: paragraph?.start ?? line.start, end: line.end };
  }
  endParagraph();
  endList();
  return blocks;
}

function linesOf(body: string): Line[] {
  const lines: Line[] = [];
  let start = 0;
  for (const match of body.matchAll(LINE_BREAK)) {
    const next = match.index + match[0].length;
    lines.push({ start, end: match.index, next });
    start = next;
  }
  lines.push({ start, end: body.length, next: body.length });
  return lines;
}

/**
 * Which lines are the removed ones of a change pasted without a fence: a run of
 * lines that start with `- ` right before or after one that starts with `+ `, all
 * of them equally far in. A `+ ` further in is a child of the entry above it.
 */
function inChange(texts: readonly string[]): readonly boolean[] {
  const found = texts.map(() => false);
  const indentAs = (sign: RegExp, at: number): number | undefined =>
    sign.exec(texts[at] ?? '')?.[1]?.length;
  let from = 0;
  texts.forEach((_, at) => {
    const indent = indentAs(REMOVED_LINE, at);
    if (indent !== undefined && indent === indentAs(REMOVED_LINE, at + 1)) {
      return;
    }
    if (
      indent !== undefined &&
      (indent === indentAs(ADDED_LINE, from - 1) || indent === indentAs(ADDED_LINE, at + 1))
    ) {
      found.fill(true, from, at + 1);
    }
    from = at + 1;
  });
  return found;
}

/** The indents of the entries an entry at `indent` is in, its own last. */
function nestedAt(indents: readonly number[], indent: number): number[] {
  const around = indents.filter((outer) => outer <= indent);
  const parent = around[around.length - 1];
  return parent !== undefined && indent - parent < NESTING_INDENT ? around : [...around, indent];
}

/**
 * The code opened by the fence on line `at` and the index of its last line. A
 * fence that is never closed takes the rest of the message; one with nothing
 * after it is no code, so `null`.
 */
function fencedCode(
  body: DisplayBlock,
  lines: readonly Line[],
  at: number,
  [, indentation = '', marks = '', rest = '']: RegExpExecArray
): { block: ChatBlock; last: number } | null {
  const closes = (line: Line): boolean =>
    (FENCE_END.exec(body.slice(line.start, line.end))?.[1]?.length ?? 0) >= marks.length;
  const closing = lines.findIndex((line, index) => index > at && closes(line));
  const inside = lines.slice(at + 1, closing === -1 ? lines.length : closing);
  if (closing === -1 && inside.every(({ start, end }) => BLANK.test(body.slice(start, end)))) {
    return null;
  }
  const opening = lines[at];
  const info = rest.trim();
  const infoAt =
    (opening?.start ?? 0) +
    indentation.length +
    marks.length +
    rest.length -
    rest.trimStart().length;
  const parts = inside.map(({ start, end }) => {
    const own = body.slice(start, Math.min(end, start + indentation.length));
    return displayTextPart(body, start + own.length - own.trimStart().length, end);
  });
  return {
    block: {
      kind: 'code',
      info: info === '' ? null : displayTextPart(body, infoAt, infoAt + info.length),
      text: joinDisplayBlocks(parts),
    },
    last: closing === -1 ? lines.length - 1 : closing,
  };
}

/**
 * The runs of `body` from `start` to `end`. Code is closed on its own line by as
 * many backticks as opened it, else the backticks stay as they are written.
 */
function inlineRanges(body: string, start: number, end: number): Range[] {
  const ranges: Range[] = [];
  let textFrom = start;
  let at = start;
  const take = (kind: Range['kind'], from: number, to: number, next: number): void => {
    if (at > textFrom) {
      ranges.push({ kind: 'text', start: textFrom, end: at });
    }
    ranges.push({ kind, start: from, end: to });
    textFrom = next;
    at = next;
  };
  for (;;) {
    CODE_OR_MENTION.lastIndex = at;
    const found = CODE_OR_MENTION.exec(body);
    if (found === null || found.index >= end) {
      break;
    }
    at = found.index;
    if (found[0] === '@') {
      MENTION.lastIndex = at;
      const mention = MENTION.exec(body);
      const to = mention === null ? at : Math.min(at + mention[0].length, end);
      if (to > at + 1) {
        take('mention', at, to, to);
      } else {
        at += 1;
      }
      continue;
    }
    BACKTICKS.lastIndex = at;
    const marks = BACKTICKS.exec(body)?.[0].length ?? 1;
    const close = closingBackticks(body, at + marks, end, marks);
    if (close === -1) {
      at += marks;
      continue;
    }
    // One space on both sides sets off code that starts or ends with a backtick itself.
    const inner = body.slice(at + marks, close);
    const pad = inner.startsWith(' ') && inner.endsWith(' ') && inner.trim() !== '' ? 1 : 0;
    take('code', at + marks + pad, close - pad, close + marks);
  }
  if (end > textFrom) {
    ranges.push({ kind: 'text', start: textFrom, end });
  }
  return ranges;
}

/** Where a run of exactly `marks` backticks starts on the line of `from`, `-1` for nowhere. */
function closingBackticks(body: string, from: number, end: number, marks: number): number {
  const lineEnd = /[\r\n]/g;
  lineEnd.lastIndex = from;
  const limit = Math.min(lineEnd.exec(body)?.index ?? end, end);
  for (let at = body.indexOf('`', from); at !== -1 && at < limit; at = body.indexOf('`', at)) {
    BACKTICKS.lastIndex = at;
    const length = BACKTICKS.exec(body)?.[0].length ?? 1;
    if (length === marks) {
      return at;
    }
    at += length;
  }
  return -1;
}

function runsOf(body: DisplayBlock, ranges: readonly Range[]): ChatRun[] {
  return ranges.map(({ kind, start, end }) => ({
    kind,
    text: displayTextPart(body, start, end),
  }));
}

/** A body of more rows than this is shown in part at first. */
export const LONG_BODY_ROWS = 24;

/** How many rows of a long body are shown at first. */
export const PREVIEW_ROWS = 14;

/** About how many narrow letters fit in a row of the narrowest drawer. */
const ROW_LETTERS = 40;

// From the CJK radicals on, letters are about twice as wide.
const FIRST_WIDE_CODE_POINT = 0x2e80;

/**
 * The start of a body so long that it would push the other messages out of view,
 * `null` for one that is shown whole. How many rows it takes is estimated from the
 * text, so the answer does not change with the width of the drawer.
 *
 * @param body the body, prepared for display
 */
export function chatBodyPreview(body: DisplayBlock): DisplayBlock | null {
  let rows = 0;
  let cut: number | null = null;
  for (const { start, end } of linesOf(body)) {
    const line = body.slice(start, end);
    const lineRows = Math.max(1, Math.ceil(letterWidth(line) / ROW_LETTERS));
    if (cut === null && rows + lineRows > PREVIEW_ROWS) {
      const room = (PREVIEW_ROWS - rows) * ROW_LETTERS;
      cut = room === 0 ? start : start + wordEnd(line, room);
    }
    rows += lineRows;
  }
  return rows <= LONG_BODY_ROWS || cut === null ? null : sliceDisplayText(body, 0, cut);
}

function letterWidth(text: string): number {
  let width = 0;
  for (const letter of text) {
    width += (letter.codePointAt(0) ?? 0) >= FIRST_WIDE_CODE_POINT ? 2 : 1;
  }
  return width;
}

/** Where to cut `line` so that `room` letters fit: between words, unless that leaves too little. */
function wordEnd(line: string, room: number): number {
  let width = 0;
  let at = 0;
  let word = 0;
  for (const letter of line) {
    width += (letter.codePointAt(0) ?? 0) >= FIRST_WIDE_CODE_POINT ? 2 : 1;
    if (width > room) {
      return word > at / 2 ? word : at;
    }
    if (letter === ' ') {
      word = at;
    }
    at += letter.length;
  }
  return at;
}
