import { describe, expect, it } from 'vitest';

import { CHAT_DRAWER_WIDTH } from '../chat/chat-drawer-width';
import { MIN_WINDOW_SIZE } from '../layout/float-layout';
import { SIDEBAR_STRIP_HEIGHT, SIDEBAR_STRIP_WIDTH, SIDEBAR_WIDTH } from '../layout/sidebar-width';
import type { StoredWidthSpec } from '../layout/stored-width';
import { appMinSize, isSidebarStrip, workRowMinWidth } from './app-min-size';

const DIVIDER = 5;

describe('appMinSize', () => {
  it('lets the main window shrink to 800px, with Chat closed or open', () => {
    const shell = { top: 30.4, dividerWidth: DIVIDER };

    expect(appMinSize(shell)).toEqual({
      width: 800,
      height: SIDEBAR_STRIP_HEIGHT + 31,
    });
    expect(appMinSize(shell, CHAT_DRAWER_WIDTH).width).toBe(800);
  });

  it('asks for more when the strip, a window and the drawer need it, rounded up to whole pixels', () => {
    const drawer = { key: 'k', min: 300, defaultWidth: 300, max: 500 };
    const shell = { top: 0, dividerWidth: 5.2 };

    expect(appMinSize(shell, drawer).width).toBe(
      SIDEBAR_STRIP_WIDTH + 6 + MIN_WINDOW_SIZE.width + 500
    );
  });
});

describe('workRowMinWidth', () => {
  it('leaves room for a window at its minimum beside the drawer at its widest', () => {
    const widthWith = (min: number, max: StoredWidthSpec['max']): number =>
      workRowMinWidth({ key: 'k', min, defaultWidth: min, max });

    expect(workRowMinWidth(null)).toBe(320);
    // The drawer at a fraction f of the row leaves 1 - f for the window (320): ceil(320 / 0.6).
    expect(widthWith(100, { fraction: 0.4 })).toBe(534);
    // The drawer's own minimum plus a window outweighs the fraction row: 300 + 320.
    expect(widthWith(300, { fraction: 0.4 })).toBe(620);
    // A numeric maximum is added to the window as it is: 500 + 320.
    expect(widthWith(300, 500)).toBe(820);
    // What the drawer leaves is the window's, whatever its own minimum: 300 + 420.
    expect(widthWith(300, { leaves: 420 })).toBe(720);
    expect(workRowMinWidth(CHAT_DRAWER_WIDTH)).toBe(720);
  });
});

describe('isSidebarStrip', () => {
  it('is a strip below 900px while Chat is closed', () => {
    expect(isSidebarStrip(899, null)).toBe(true);
    expect(isSidebarStrip(900, null)).toBe(false);
  });

  it('is a strip beside Chat until the narrowest list has room there', () => {
    const needed = SIDEBAR_WIDTH.min + DIVIDER + workRowMinWidth(CHAT_DRAWER_WIDTH);

    expect(needed).toBe(925);
    expect(isSidebarStrip(needed - 1, CHAT_DRAWER_WIDTH)).toBe(true);
    expect(isSidebarStrip(needed, CHAT_DRAWER_WIDTH)).toBe(false);
  });

  it('gives a drawer that needs little room no list below 900px', () => {
    const narrow = { key: 'k', min: 100, defaultWidth: 100, max: 100 };
    expect(isSidebarStrip(899, narrow)).toBe(true);
    expect(isSidebarStrip(900, narrow)).toBe(false);
  });

  it('is not one before the application was measured', () => {
    expect(isSidebarStrip(null, null)).toBe(false);
    expect(isSidebarStrip(null, CHAT_DRAWER_WIDTH)).toBe(false);
  });
});
