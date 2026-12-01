/**
 * Keyboard movement inside an open menu. Every menu item is a stop, whatever its
 * availability (only the role decides), so its reason can be read; separators and plain
 * text are skipped. Arrows wrap at the ends, Home/End go to the first/last item,
 * Escape closes and restores focus to the trigger, Tab leaves the menu system.
 */
import { describe, expect, it } from 'vitest';

import { openingEntry } from './menu-navigation';

interface MenuEntry {
  role: string | null;
  checked?: boolean;
}

type MenuKeyResult = { type: 'focus'; index: number } | { type: 'close'; restoreFocus: boolean };
type HandleMenuKey = (key: string, entries: MenuEntry[], current: number) => MenuKeyResult | null;

async function loadHandleMenuKey(): Promise<HandleMenuKey> {
  const module = (await import('./menu-navigation')) as Record<string, unknown>;
  return module['handleMenuKey'] as HandleMenuKey;
}

const item = (): MenuEntry => ({ role: 'menuitem' });
const separator: MenuEntry = { role: 'separator' };
// The room menu's explanatory sentence: present in the menu, never a menuitem.
const note: MenuEntry = { role: null };

// 0 item, 1 separator, 2 item, 3 note, 4 item, 5 item
const MIDDLE_OBSTACLES: MenuEntry[] = [item(), separator, item(), note, item(), item()];
// 0 note, 1 item, 2 separator, 3 item, 4 item
const OBSTACLES_AT_BOTH_ENDS: MenuEntry[] = [note, item(), separator, item(), item()];

describe('menu keyboard: arrow keys move between menu items', () => {
  it.each([
    ['ArrowDown', 0, 2],
    ['ArrowDown', 4, 5],
    ['ArrowUp', 5, 4],
    ['ArrowUp', 4, 2],
    // -1: focus is on the menu itself, before any item has been focused.
    ['ArrowDown', -1, 0],
    ['ArrowUp', -1, 5],
  ])(
    '%s from entry %i lands on entry %i, skipping separators and the note',
    async (key, from, to) => {
      const handle = await loadHandleMenuKey();

      expect(handle(key, MIDDLE_OBSTACLES, from)).toEqual({ type: 'focus', index: to });
    }
  );

  it('wraps from the last item to the first, and from the first to the last', async () => {
    const handle = await loadHandleMenuKey();

    expect(handle('ArrowDown', MIDDLE_OBSTACLES, 5)).toEqual({ type: 'focus', index: 0 });
    expect(handle('ArrowUp', MIDDLE_OBSTACLES, 0)).toEqual({ type: 'focus', index: 5 });
  });
});

describe('menu keyboard: Home and End go to the first and last item', () => {
  it.each([
    ['Home', 3, 1],
    ['End', 1, 4],
  ])(
    '%s from entry %i lands on entry %i even when the ends are not items',
    async (key, from, to) => {
      const handle = await loadHandleMenuKey();

      expect(handle(key, OBSTACLES_AT_BOTH_ENDS, from)).toEqual({ type: 'focus', index: to });
    }
  );

  it('lands on the very first and last entries when those are items', async () => {
    const handle = await loadHandleMenuKey();

    expect(handle('Home', MIDDLE_OBSTACLES, 4)).toEqual({ type: 'focus', index: 0 });
    expect(handle('End', MIDDLE_OBSTACLES, 0)).toEqual({ type: 'focus', index: 5 });
  });
});

describe('menu keyboard: leaving the menu', () => {
  it('Escape closes the menu and returns focus to the button that opened it', async () => {
    const handle = await loadHandleMenuKey();

    expect(handle('Escape', MIDDLE_OBSTACLES, 4)).toEqual({ type: 'close', restoreFocus: true });
  });

  it('Tab closes the menu and lets focus move on instead of pulling it back to the button', async () => {
    const handle = await loadHandleMenuKey();

    expect(handle('Tab', MIDDLE_OBSTACLES, 4)).toEqual({ type: 'close', restoreFocus: false });
  });
});

describe('menu opening: where focus lands as the menu opens', () => {
  it('lands on the checked choice, wherever it sits', () => {
    const radio = (checked: boolean): MenuEntry => ({
      role: 'menuitemradio',
      checked,
    });

    expect(openingEntry([note, radio(false), separator, radio(true), item()])).toBe(3);
  });

  it('lands on the first item when nothing is checked, skipping separators and the note', () => {
    expect(openingEntry(OBSTACLES_AT_BOTH_ENDS)).toBe(1);
  });

  it('ignores a checked entry that is not an item', () => {
    expect(openingEntry([{ role: null, checked: true }, separator, item()])).toBe(2);
  });

  it('has no entry to land on in a menu without items', () => {
    expect(openingEntry([note, separator])).toBeNull();
    expect(openingEntry([])).toBeNull();
  });
});
