import type { StoredWidthSpec } from './stored-width';

/** How the sidebar keeps its width: the range and the key it is persisted under. */
export const SIDEBAR_WIDTH: StoredWidthSpec = {
  key: 'yagura.sidebar-width',
  min: 200,
  defaultWidth: 288,
  max: 560,
};

/** Width of the strip the sidebar is in a narrow application, in CSS pixels. */
export const SIDEBAR_STRIP_WIDTH = 72;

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
