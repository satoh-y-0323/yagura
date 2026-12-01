/**
 * Where focus lands as a menu opens, and keyboard movement inside an open
 * menu. Every `menuitem*` entry takes focus,
 * one that cannot act right now included, so its reason can be read;
 * separators and plain text (a note) are skipped.
 */

export interface MenuEntry {
  /** The entry's ARIA role, or null for an element that has none (an explanatory sentence). */
  role: string | null;
  /** Whether the entry is the checked choice of a `menuitemradio` group (`aria-checked`). */
  checked?: boolean;
}

export type MenuKeyResult =
  { type: 'focus'; index: number } | { type: 'close'; restoreFocus: boolean };

function canTakeFocus(entry: MenuEntry): boolean {
  return entry.role !== null && entry.role.startsWith('menuitem');
}

/** The nearest focusable entry from `from` in `step` direction, wrapping at the ends. */
function nextFocusable(entries: readonly MenuEntry[], from: number, step: 1 | -1): number | null {
  const count = entries.length;
  for (let offset = 1; offset <= count; offset += 1) {
    const index = (((from + step * offset) % count) + count) % count;
    const entry = entries[index];
    if (entry !== undefined && canTakeFocus(entry)) {
      return index;
    }
  }
  return null;
}

/**
 * The entry a menu puts focus on as it opens: the checked choice, else the
 * first item. Null when no entry can take focus, so focus stays on the menu.
 */
export function openingEntry(entries: readonly MenuEntry[]): number | null {
  const checked = entries.findIndex((entry) => entry.checked === true && canTakeFocus(entry));
  return checked >= 0 ? checked : nextFocusable(entries, -1, 1);
}

function focusResult(index: number | null): MenuKeyResult | null {
  return index === null ? null : { type: 'focus', index };
}

/**
 * What a key does in a menu, or null when the menu does not handle it.
 * `current` is the focused entry's index, or -1 while focus is on the menu itself.
 */
export function handleMenuKey(
  key: string,
  entries: readonly MenuEntry[],
  current: number
): MenuKeyResult | null {
  switch (key) {
    case 'ArrowDown':
      return focusResult(nextFocusable(entries, current, 1));
    case 'ArrowUp':
      return focusResult(nextFocusable(entries, current === -1 ? 0 : current, -1));
    case 'Home':
      return focusResult(nextFocusable(entries, -1, 1));
    case 'End':
      return focusResult(nextFocusable(entries, 0, -1));
    case 'Escape':
      return { type: 'close', restoreFocus: true };
    case 'Tab':
      return { type: 'close', restoreFocus: false };
    default:
      return null;
  }
}
