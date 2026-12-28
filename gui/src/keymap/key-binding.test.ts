/**
 * Action vocabulary, exact-modifier lookup and chord syntax. Nothing here goes
 * through the DOM: the tests reach the pure layer directly.
 */
import { describe, expect, it } from 'vitest';

import { ACTION_IDS, parseChord, type ActionId } from './key-binding';

// The rows of the Keyboard section, top to bottom.
const EXPECTED_ORDER: readonly ActionId[] = [
  'open-window-picker',
  'open-command-palette',
  'focus-next-window',
  'focus-previous-window',
  'focus-next-attention',
  'open-window-form',
  'close-window',
  'interrupt-window',
  'rename-window',
  'minimize-window',
  'toggle-maximize-window',
  'toggle-map',
  'toggle-work-mode',
  'tile-windows',
  'toggle-sidebar-focus',
  'toggle-header-focus',
  'toggle-needs-you-filter',
  'toggle-chat',
  'toggle-plans',
  'toggle-settings',
  'toggle-notifications',
];

describe('ACTION_IDS', () => {
  it('lists the actions in the order of the Keyboard section rows', () => {
    expect([...ACTION_IDS]).toEqual([...EXPECTED_ORDER]);
  });
});

describe('parseChord: canonical form', () => {
  it.each([
    'Ctrl+Shift+a',
    'Ctrl+Alt+Shift+Meta+k',
    'Shift+Meta+w',
    'Ctrl+Tab',
    'Ctrl+Shift+F5',
    'Ctrl+Shift+1',
    'Ctrl+,',
    'Ctrl+Space',
    'Ctrl+Plus',
  ])('reads %s', (chord) => {
    expect(parseChord(chord)).not.toBeNull();
  });

  it.each([
    'Alt+Ctrl+n',
    'Shift+Ctrl+n',
    'Meta+Ctrl+Alt+n',
    'Ctrl+Shift+Alt+n',
    'Ctrl+Meta+Shift+n',
    'Ctrl+Ctrl+n',
  ])('rejects %s because its modifiers are out of order or repeated', (chord) => {
    expect(parseChord(chord)).toBeNull();
  });

  it.each([
    '',
    '+',
    'Ctrl+',
    'Ctrl+Alt+',
    '+Ctrl+n',
    'Ctrl++n',
    'Ctrl++',
    'Hyper+n',
    'ctrl+alt+n',
    'Ctrl + Alt + n',
    'Ctrl+Alt+N',
    'Ctrl+Alt+ArrowRight+n',
  ])('rejects the uninterpretable chord %j', (chord) => {
    expect(parseChord(chord)).toBeNull();
  });
});

describe('parseChord: what a chord may be made of', () => {
  it.each<[string, string]>([
    ['Ctrl+Shift+ArrowRight', 'a key name that starts with a capital'],
    ['Shift+é', 'a lower-case letter outside ASCII'],
  ])('accepts %s (%s)', (chord) => {
    expect(parseChord(chord)).not.toBeNull();
  });

  it.each<[string, string]>([
    ['Foo+a', 'an unknown modifier'],
    ['Alt+Ctrl', 'a modifier name as the key'],
    ['Ctrl+Meta', 'a modifier name as the key'],
    ['Ctrl+aB', 'a key name that does not start with a capital'],
    ['Ctrl+arrow', 'a lower-case key name'],
    ['Ctrl+ ', 'a space character'],
    ['Ctrl+\t', 'a tab character'],
  ])('rejects %j (%s)', (chord) => {
    expect(parseChord(chord)).toBeNull();
  });

  it('refuses a value that is not a string', () => {
    expect(parseChord(5 as unknown as string)).toBeNull();
    expect(parseChord(null as unknown as string)).toBeNull();
    expect(parseChord(undefined as unknown as string)).toBeNull();
  });

  it('reports exactly the modifiers the chord names', () => {
    expect(parseChord('Ctrl+Alt+x')).toEqual({
      ctrl: true,
      alt: true,
      shift: false,
      meta: false,
      key: 'x',
    });
    expect(parseChord('Shift+Meta+Enter')).toEqual({
      ctrl: false,
      alt: false,
      shift: true,
      meta: true,
      key: 'Enter',
    });
    expect(parseChord('Enter')).toEqual({
      ctrl: false,
      alt: false,
      shift: false,
      meta: false,
      key: 'Enter',
    });
  });
});
