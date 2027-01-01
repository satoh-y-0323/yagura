/**
 * What the work area draws with no window in it. The lamp of the watchtower says
 * that a window can be opened, which is a claim about the daemon and its list,
 * so it may only be lit once a list was read and while a daemon answers.
 */
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { CommandFailure } from '../ipc/session-boundary';
import { defaultKeysFor } from '../keymap/default-keymap';
import type { FirstWindowListState } from '../session/first-window-list';
import type { ExitedCard } from '../session/shell-state';
import type { WindowActions } from '../session/window-actions';
import type { ThemeStore } from '../theme/theme-store';
import { buttons, workArea } from '../ui-messages';

import WorkArea from './WorkArea.svelte';

const noop = (): void => undefined;
const NOT_FOUND: CommandFailure = { kind: 'daemon_unavailable', reason: 'not_found', text: 'gone' };

const ENDED: ExitedCard = {
  windowId: 'w1',
  name: sanitizeForDisplay('builder'),
  exitCode: 3,
  next: null,
  nextWindowId: null,
  previousWindowId: null,
};

const LEAD = `${workArea.leadSentence} ${workArea.leadPurpose}`;

function drawn(
  firstWindowList: FirstWindowListState,
  { exitedCard, isConnected = true }: { exitedCard?: ExitedCard; isConnected?: boolean } = {}
): string {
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
      seen: new Set<string>(),
      nowMs: 0,
      onSeeAll: noop,
      onShowOnly: noop,
      band: null,
      endedBand: null,
      onRename: noop,
      onContinue: noop,
      ticketChips: new Map(),
      onOpenTicketChip: noop,
      onPressed: noop,
      exitedCard: exitedCard ?? null,
      isConnected,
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

/** Whether the lamp of the watchtower is on, `null` without one. */
function lamp(html: string): boolean | null {
  const [tower] = /<svg[^>]*watchtower[^>]*>/.exec(html) ?? [];
  return tower === undefined ? null : tower.includes('is-lit');
}

describe('the work area with no window in it', () => {
  it('says what yagura is for once a window list was read, and lights the lamp', () => {
    const html = drawn({ kind: 'read' });
    expect(words(html)).toBe(LEAD);
    expect(lamp(html)).toBe(true);
  });

  it('puts the lamp out while no daemon answers any more', () => {
    expect(lamp(drawn({ kind: 'read' }, { isConnected: false }))).toBe(false);
  });

  it('shows the card of the last window that ended alone, with the lamp out', () => {
    const html = drawn({ kind: 'read' }, { exitedCard: ENDED });
    expect(words(html)).toContain(workArea.exitedBody);
    expect(words(html)).not.toContain(workArea.leadSentence);
    expect(lamp(html)).toBe(false);
  });

  it('is empty while the first list is quick to come', () => {
    const html = drawn({ kind: 'waiting', isSlow: false });
    expect(words(html)).toBe('');
    expect(lamp(html)).toBeNull();
  });

  it('says that yagura is connecting once that takes long', () => {
    const html = drawn({ kind: 'waiting', isSlow: true });
    expect(words(html)).toBe(`${LEAD} ${workArea.connectingTitle} ${workArea.connectingBody}`);
    expect(lamp(html)).toBe(false);
  });

  it('says why the daemon could not be started, with the button to try again', () => {
    const html = drawn({ kind: 'failed', failure: NOT_FOUND, isRetrying: false });
    expect(words(html)).toBe(
      `${workArea.daemonStartFailedTitle} ${workArea.daemonStartFailures.not_found} ${buttons.retry}`
    );
    expect(lamp(html)).toBe(false);
  });

  it('keeps the reason while it tries again, and the button from being pressed twice', () => {
    const html = drawn({ kind: 'failed', failure: NOT_FOUND, isRetrying: true });
    expect(words(html)).toBe(
      `${workArea.daemonStartFailedTitle} ${workArea.daemonStartFailures.not_found} ${buttons.retrying}`
    );
    expect(html).toContain('aria-disabled="true"');
  });
});
