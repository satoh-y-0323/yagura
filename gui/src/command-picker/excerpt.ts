/**
 * Which parts of a text a one-line row draws while it is searched: a row cuts a
 * long text at its end, so a match further on is brought to the front.
 */
import { displayGraphemes } from '../chat/middle-ellipsis';
import type { MarkSpan } from './picker-model';

/** The code points drawn beside a match where the text is cut, to tell what it is part of. */
const BESIDE = 6;

/** A match that ends within this many code points of the last one is drawn where it is. */
const NEAR = 20;

/**
 * The parts of `text` to draw, in order and in code points. Something is left
 * out before each part that does not start where the last one ended. The last
 * part runs to the end of the text: only the row knows how much of it fits.
 *
 * @param text a text prepared for display; what it writes out (`\u{200B}`) is never cut inside
 * @param marks its marked parts, in order and apart from each other
 */
export function excerptOf(text: string, marks: readonly MarkSpan[]): MarkSpan[] {
  const edges = edgesOf(text);
  const parts: MarkSpan[] = [];
  let start = 0;
  let lastEnd: number | null = null;
  for (const mark of marks) {
    const from = edges.filter((edge) => edge <= mark.start - BESIDE).pop() ?? 0;
    const cutAt =
      lastEnd === null ? 0 : (edges.find((edge) => edge >= (lastEnd ?? 0) + BESIDE) ?? mark.start);
    if (mark.end > (lastEnd ?? 0) + NEAR && from > cutAt) {
      if (lastEnd !== null) {
        parts.push({ start, end: cutAt });
      }
      start = from;
    }
    lastEnd = mark.end;
  }
  return [...parts, { start, end: edges[edges.length - 1] ?? 0 }];
}

/** Where a text may be cut, its start and its end included. */
function edgesOf(text: string): number[] {
  const edges = [0];
  let at = 0;
  for (const grapheme of displayGraphemes(text)) {
    at += Array.from(grapheme).length;
    edges.push(at);
  }
  return edges;
}
