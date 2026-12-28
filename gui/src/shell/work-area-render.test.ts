/**
 * What the work area draws with no window in it: "No windows open" is a claim
 * about the daemon's list, so it may only stand once a list was read.
 */
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { CommandFailure } from '../ipc/session-boundary';
import { defaultKeysFor } from '../keymap/default-keymap';
import type { FirstWindowListState } from '../session/first-window-list';
import type { WindowActions } from '../session/window-actions';
import type { ThemeStore } from '../theme/theme-store';
import { buttons, workArea } from '../ui-messages';

import WorkArea from './WorkArea.svelte';

const noop = (): void => undefined;
const NOT_FOUND: CommandFailure = { kind: 'daemon_unavailable', reason: 'not_found', text: 'gone' };

function drawn(firstWindowList: FirstWindowListState): string {
  return render(WorkArea, {
    props: {
      windows: [],
      firstWindowList,
      startupEnvFailure: null,
      onRetryFirstWindowList: noop,
      rendered: [],
      workView: { mode: 'canvas' },
      currentWindowId: null,
      area: { width: 0, height: 0 },
      layout: { setWindowPosition: noop, setWindowSize: noop },
      // Read by the windows alone, and there is none.
      actions: {} as WindowActions,
      themeStore: {} as ThemeStore,
      trackArea: () => ({ destroy: noop }),
      cliNames: new Map(),
      nowMs: 0,
      onSeeAll: noop,
      onShowOnly: noop,
      band: null,
      onRename: noop,
      ticketChips: new Map(),
      onOpenTicketChip: noop,
      onPressed: noop,
      exitedCard: null,
      keys: defaultKeysFor('linux'),
      platform: 'linux',
      reopen: null,
      onNewWindow: noop,
      onChooseWindows: noop,
      onExitedCardGoTo: noop,
    },
  }).body;
}

/** The text of `html` as a user reads it, without the markup. */
function words(html: string): string {
  return html
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

describe('the work area with no window in it', () => {
  it('says that no window is open once a window list was read', () => {
    expect(words(drawn({ kind: 'read' }))).toContain(workArea.noWindowsTitle);
  });

  it('is empty while the first list is quick to come', () => {
    expect(words(drawn({ kind: 'waiting', isSlow: false }))).toBe('');
  });

  it('says that yagura is connecting once that takes long', () => {
    expect(words(drawn({ kind: 'waiting', isSlow: true }))).toBe(
      `${workArea.connectingTitle} ${workArea.connectingBody}`
    );
  });

  it('says why the daemon could not be started, with the button to try again', () => {
    expect(words(drawn({ kind: 'failed', failure: NOT_FOUND, isRetrying: false }))).toBe(
      `${workArea.daemonStartFailedTitle} ${workArea.daemonStartFailures.not_found} ${buttons.retry}`
    );
  });

  it('keeps the reason while it tries again, and the button from being pressed twice', () => {
    const html = drawn({ kind: 'failed', failure: NOT_FOUND, isRetrying: true });
    expect(words(html)).toBe(
      `${workArea.daemonStartFailedTitle} ${workArea.daemonStartFailures.not_found} ${buttons.retrying}`
    );
    expect(html).toContain('aria-disabled="true"');
  });
});
