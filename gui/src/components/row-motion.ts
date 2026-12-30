/**
 * Lets the rows of a list slide to their new places. Where each row was is
 * read before an update and where it is after it, by the key it carries.
 */

/** The milliseconds of a CSS time such as `320ms` or `.32s`; 0 for anything else. */
export function millisecondsOf(cssTime: string): number {
  const match = /^\s*(\d*\.?\d+)(ms|s)\s*$/.exec(cssTime);
  if (match === null) {
    return 0;
  }
  return Number(match[1]) * (match[2] === 's' ? 1000 : 1);
}

/** How long a move takes and how it eases; the system's reduced motion setting makes it 0. */
export function moveTiming(): { duration: number; easing: string } {
  const root = getComputedStyle(document.documentElement);
  return {
    duration: millisecondsOf(root.getPropertyValue('--dur-move')),
    easing: root.getPropertyValue('--ease-out').trim(),
  };
}

/** Where each row of a list is, by the key it carries. */
export type RowPlaces = ReadonlyMap<string, { left: number; top: number }>;

/** Reads where the rows of `list` are; `keyOf` answers `null` for what is no row. */
export function rowPlaces(
  list: Element | undefined,
  rowSelector: string,
  keyOf: (row: HTMLElement) => string | null
): RowPlaces {
  const places = new Map<string, { left: number; top: number }>();
  for (const row of list?.querySelectorAll<HTMLElement>(rowSelector) ?? []) {
    const key = keyOf(row);
    if (key !== null) {
      const { left, top } = row.getBoundingClientRect();
      places.set(key, { left, top });
    }
  }
  return places;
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
  before: RowPlaces
): void {
  const { duration, easing } = moveTiming();
  for (const row of list?.querySelectorAll<HTMLElement>(rowSelector) ?? []) {
    const key = keyOf(row);
    const from = key === null ? undefined : before.get(key);
    if (from === undefined) {
      continue;
    }
    /** How far the row is from where it was. */
    const offset = (): { x: number; y: number } => {
      const { left, top } = row.getBoundingClientRect();
      return { x: from.left - left, y: from.top - top };
    };
    const shown = offset();
    if (shown.x === 0 && shown.y === 0) {
      continue;
    }
    slides.get(row)?.cancel();
    const { x, y } = offset();
    if (duration > 0 && (x !== 0 || y !== 0)) {
      slides.set(
        row,
        row.animate([{ transform: `translate(${x}px, ${y}px)` }, { transform: 'none' }], {
          duration,
          easing,
        })
      );
    }
  }
}

/** Ends the slides that run in `list`: each row is in its new place at once. */
export function endSlides(list: Element | undefined, rowSelector: string): void {
  for (const row of list?.querySelectorAll(rowSelector) ?? []) {
    slides.get(row)?.finish();
  }
}
