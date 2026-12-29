/**
 * Keeps the main window from shrinking past what the shell can lay out: the
 * sidebar's strip, the divider, one window at its minimum and an open drawer
 * side by side, and what the strip holds top to bottom.
 */

import { MIN_WINDOW_SIZE, type Size } from '../layout/float-layout';
import { SIDEBAR_STRIP_HEIGHT, SIDEBAR_STRIP_WIDTH, SIDEBAR_WIDTH } from '../layout/sidebar-width';
import type { StoredWidthSpec } from '../layout/stored-width';
import { invokeSetMainWindowMinSize } from '../ipc/session-client';

/** What the shell measures on screen, in CSS pixels. */
export interface ShellExtents {
  /** Top edge of the shell's row, below whatever is above it. */
  top: number;
  /** Width of the divider between the sidebar and the windows. */
  dividerWidth: number;
}

/** The narrowest main window the screens are arranged for, in CSS pixels. */
const APP_MIN_WIDTH = 800;

/** The narrowest application that shows the list itself while no drawer is open, in CSS pixels. */
const LIST_FROM_WIDTH = 900;

/** Width of `.sidebar-resize`, in CSS pixels. */
const DIVIDER_WIDTH = 5;

/**
 * The narrowest row the work area and an open `drawer` (`null` while none is
 * open) may share, so that the work area keeps its room at every width the
 * drawer may take: a window at its minimum beside the drawer at its widest,
 * which for a fraction of the row is that fraction of it, or what a drawer
 * that leaves the work area so much leaves it.
 */
export function workRowMinWidth(drawer: StoredWidthSpec | null): number {
  if (drawer === null) {
    return MIN_WINDOW_SIZE.width;
  }
  if (typeof drawer.max === 'number') {
    return MIN_WINDOW_SIZE.width + drawer.max;
  }
  if ('leaves' in drawer.max) {
    return drawer.min + drawer.max.leaves;
  }
  return Math.max(
    MIN_WINDOW_SIZE.width + drawer.min,
    Math.ceil(MIN_WINDOW_SIZE.width / (1 - drawer.max.fraction))
  );
}

/**
 * Whether the sidebar is a strip in an application `appWidth` wide; `null` while
 * not measured. The list gives way sooner beside an open `drawer`, where the
 * narrowest list has to fit beside the drawer and the window.
 */
export function isSidebarStrip(appWidth: number | null, drawer: StoredWidthSpec | null): boolean {
  const besideDrawer =
    drawer === null ? 0 : SIDEBAR_WIDTH.min + DIVIDER_WIDTH + workRowMinWidth(drawer);
  return appWidth !== null && appWidth < Math.max(LIST_FROM_WIDTH, besideDrawer);
}

/**
 * The smallest main window, in CSS pixels, that shows the whole shell. The
 * sidebar counts as its strip, which it is in a window this narrow; an open
 * `drawer` counts at its widest.
 */
export function appMinSize(extents: ShellExtents, drawer: StoredWidthSpec | null = null): Size {
  const needed = SIDEBAR_STRIP_WIDTH + extents.dividerWidth + workRowMinWidth(drawer);
  return {
    width: Math.max(APP_MIN_WIDTH, Math.ceil(needed)),
    height: Math.ceil(extents.top + SIDEBAR_STRIP_HEIGHT),
  };
}

/**
 * Svelte action for the shell's layout row: gives the main window the minimum
 * size its place, the divider inside `node` and the open `drawer` (`null`
 * while none is open) call for, and again whenever the row or the divider
 * changes size or a drawer opens or closes. A failure is logged and leaves the
 * last minimum in place.
 */
export function fitAppMinSize(
  node: HTMLElement,
  drawer: StoredWidthSpec | null
): { update: (next: StoredWidthSpec | null) => void; destroy: () => void } {
  const divider = node.querySelector<HTMLElement>('.sidebar-resize');
  if (divider === null) {
    console.warn('cannot size the main window: the divider is not drawn');
    return { update: () => {}, destroy: () => {} };
  }
  let openDrawer = drawer;
  let applied: Size | null = null;
  const apply = (): void => {
    const size = appMinSize(
      {
        top: node.getBoundingClientRect().top,
        dividerWidth: divider.getBoundingClientRect().width,
      },
      openDrawer
    );
    if (applied !== null && applied.width === size.width && applied.height === size.height) {
      return;
    }
    applied = size;
    invokeSetMainWindowMinSize(size.width, size.height).catch((error: unknown) => {
      console.warn('failed to set the main window minimum size:', error);
    });
  };
  // The row gives way to what comes above it, and stretches with the window, so this also runs on
  // every resize; only a changed minimum crosses to the core.
  const observer = new ResizeObserver(apply);
  observer.observe(node);
  observer.observe(divider);
  apply();
  return {
    update: (next) => {
      openDrawer = next;
      apply();
    },
    destroy: () => observer.disconnect(),
  };
}
