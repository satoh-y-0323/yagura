/**
 * The height the card that asks for permission needs, by what is drawn: all that says who asks
 * whom for what, its buttons, and the start of what would be sent.
 */
import type { ActionReturn } from 'svelte/action';

import type { CardNeeds, CardWidths } from '../session/approval-card-place';

/** How many lines of what would be sent are in view at once; all of them when it has fewer. */
const TEXT_LINES = 4;

/** The heights drawn with nothing cut short, in pixels. */
export interface CardMeasure {
  /** The card, without the mark that tells of more text. */
  card: number;
  /** What would be sent, 0 for nothing. */
  text: number;
  /** One line of it. */
  line: number;
  /** The mark that tells of more. */
  more: number;
}

export function cardNeed({ card, text, line, more }: CardMeasure): number {
  const inView = TEXT_LINES * line;
  return Math.ceil(text > inView ? card - text + inView + more : card);
}

/** Lays `card` out in full for a moment, before anything is painted, and puts it back. */
function measure(card: HTMLElement, widths: CardWidths): CardNeeds {
  const text = card.querySelector<HTMLElement>('[data-approval-text]');
  const more = card.querySelector<HTMLElement>('[data-approval-more]');
  // Only shown for want of room, so it asks for none.
  const noRoom = card.querySelector<HTMLElement>('[data-approval-no-room]');
  const { width, maxHeight } = card.style;
  const wasHidden = more?.hidden;
  const scrolled = [card, ...card.querySelectorAll('[data-approval-scrolls]')].map(
    (part) => [part, part.scrollTop] as const
  );

  const heightWith = (isMoreDrawn: boolean): number => {
    if (more !== null) {
      more.hidden = !isMoreDrawn;
    }
    return card.getBoundingClientRect().height;
  };
  const needAt = (at: number): number => {
    card.style.width = `${at}px`;
    const height = heightWith(false);
    return cardNeed({
      card: height,
      text: text?.getBoundingClientRect().height ?? 0,
      line: text === null ? 0 : Number.parseFloat(getComputedStyle(text).lineHeight),
      more: heightWith(true) - height,
    });
  };

  card.style.maxHeight = 'none';
  if (noRoom !== null) {
    noRoom.hidden = true;
  }
  const needs = { narrow: needAt(widths.narrow), wide: needAt(widths.wide) };

  card.style.width = width;
  card.style.maxHeight = maxHeight;
  if (noRoom !== null) {
    noRoom.hidden = false;
  }
  if (more !== null && wasHidden !== undefined) {
    more.hidden = wasHidden;
  }
  for (const [part, top] of scrolled) {
    part.scrollTop = top;
  }
  return needs;
}

export interface NeedReport {
  widths: CardWidths;
  onNeeds: (needs: CardNeeds) => void;
}

/**
 * Svelte action: tells `onNeeds` how high the card `node` has to be, at once and each time that
 * changes; `null` for what is no card, which is not measured.
 */
export function reportsNeeds(
  node: HTMLElement,
  options: NeedReport | null
): ActionReturn<NeedReport | null> {
  if (options === null) {
    return {};
  }
  let { widths, onNeeds } = options;
  let last: CardNeeds | null = null;

  const look = (): void => {
    const needs = measure(node, widths);
    if (needs.narrow !== last?.narrow || needs.wide !== last.wide) {
      last = needs;
      onNeeds(needs);
    }
  };

  look();
  const observer = new ResizeObserver(look);
  for (const part of [node, ...node.children]) {
    observer.observe(part);
  }
  return {
    update: (next) => {
      if (next === null) {
        return;
      }
      const isResized = next.widths.narrow !== widths.narrow || next.widths.wide !== widths.wide;
      ({ widths, onNeeds } = next);
      if (isResized) {
        look();
      }
    },
    destroy: () => {
      observer.disconnect();
    },
  };
}
