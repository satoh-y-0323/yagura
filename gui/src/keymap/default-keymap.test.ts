/**
 * The default chord table per host platform. The table is written out here in
 * full so that changing a default is a deliberate edit of this file too.
 */
import { describe, expect, it } from 'vitest';

import { validateBinding } from './binding-rules';
import { defaultKeysFor } from './default-keymap';
import { chordOfEvent } from './key-chord';
import type { KeyboardPlatform } from './keyboard-platform';
import { ACTION_IDS, type ActionId } from './key-binding';

const PLATFORMS: readonly KeyboardPlatform[] = ['windows', 'mac', 'linux'];

const WINDOWS_AND_LINUX: Readonly<Record<ActionId, string | null>> = {
  'open-window-picker': 'Ctrl+Shift+o',
  'open-command-palette': 'Ctrl+Shift+p',
  'focus-next-window': 'Ctrl+Shift+f',
  'focus-previous-window': 'Ctrl+Shift+b',
  'focus-next-attention': 'Ctrl+Shift+j',
  'open-window-form': 'Ctrl+Shift+n',
  'close-window': 'Ctrl+Shift+w',
  'interrupt-window': 'Ctrl+Shift+k',
  'rename-window': null,
  'minimize-window': 'Ctrl+Shift+m',
  'toggle-maximize-window': 'Ctrl+Shift+Enter',
  'toggle-map': 'Ctrl+Shift+g',
  'toggle-work-mode': null,
  'tile-windows': null,
  'toggle-sidebar-focus': 'Ctrl+Shift+e',
  'toggle-header-focus': 'Ctrl+Shift+h',
  'toggle-needs-you-filter': null,
  'toggle-chat': 'Ctrl+Shift+l',
  'toggle-plans': 'Ctrl+Shift+t',
  'toggle-settings': 'Ctrl+Shift+s',
  'toggle-notifications': null,
};

const MAC: Readonly<Record<ActionId, string | null>> = {
  'open-window-picker': 'Meta+p',
  'open-command-palette': 'Shift+Meta+p',
  'focus-next-window': 'Shift+Meta+]',
  'focus-previous-window': 'Shift+Meta+[',
  'focus-next-attention': 'Shift+Meta+a',
  'open-window-form': 'Meta+n',
  'close-window': 'Shift+Meta+w',
  'interrupt-window': 'Meta+.',
  'rename-window': null,
  'minimize-window': 'Shift+Meta+m',
  'toggle-maximize-window': 'Shift+Meta+Enter',
  'toggle-map': 'Shift+Meta+g',
  'toggle-work-mode': null,
  'tile-windows': null,
  'toggle-sidebar-focus': 'Shift+Meta+e',
  'toggle-header-focus': 'Shift+Meta+h',
  'toggle-needs-you-filter': null,
  'toggle-chat': 'Shift+Meta+l',
  'toggle-plans': 'Shift+Meta+t',
  'toggle-settings': 'Meta+,',
  'toggle-notifications': null,
};

const EXPECTED: Readonly<Record<KeyboardPlatform, Readonly<Record<ActionId, string | null>>>> = {
  windows: WINDOWS_AND_LINUX,
  linux: WINDOWS_AND_LINUX,
  mac: MAC,
};

/** The chords a table holds, in `ACTION_IDS` order; an action without a default has none. */
function chordsOf(table: Readonly<Record<ActionId, string | null>>): string[] {
  return ACTION_IDS.flatMap((action) => {
    const chord = table[action];
    return chord === null ? [] : [chord];
  });
}

describe.each(PLATFORMS)('the default table on %s', (platform) => {
  const table: Readonly<Record<ActionId, string | null>> = defaultKeysFor(platform);

  it('is the agreed table', () => {
    expect({ ...table }).toEqual({ ...EXPECTED[platform] });
  });

  it('never puts one chord on two actions', () => {
    const chords = chordsOf(table);
    expect(new Set(chords).size).toBe(chords.length);
  });

  it('breaks none of the rules a user binding has to obey', () => {
    for (const chord of chordsOf(table)) {
      expect(validateBinding(chord, platform), chord).toBeNull();
    }
  });
});

describe('the mac window-switch defaults', () => {
  // Shape WebKit reports on macOS: with Cmd held, key ignores Shift.
  const webkitEvent = (key: string, code: string) => ({
    key,
    code,
    ctrlKey: false,
    altKey: false,
    shiftKey: true,
    metaKey: true,
  });

  it('match the chords the events of Cmd+Shift+] and Cmd+Shift+[ build', () => {
    const mac = defaultKeysFor('mac');
    expect(chordOfEvent(webkitEvent(']', 'BracketRight'))).toBe(mac['focus-next-window']);
    expect(chordOfEvent(webkitEvent('[', 'BracketLeft'))).toBe(mac['focus-previous-window']);
  });
});
