import { clampStoredWidth, type StoredWidthSpec } from './stored-width';

/** How the sidebar keeps its width: the range and the key it is persisted under. */
export const SIDEBAR_WIDTH: StoredWidthSpec = {
  key: 'yagura.sidebar-width',
  min: 200,
  defaultWidth: 288,
  max: 560,
};

/**
 * The width the list is drawn in. The layout makes it narrower than the user's
 * width when the windows beside it need the room.
 *
 * @param kept the width the user gave it.
 * @param measured its width on screen, `null` while not drawn. Less than a pixel below `kept` is
 * rounding, not a list that was made narrower.
 */
export function shownSidebarWidth(kept: number, measured: number | null): number {
  return measured !== null && kept - measured >= 1 ? measured : kept;
}

/**
 * The width to keep when the user moves the list's edge from `shown` to `wanted`.
 * A list drawn narrower than `kept` has no room to widen, so nothing moves and
 * `kept` stays.
 */
export function keptSidebarWidth(kept: number, shown: number, wanted: number): number {
  return shown < kept && wanted >= shown ? kept : clampStoredWidth(SIDEBAR_WIDTH, wanted);
}

/** Width of the strip the sidebar is in a narrow application, in CSS pixels. */
export const SIDEBAR_STRIP_WIDTH = 72;

/** Height at which all the strip holds is in view, however long the longest wait, in CSS pixels. */
export const SIDEBAR_STRIP_HEIGHT = 420;

/**
 * The narrowest application, in CSS pixels, that shows the list itself. From
 * here on the sidebar at its narrowest fits beside a window at its minimum and
 * an open Chat drawer.
 */
const LIST_FROM_WIDTH = 900;

/** Whether the sidebar is a strip in an application `appWidth` wide; `null` while not measured. */
export function isSidebarStrip(appWidth: number | null): boolean {
  return appWidth !== null && appWidth < LIST_FROM_WIDTH;
}
