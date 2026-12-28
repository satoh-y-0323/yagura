/**
 * Lets the rows of a list slide to their new places. Where each row was is
 * read before an update and where it is after it, so it also works for a row
 * that is drawn anew in another part of the list.
 */

/** The milliseconds of a CSS time such as `320ms` or `.32s`; 0 for anything else. */
export function millisecondsOf(cssTime: string): number {
  const match = /^\s*(\d*\.?\d+)(ms|s)\s*$/.exec(cssTime);
  if (match === null) {
    return 0;
  }
  return Number(match[1]) * (match[2] === 's' ? 1000 : 1);
}

/** The top edge of each row of a list, by the key it carries. */
export type RowTops = ReadonlyMap<string, number>;

/** Reads where the rows of `list` are; `keyOf` answers `null` for what is no row. */
export function rowTops(
  list: Element | undefined,
  rowSelector: string,
  keyOf: (row: HTMLElement) => string | null
): RowTops {
  const tops = new Map<string, number>();
  for (const row of list?.querySelectorAll<HTMLElement>(rowSelector) ?? []) {
    const key = keyOf(row);
    if (key !== null) {
      tops.set(key, row.getBoundingClientRect().top);
    }
  }
  return tops;
}

/** The slides {@link slideRows} started, by row, so that a new one takes over from the last. */
const slides = new WeakMap<Element, Animation>();

/**
 * Starts a slide for each row of `list` that is not where `before` had it. The
 * time is `--dur-move`, which the system's reduced motion setting brings to
 * nothing: then the rows are in their new places at once.
 */
export function slideRows(
  list: Element | undefined,
  rowSelector: string,
  keyOf: (row: HTMLElement) => string | null,
  before: RowTops
): void {
  const root = getComputedStyle(document.documentElement);
  const duration = millisecondsOf(root.getPropertyValue('--dur-move'));
  const easing = root.getPropertyValue('--ease-out').trim();
  for (const row of list?.querySelectorAll<HTMLElement>(rowSelector) ?? []) {
    const key = keyOf(row);
    const from = key === null ? undefined : before.get(key);
    if (from === undefined || row.getBoundingClientRect().top === from) {
      continue;
    }
    slides.get(row)?.cancel();
    const distance = from - row.getBoundingClientRect().top;
    if (duration > 0 && distance !== 0) {
      slides.set(
        row,
        row.animate([{ transform: `translateY(${distance}px)` }, { transform: 'none' }], {
          duration,
          easing,
        })
      );
    }
  }
}
