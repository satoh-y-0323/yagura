/**
 * Keeps the main window from shrinking past what the shell can lay out: the
 * rail, the sidebar at its widest, the divider, one window at its minimum and
 * an open drawer side by side, and the rail's own buttons top to bottom.
 */

import { MIN_WINDOW_SIZE, type Size } from '../layout/float-layout';
import { SIDEBAR_WIDTH_MAX } from '../layout/sidebar-width';
import type { StoredWidthSpec } from '../layout/stored-width';
import { invokeSetMainWindowMinSize } from '../ipc/session-client';

/** What the shell measures on screen, in CSS pixels. */
export interface ShellExtents {
  /** Right edge of the rail. */
  railRight: number;
  /** Width of the divider between the sidebar and the windows. */
  dividerWidth: number;
  /** Bottom edge the rail's contents need, with no room to spare. */
  railContentBottom: number;
}

/**
 * The narrowest row a drawer and the work area beside it may share, so that
 * the work area keeps a window at its minimum at every width the drawer may
 * take: the drawer at its widest, which for a fraction of the row is that
 * fraction of it.
 */
function drawerRowMinWidth(drawer: StoredWidthSpec): number {
  if (typeof drawer.max === 'number') {
    return MIN_WINDOW_SIZE.width + drawer.max;
  }
  return Math.max(
    MIN_WINDOW_SIZE.width + drawer.min,
    Math.ceil(MIN_WINDOW_SIZE.width / (1 - drawer.max.fraction))
  );
}

/**
 * The smallest main window, in CSS pixels, that shows the whole shell. The
 * sidebar counts at {@link SIDEBAR_WIDTH_MAX}, so widening it never pushes a
 * window off screen; an open `drawer` counts the same way, at its widest.
 */
export function appMinSize(extents: ShellExtents, drawer?: StoredWidthSpec): Size {
  const row = drawer === undefined ? MIN_WINDOW_SIZE.width : drawerRowMinWidth(drawer);
  return {
    width: Math.ceil(extents.railRight + SIDEBAR_WIDTH_MAX + extents.dividerWidth + row),
    height: Math.ceil(extents.railContentBottom),
  };
}

/** Height `element` takes when it is given only what its contents need. */
function contentHeight(element: HTMLElement): number {
  const { height, alignSelf } = element.style;
  try {
    element.style.height = 'min-content';
    element.style.alignSelf = 'flex-start';
    return element.getBoundingClientRect().height;
  } finally {
    element.style.height = height;
    element.style.alignSelf = alignSelf;
  }
}

/**
 * Svelte action for the shell's layout row: gives the main window the minimum
 * size the rail and the divider inside `node` and the open `drawer` (`null`
 * while none is open) call for, and again whenever the rail or the divider
 * changes size or a drawer opens or closes. A failure is logged and leaves the
 * last minimum in place.
 */
export function fitAppMinSize(
  node: HTMLElement,
  drawer: StoredWidthSpec | null
): { update: (next: StoredWidthSpec | null) => void; destroy: () => void } {
  const rail = node.querySelector<HTMLElement>('.app-rail');
  const divider = node.querySelector<HTMLElement>('.sidebar-resize');
  if (rail === null || divider === null) {
    console.warn('cannot size the main window: the rail or the divider is not drawn');
    return { update: () => {}, destroy: () => {} };
  }
  let openDrawer = drawer;
  let applied: Size | null = null;
  const apply = (): void => {
    const railBox = rail.getBoundingClientRect();
    const size = appMinSize(
      {
        railRight: railBox.right,
        dividerWidth: divider.getBoundingClientRect().width,
        railContentBottom: railBox.top + contentHeight(rail),
      },
      openDrawer ?? undefined
    );
    if (applied !== null && applied.width === size.width && applied.height === size.height) {
      return;
    }
    applied = size;
    invokeSetMainWindowMinSize(size.width, size.height).catch((error: unknown) => {
      console.warn('failed to set the main window minimum size:', error);
    });
  };
  // The rail stretches with the window, so this also runs on every height change;
  // only a changed minimum crosses to the core.
  const observer = new ResizeObserver(apply);
  observer.observe(rail);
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
