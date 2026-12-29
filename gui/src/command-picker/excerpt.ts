/**
 * Which parts of a text a one-line row draws while it is searched: a row cuts a
 * long text at its end, so a match further on is brought to the front.
 */
import { displayGraphemes } from '../chat/middle-ellipsis';
import { letterWidth } from '../display/text-width';
import type { MarkSpan } from './picker-model';

/** What is drawn beside a match where the text is cut, to tell what it is part of; in narrow letters. */
const BESIDE = 6;

/** A place the text may be cut at. */
interface Edge {
  /** In code points. */
  at: number;
  /** How wide the text before it is, in narrow letters. */
  width: number;
}

/**
 * The parts of `text` to draw, in order and in code points. Something is left
 * out before each part that does not start where the last one ended. The last
 * part runs to the end of the text: only the row knows how much of it fits.
 *
 * @param text a text prepared for display; what it writes out (`\u{200B}`) is never cut inside
 * @param marks its marked parts, in order and apart from each other
 * @param room how many narrow letters are sure to be in view; a match that ends within them,
 * counted from the first letter drawn, stays where it is
 */
export function excerptOf(text: string, marks: readonly MarkSpan[], room: number): MarkSpan[] {
  const edges = edgesOf(text);
  const first: Edge = { at: 0, width: 0 };
  const last = edges[edges.length - 1] ?? first;
  const edgeFrom = (point: number): Edge => edges.find((edge) => edge.at >= point) ?? last;
  const parts: MarkSpan[] = [];
  let start = first;
  /** How wide the parts that are done are. */
  let drawn = 0;
  /** Where the part being drawn may start without losing a match. */
  let latestStart = first;
  let lastEnd: Edge | null = null;
  for (const mark of marks) {
    const markStart = edgeFrom(mark.start);
    const markEnd = edgeFrom(mark.end);
    const from = edges.filter((edge) => edge.width <= markStart.width - BESIDE).pop() ?? first;
    const cutFrom = lastEnd === null ? null : lastEnd.width + BESIDE;
    const cutAt =
      cutFrom === null ? first : (edges.find((edge) => edge.width >= cutFrom) ?? markStart);
    const isApart = from.at > cutAt.at;
    if (drawn + markEnd.width - start.width > room) {
      if (isApart && lastEnd !== null) {
        parts.push({ start: start.at, end: cutAt.at });
        drawn += cutAt.width - start.width;
      }
      start = isApart ? from : latestStart;
    }
    if (lastEnd === null || start === from) {
      latestStart = from;
    }
    lastEnd = markEnd;
  }
  return [...parts, { start: start.at, end: last.at }];
}

/** Where a text may be cut, its start and its end included. */
function edgesOf(text: string): Edge[] {
  let edge: Edge = { at: 0, width: 0 };
  const edges = [edge];
  for (const grapheme of displayGraphemes(text)) {
    edge = {
      at: edge.at + Array.from(grapheme).length,
      width: edge.width + letterWidth(grapheme),
    };
    edges.push(edge);
  }
  return edges;
}
