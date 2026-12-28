/**
 * The guard of the buttons that answer a request, on the page: it looks where they are drawn in
 * every frame until they have settled, and again when something about them changes.
 */
import type { ActionReturn } from 'svelte/action';

import {
  acceptsPress,
  isSettled,
  stepAnswerGuard,
  UNSEEN,
  type AnswerGuard,
} from '../session/answer-guard';

export interface ButtonGuard {
  /** Svelte action for the row of buttons; `seenAs` as in `ApprovalDisplay`. */
  watch: (node: HTMLElement, seenAs: string | null) => ActionReturn<string | null>;
  /** Looks whether the buttons have moved, which starts the guard over. */
  look: () => void;
  /** Whether the press `event` answers. */
  accepts: (event: Event) => boolean;
}

/**
 * Where `node` is on the page as laid out: scrolling the page, or a part of it that holds the
 * node, brings nothing else under the pointer.
 */
function placeOf(node: HTMLElement): string {
  const page = document.documentElement.getBoundingClientRect();
  const { left, top, width, height } = node.getBoundingClientRect();
  let [x, y] = [left - page.left, top - page.top];
  for (
    let around = node.parentElement;
    around !== null && around !== document.documentElement;
    around = around.parentElement
  ) {
    x += around.scrollLeft;
    y += around.scrollTop;
  }
  return [x, y, width, height].map(Math.round).join();
}

export function createButtonGuard(): ButtonGuard {
  let guard: AnswerGuard = UNSEEN;
  let row: HTMLElement | null = null;
  let isSeen = false;
  let frame: number | null = null;

  const onFrame = (): void => {
    frame = null;
    if (row === null) {
      return;
    }
    guard = stepAnswerGuard(guard, placeOf(row), performance.now());
    if (isSettled(guard)) {
      // What drives the page from outside waits for this.
      row.toggleAttribute('data-takes-answer', true);
    } else {
      frame = requestAnimationFrame(onFrame);
    }
  };

  const stop = (): void => {
    guard = UNSEEN;
    row?.removeAttribute('data-takes-answer');
    if (frame !== null) {
      cancelAnimationFrame(frame);
      frame = null;
    }
  };

  const startOver = (): void => {
    stop();
    if (isSeen) {
      frame = requestAnimationFrame(onFrame);
    }
  };

  const look = (): void => {
    if (row !== null && isSettled(guard) && guard.where !== placeOf(row)) {
      startOver();
    }
  };

  return {
    watch: (node, seenAs) => {
      row = node;
      let last = seenAs;
      isSeen = seenAs !== null;
      startOver();
      const observer = new ResizeObserver(look);
      for (const part of [node, node.closest('[data-approval]')]) {
        if (part !== null) {
          observer.observe(part);
        }
      }
      return {
        update: (next) => {
          if (next !== last) {
            last = next;
            isSeen = next !== null;
            startOver();
          }
        },
        destroy: () => {
          observer.disconnect();
          stop();
          row = null;
        },
      };
    },
    look,
    accepts: (event) => {
      look();
      return acceptsPress(guard, event.timeStamp, performance.now());
    },
  };
}
