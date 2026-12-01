import { describe, expect, it } from 'vitest';

import { CHAT_DRAWER_WIDTH } from '../chat/chat-drawer-width';
import { MIN_WINDOW_SIZE } from '../layout/float-layout';
import { SIDEBAR_WIDTH_MAX } from '../layout/sidebar-width';
import type { StoredWidthSpec } from '../layout/stored-width';
import { appMinSize } from './app-min-size';

describe('appMinSize', () => {
  it('leaves room for the widest sidebar and one window at its minimum beside the rail', () => {
    const size = appMinSize({ railRight: 44, dividerWidth: 5, railContentBottom: 268.4 });

    expect(size).toEqual({
      width: 44 + SIDEBAR_WIDTH_MAX + 5 + MIN_WINDOW_SIZE.width,
      height: 269,
    });
  });

  it('leaves room for a window at its minimum beside the drawer at its widest', () => {
    const shell = { railRight: 44, dividerWidth: 5, railContentBottom: 1 };
    const widthWith = (min: number, max: StoredWidthSpec['max']): number => {
      const drawer = { key: 'k', min, defaultWidth: min, max };
      return appMinSize(shell, drawer).width - 44 - SIDEBAR_WIDTH_MAX - 5;
    };

    // The drawer at a fraction f of the row leaves 1 - f for the window (320): ceil(320 / 0.6).
    expect(widthWith(100, { fraction: 0.4 })).toBe(534);
    // The drawer's own minimum plus a window outweighs the fraction row: 300 + 320.
    expect(widthWith(300, { fraction: 0.4 })).toBe(620);
    // A numeric maximum is added to the window as it is: 500 + 320.
    expect(widthWith(300, 500)).toBe(820);
    expect(widthWith(CHAT_DRAWER_WIDTH.min, CHAT_DRAWER_WIDTH.max)).toBe(640);
  });

  it('rounds a fractional width up, so no pixel of the shell is cut', () => {
    expect(appMinSize({ railRight: 44.2, dividerWidth: 5, railContentBottom: 1 }).width).toBe(
      45 + SIDEBAR_WIDTH_MAX + 5 + MIN_WINDOW_SIZE.width
    );
  });
});
