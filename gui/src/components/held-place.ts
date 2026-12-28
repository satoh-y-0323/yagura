/**
 * Where the user is in a list of rows that scrolls: which row is at the top of
 * the view and how far from it, so that the same row can be put back there after
 * rows came, went or changed their height. The list turns the browser's own
 * scroll anchoring off, as not every web view has it.
 */

/** Marks a row of the list and holds its sequence number, which grows from row to row. */
const ROW_SELECTOR = '[data-seq]';

/** Moves less than this many pixels are rounding. */
const ROUNDING_PX = 1;

/** A row and where its top is, in CSS pixels below the top of the view (above it when negative). */
export interface HeldPlace {
  readonly seq: number;
  readonly top: number;
}

function rowsOf(list: HTMLElement): HTMLElement[] {
  return Array.from(list.querySelectorAll<HTMLElement>(ROW_SELECTOR));
}

/** The sequence number of a row of the list. */
export function seqOf(row: HTMLElement): number {
  return Number(row.dataset['seq']);
}

/** The row `target` is in, `null` outside every row. */
export function rowAround(target: EventTarget | null): HTMLElement | null {
  return target instanceof Element ? target.closest<HTMLElement>(ROW_SELECTOR) : null;
}

/**
 * The index of the first of `count` things in order for which `holds` is true, given
 * that it is true for every one after that; `count` when it is for none.
 */
export function firstWhere(count: number, holds: (index: number) => boolean): number {
  let from = 0;
  let to = count;
  while (from < to) {
    const middle = Math.floor((from + to) / 2);
    if (holds(middle)) {
      to = middle;
    } else {
      from = middle + 1;
    }
  }
  return from;
}

function firstInView(list: HTMLElement, rows: readonly HTMLElement[]): number {
  const { top } = list.getBoundingClientRect();
  return firstWhere(
    rows.length,
    (index) => (rows[index]?.getBoundingClientRect().bottom ?? 0) > top + ROUNDING_PX
  );
}

/** The place the user is at in `list`, `null` while it has no row in view. */
export function heldPlaceIn(list: HTMLElement): HeldPlace | null {
  const rows = rowsOf(list);
  const row = rows[firstInView(list, rows)];
  return row === undefined
    ? null
    : {
        seq: seqOf(row),
        top: row.getBoundingClientRect().top - list.getBoundingClientRect().top,
      };
}

/**
 * Scrolls `list` so that `place` is where it was. When its row is gone, the one
 * that came after it starts the view.
 */
export function restorePlace(list: HTMLElement, place: HeldPlace): void {
  const rows = rowsOf(list);
  const row = rows[firstWhere(rows.length, (index) => seqAt(rows, index) >= place.seq)];
  if (row === undefined) {
    return;
  }
  const wanted = seqOf(row) === place.seq ? place.top : 0;
  const top = row.getBoundingClientRect().top - list.getBoundingClientRect().top;
  if (Math.abs(top - wanted) >= ROUNDING_PX) {
    list.scrollTop += top - wanted;
  }
}

function seqAt(rows: readonly HTMLElement[], index: number): number {
  const row = rows[index];
  return row === undefined ? Number.POSITIVE_INFINITY : seqOf(row);
}

/** The keys that go from row to row. */
export type RowKey = 'ArrowUp' | 'ArrowDown' | 'Home' | 'End';

/** Whether `key` goes from row to row. */
export function isRowKey(key: string): key is RowKey {
  return key === 'ArrowUp' || key === 'ArrowDown' || key === 'Home' || key === 'End';
}

/**
 * Moves the focus from `row` to the row `key` leads to and scrolls it into view. A
 * row that goes on beyond the view is scrolled through first, so that a long one
 * can be read to its end. From a row that was scrolled out of view it goes on from
 * the rows in view.
 */
export function goToRow(list: HTMLElement, row: HTMLElement, key: RowKey): void {
  const rows = rowsOf(list);
  const view = list.getBoundingClientRect();
  const box = row.getBoundingClientRect();
  const isInView = box.bottom > view.top && box.top < view.bottom;
  const down = key === 'ArrowDown';
  if (key === 'Home' || key === 'End') {
    focusRow(list, rows[key === 'Home' ? 0 : rows.length - 1], key === 'Home');
    return;
  }
  if (!isInView) {
    focusRow(list, rows[firstInView(list, rows)], down);
    return;
  }
  const beyond = down ? box.bottom - view.bottom : view.top - box.top;
  if (beyond > ROUNDING_PX) {
    const step = Math.min(beyond + scrollPadding(list), list.clientHeight / 2);
    list.scrollTop += down ? step : -step;
    return;
  }
  focusRow(list, rows[rows.indexOf(row) + (down ? 1 : -1)], down);
}

function scrollPadding(list: HTMLElement): number {
  return Number.parseFloat(getComputedStyle(list).scrollPaddingBlockEnd) || 0;
}

/** Focuses `row`; one taller than the view is shown from the side it is come to from. */
function focusRow(list: HTMLElement, row: HTMLElement | undefined, fromAbove: boolean): void {
  if (row === undefined) {
    return;
  }
  row.focus({ preventScroll: true });
  const isTall = row.offsetHeight > list.clientHeight;
  row.scrollIntoView({ block: isTall ? (fromAbove ? 'start' : 'end') : 'nearest' });
}

/** Svelte action: calls `onResize` each time the size of `node` changes, before it is painted. */
export function watchSize(node: HTMLElement, onResize: () => void): { destroy: () => void } {
  const observer = new ResizeObserver(onResize);
  observer.observe(node);
  return { destroy: () => observer.disconnect() };
}
