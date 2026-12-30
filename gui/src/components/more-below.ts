/** Whether a part that scrolls has more below what is in view, for where no scrollbar tells. */
import type { ActionReturn } from 'svelte/action';

/** `none` when all of it is in view, `end` when it is scrolled to the end. */
export type MoreBelow = 'none' | 'more' | 'end';

/** Heights are rounded, so a pixel left is none. */
const ROUNDING_PX = 1;

export function moreBelow(
  part: Pick<Element, 'scrollTop' | 'clientHeight' | 'scrollHeight'>
): MoreBelow {
  const hidden = part.scrollHeight - part.clientHeight;
  if (hidden <= ROUNDING_PX) {
    return 'none';
  }
  return hidden - part.scrollTop > ROUNDING_PX ? 'more' : 'end';
}

/** Svelte action: tells `onChange` what is below the view of `node`, at once and as it changes. */
export function tellsMoreBelow(
  node: HTMLElement,
  onChange: (more: MoreBelow) => void
): ActionReturn<(more: MoreBelow) => void> {
  let report = onChange;
  let last: MoreBelow | null = null;
  const look = (): void => {
    const more = moreBelow(node);
    if (more !== last) {
      last = more;
      report(more);
    }
  };
  look();
  const observer = new ResizeObserver(look);
  for (const part of [node, ...node.children]) {
    observer.observe(part);
  }
  node.addEventListener('scroll', look);
  // What opens over the rest changes no size; the event does not bubble.
  node.addEventListener('toggle', look, true);
  return {
    update: (next) => {
      report = next;
    },
    destroy: () => {
      observer.disconnect();
      node.removeEventListener('scroll', look);
      node.removeEventListener('toggle', look, true);
    },
  };
}
