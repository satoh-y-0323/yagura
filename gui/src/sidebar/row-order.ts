/**
 * Ordering arithmetic for the Navigator's window rows: where a dragged row
 * lands, where the Move up / Move down items put a window, and where the row
 * keys go. The rows own no ordering logic: they hand over ids and pointer
 * coordinates and read back an order, a drop slot or an id. Keeping that here,
 * free of DOM and store access, is what makes it testable in the `node` test
 * environment.
 */
/** Pointer travel, in pixels, that separates a row click from a row drag. */
export const ROW_DRAG_THRESHOLD_PX = 5;

/** Where one rendered row is, in the same coordinate space as the pointer. */
export interface RowBounds {
  /** Id of the window this row stands for. */
  windowId: string;
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface Point {
  x: number;
  y: number;
}

/** A drag in progress: the rows on screen, the held row, and the pointer travel. */
export interface RowDropQuery {
  /** Every row currently rendered, in the order it is rendered. */
  rows: readonly RowBounds[];
  /** Id of the held row. */
  windowId: string;
  /** Pointer position where the drag started. */
  origin: Point;
  /** Current pointer position. */
  pointer: Point;
}

/**
 * Returns `order` with `windowId` moved to `targetIndex`, clamping the index to
 * the ends of the order. An id that is not in the order (and therefore an empty
 * order) comes back unchanged. The input is never mutated.
 */
export function reorderTabs(
  order: readonly string[],
  windowId: string,
  targetIndex: number
): string[] {
  if (order.indexOf(windowId) === -1) {
    return [...order];
  }
  const rest = order.filter((id) => id !== windowId);
  const clamped = Math.min(Math.max(targetIndex, 0), rest.length);
  return [...rest.slice(0, clamped), windowId, ...rest.slice(clamped)];
}

/**
 * Returns the position the held row would land on, or `null` while the gesture
 * is still a click: the pointer has not left the drag threshold, or the held id
 * has no row (which also covers a list with no rows at all).
 *
 * The slot is the number of *other* row centres the pointer has passed, so a
 * row dropped where it was picked up keeps its position. Rows that share a line
 * are passed from left to right, and the pointer's sideways travel counts too.
 */
export function resolveDropIndex(query: RowDropQuery): number | null {
  const { rows, windowId, origin, pointer } = query;
  const held = rows.find((row) => row.windowId === windowId);
  if (held === undefined) {
    return null;
  }
  const sharesLine = (row: RowBounds): boolean =>
    rows.some((other) => other !== row && other.top === row.top);
  const travel = Math.max(
    Math.abs(pointer.y - origin.y),
    sharesLine(held) ? Math.abs(pointer.x - origin.x) : 0
  );
  if (travel <= ROW_DRAG_THRESHOLD_PX) {
    return null;
  }
  const others = rows.filter((row) => row.windowId !== windowId);
  const isPassed = (row: RowBounds): boolean => {
    if (!sharesLine(row)) {
      return row.top + row.height / 2 < pointer.y;
    }
    const isOnLine = row.top <= pointer.y && pointer.y < row.top + row.height;
    return isOnLine ? row.left + row.width / 2 < pointer.x : row.top < pointer.y;
  };
  return others.filter(isPassed).length;
}

/**
 * Where in `order` a window goes so that it is drawn at `slot` of `rows`, as
 * {@link reorderTabs} takes it: beside its new neighbour there, whatever other
 * windows the order holds between the rows.
 *
 * @param order the window ids in the user's order.
 * @param rows the ids of the part of the list that holds `windowId`, top to bottom.
 * @param slot how many of the other rows are above it afterwards.
 * @returns `null` when that is where it is, or when `rows` has no such place or window.
 */
export function orderIndexAtSlot(
  order: readonly string[],
  rows: readonly string[],
  windowId: string,
  slot: number
): number | null {
  const from = rows.indexOf(windowId);
  if (from === -1 || slot === from) {
    return null;
  }
  const others = rows.filter((id) => id !== windowId);
  const isUp = slot < from;
  const neighbour = others[isUp ? slot : slot - 1];
  const place = order.filter((id) => id !== windowId).indexOf(neighbour ?? '');
  if (slot > others.length || place === -1) {
    return null;
  }
  return isUp ? place : place + 1;
}

/** Keys that move between rows. */
export type RowKey = 'ArrowUp' | 'ArrowLeft' | 'ArrowDown' | 'ArrowRight' | 'Home' | 'End';

/**
 * The row a row key goes to; left and right are for the rows that share a line. The ends stop the move instead of wrapping. An
 * unknown `currentId` is treated as sitting just outside the list, so a key
 * enters it from the nearer end.
 */
export function rowKeyTarget(ids: readonly string[], currentId: string, key: RowKey): string {
  if (ids.length === 0) {
    return currentId;
  }
  const last = ids.length - 1;
  const index = ids.indexOf(currentId);
  const target =
    key === 'Home'
      ? 0
      : key === 'End'
        ? last
        : key === 'ArrowDown' || key === 'ArrowRight'
          ? Math.min(index + 1, last)
          : index === -1
            ? last
            : Math.max(index - 1, 0);
  return ids[target] as string;
}

/**
 * The one row that stays in the Tab order (WAI-ARIA roving tabindex: Tab enters
 * the list once and the row keys move inside it). It is `currentId` when that
 * row is visible, else the first visible row, or `null` when there are none.
 */
export function rowTabStop(ids: readonly string[], currentId: string | null): string | null {
  if (currentId !== null && ids.includes(currentId)) {
    return currentId;
  }
  return ids[0] ?? null;
}
