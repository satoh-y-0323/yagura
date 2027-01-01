/**
 * What a row of the search tells beside its name: what a window wrote is read
 * out last and announced as that, and windows that look alike are told apart.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import { formatPathForDisplay, sanitizeForDisplay } from '../display/untrusted-text';
import { defaultKeysFor } from '../keymap/default-keymap';
import type { WindowEntry } from '../stores/window-registry';
import { describeQueuedMessages, picker, workArea } from '../ui-messages';
import CommandPicker from './CommandPicker.svelte';

const noop = (): void => undefined;

function entryOf(windowId: string, cwd: string, overrides: Partial<WindowEntry> = {}): WindowEntry {
  return {
    windowId,
    displayWindowId: sanitizeForDisplay(windowId),
    mark: { cells: 0b010_111_001_100_011, hue: 4 },
    name: 'api',
    displayName: sanitizeForDisplay('api'),
    vendor: null,
    displayVendor: null,
    cwd,
    displayCwd: formatPathForDisplay(cwd),
    detected: { status: 'running' },
    statusRev: null,
    statusBoot: null,
    room: null,
    displayDetectionWarning: null,
    mcpConnected: null,
    statusReportsMissing: null,
    transcript: 'awaited',
    continues: null,
    display: {
      position: null,
      size: null,
      zOrder: 0,
      isMinimized: false,
      isMaximized: false,
      restoreBounds: null,
    },
    ...overrides,
  };
}

/** What the row of each window is described by, by the window's ID, and the whole HTML. */
function draw(windows: readonly WindowEntry[]): { details: Map<string, string>; html: string } {
  const html = render(CommandPicker, {
    props: {
      isOpen: true,
      mode: 'windows',
      windows,
      isWindowListRead: true,
      seen: new Set<string>(),
      currentId: null,
      ownedPlans: new Map(),
      cliNames: new Map(),
      lasting: new Map(),
      awaitingPermission: new Set<string>(),
      keys: defaultKeysFor('linux'),
      platform: 'linux',
      actionVerdict: () => ({ ok: true as const }),
      onChooseWindow: noop,
      onChooseAction: noop,
      onCancel: noop,
    },
  }).body;
  const details = new Map(
    [...html.matchAll(/id="[^"]*window:([^"]*)-details"[^>]*>([^<]*)</g)].map((match) => [
      match[1] ?? '',
      match[2] ?? '',
    ])
  );
  return { details, html };
}

describe('CommandPicker: a row of a window', () => {
  it('reads out what the window wrote last, announced as its words', () => {
    const said = sanitizeForDisplay('Fixing the login. 3 messages waiting');
    const { details } = draw([
      entryOf('w-a', '/work/app', {
        queuedCount: 1,
        statusDetail: { seq: 1, kind: 'does', text: said, at_ms: 0 },
      }),
    ]);
    const spoken = details.get('w-a') ?? '';
    expect(spoken).toContain(describeQueuedMessages(1));
    expect(spoken.endsWith(`${picker.windowSays(said)}.`)).toBe(true);
  });

  it('shows the folder of windows that look alike, and the ID of those in one folder', () => {
    const inFolders = draw([entryOf('w-a', '/work/app'), entryOf('w-b', '/play/app')]);
    expect(inFolders.details.get('w-a')).toContain(
      picker.windowFolder(sanitizeForDisplay('app · work'))
    );
    expect(inFolders.html).toContain('app · play');
    expect(inFolders.html).not.toContain('window-mark');

    const inOne = draw([entryOf('w-a', '/work/app'), entryOf('w-b', '/work/app')]);
    for (const id of ['w-a', 'w-b']) {
      expect(inOne.details.get(id)).toContain(workArea.windowMark(sanitizeForDisplay(id)));
    }
    expect(inOne.html).toContain('data-from="shownId"');
  });
});
