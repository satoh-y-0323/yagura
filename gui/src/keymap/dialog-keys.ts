/** Which keys an open modal dialog and the field in it need for themselves, bound to an action or not. */
import { chordOfEvent, keyNameOf, type KeyEventLike } from './key-chord';
import type { KeyboardPlatform } from './keyboard-platform';

/** Keys that go through the dialog and act on what is in it. */
const DIALOG_KEYS: ReadonlySet<string> = new Set(['Tab', 'Enter', 'Space', 'Escape']);

/** Keys that move the caret, select or delete, whatever is held with them. */
const CARET_KEYS: ReadonlySet<string> = new Set([
  'ArrowUp',
  'ArrowDown',
  'ArrowLeft',
  'ArrowRight',
  'Home',
  'End',
  'PageUp',
  'PageDown',
  'Backspace',
  'Delete',
  'Insert',
]);

const NON_MAC_EDITING_CHORDS: ReadonlySet<string> = new Set([
  ...['a', 'c', 'v', 'x', 'y', 'z'].map((letter) => `Ctrl+${letter}`),
  'Ctrl+Shift+v',
  'Ctrl+Shift+z',
]);

const MAC_EDITING_CHORDS: ReadonlySet<string> = new Set([
  ...['a', 'c', 'v', 'x', 'z'].map((letter) => `Meta+${letter}`),
  'Shift+Meta+z',
  'Shift+Meta+v',
  'Alt+Shift+Meta+v',
  // What every text field of macOS takes besides.
  ...['a', 'b', 'd', 'e', 'f', 'h', 'k', 'n', 'o', 'p', 't', 'v', 'y'].map(
    (letter) => `Ctrl+${letter}`
  ),
]);

const EDITING_CHORDS: Readonly<Record<KeyboardPlatform, ReadonlySet<string>>> = {
  windows: NON_MAC_EDITING_CHORDS,
  linux: NON_MAC_EDITING_CHORDS,
  mac: MAC_EDITING_CHORDS,
};

/** Whether `event` is for the dialog; `isInText` when it goes to a field that is typed in. */
export function isDialogKey(
  event: KeyEventLike,
  isInText: boolean,
  platform: KeyboardPlatform
): boolean {
  const key = keyNameOf(event);
  if (DIALOG_KEYS.has(key)) {
    return true;
  }
  const chord = chordOfEvent(event);
  return (
    isInText && (CARET_KEYS.has(key) || (chord !== null && EDITING_CHORDS[platform].has(chord)))
  );
}
