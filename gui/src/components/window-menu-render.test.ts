/**
 * The window menu carries every operation on a window and what its header has no
 * place for, so nothing about the window is lost.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { WindowActions } from '../session/window-actions';
import type { WindowEntry } from '../stores/window-registry';
import {
  buttons,
  continuing,
  describeActionBlock,
  describeQueuedMessages,
  describeUnknownExplanation,
  hints,
  menus,
  workArea,
} from '../ui-messages';
import WindowMenu from './WindowMenu.svelte';

const noop = (): void => undefined;
const ACTIONS: WindowActions = {
  close: () => Promise.resolve(),
  interrupt: () => Promise.resolve(),
  rename: () => Promise.resolve(),
  goTo: noop,
  minimize: noop,
  maximize: noop,
};
const CHIP = {
  ref: sanitizeForDisplay('REF-1'),
  planId: 'p1',
  others: 0,
  planTitle: sanitizeForDisplay('Plan'),
};

function entryWith(overrides: Partial<WindowEntry>, isMaximized = false): WindowEntry {
  const name = sanitizeForDisplay('alpha');
  return {
    windowId: 'w-a',
    displayWindowId: sanitizeForDisplay('w-a'),
    mark: { cells: 0b010_111_001_100_011, hue: 4 },
    name: 'alpha',
    displayName: name,
    vendor: null,
    displayVendor: null,
    cwd: '/work',
    displayCwd: sanitizeForDisplay('/work'),
    detected: { status: 'idle' },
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
      isMaximized,
      restoreBounds: null,
    },
    ...overrides,
  };
}

function menuProps(props: Record<string, unknown>) {
  return {
    entry: entryWith({}),
    actions: ACTIONS,
    isOpen: true,
    anchor: undefined,
    onClose: noop,
    themeValue: '',
    themeOptions: [],
    onThemeChange: noop,
    onRename: noop,
    onContinue: noop,
    offersSizeControls: true,
    cliName: null,
    onSeeAll: noop,
    onShowOnly: null,
    ...props,
  };
}

/** The menu's items: each one's label and, for one that cannot act, the reason beside it. */
function itemsOf(props: Record<string, unknown>): { label: string; reason: string | null }[] {
  const { body } = render(WindowMenu, { props: menuProps(props) });
  const textOf = (html: string, className: string): string | null =>
    new RegExp(`class="${className}[^"]*"[^>]*>([^<]*)<`).exec(html)?.[1]?.trim() ?? null;
  return Array.from(
    body.matchAll(/<button\b([^>]*role="menuitem"[^>]*)>([\s\S]*?)<\/button>/g),
    ([, attributes = '', content = '']) => ({
      label: textOf(content, 'popup-menu__label') ?? '',
      reason: attributes.includes('aria-disabled="true"')
        ? (textOf(content, 'popup-menu__badge') ?? '')
        : null,
    })
  );
}

/** The labels of the items that act, top to bottom. */
function operations(props: Record<string, unknown>): string[] {
  return itemsOf(props)
    .filter(({ reason }) => reason === null)
    .map(({ label }) => label);
}

const FACTS = { room: { roomId: 'r', displayName: sanitizeForDisplay('main') } };

describe('WindowMenu', () => {
  it('has every operation on a window, whatever its header has a button for', () => {
    const chip = { ticketChip: CHIP, onOpenTicketChip: noop };
    expect(operations(chip)).toEqual([
      menus.rename,
      buttons.interrupt,
      buttons.minimize,
      buttons.maximize,
      menus.openPlan,
      workArea.seeAllWindows,
      menus.closeWindow,
    ]);
  });

  it('is headed by the name of its window, and has the theme after the operations', () => {
    const { body } = render(WindowMenu, { props: menuProps({}) });
    const heading = /<(\w+)[^>]*class="[^"]*window-menu__heading[^"]*"[^>]*>\s*([^<]*?)\s*</.exec(
      body
    );
    expect(heading?.[2]).toBe('alpha');
    const theme = body.indexOf('<select');
    expect(theme).toBeGreaterThan(body.indexOf(menus.closeWindow));
    expect(theme).toBeLessThan(body.indexOf(menus.windowId));
  });

  it('offers no size change in Focus, and Restore for a maximized window', () => {
    expect(operations({ offersSizeControls: false })).toEqual([
      menus.rename,
      buttons.interrupt,
      workArea.seeAllWindows,
      menus.closeWindow,
    ]);
    expect(operations({ entry: entryWith({}, true) })).toContain(buttons.restore);
  });

  it('offers one window alone beside every window, each only where it leads somewhere', () => {
    const both = [workArea.seeAllWindows, workArea.showOnlyThisWindow];
    const offered = (props: Record<string, unknown>): string[] =>
      operations(props).filter((label) => (both as string[]).includes(label));

    expect(offered({ onShowOnly: noop })).toEqual(both);
    expect(offered({ onShowOnly: null })).toEqual([workArea.seeAllWindows]);
    expect(offered({ onSeeAll: null })).toEqual([]);
  });

  it('says why the size cannot change now', () => {
    const reason = describeActionBlock('board-open');

    expect(itemsOf({ sizeBlock: reason })).toEqual(
      expect.arrayContaining([
        { label: buttons.minimize, reason },
        { label: buttons.maximize, reason },
      ])
    );
  });

  it('refuses to interrupt an unknown window and explains its status', () => {
    const detected: WindowEntry['detected'] = { status: 'unknown', reason: 'screen_lost' };

    expect(itemsOf({ entry: entryWith({ detected }) })).toEqual(
      expect.arrayContaining([
        { label: buttons.interrupt, reason: hints.interruptUnavailableUnknown },
        { label: hints.whyUnknown, reason: describeUnknownExplanation(detected, null) },
      ])
    );
  });

  it('tells what the header leaves out: the ID, the whole folder, the room and the marks', () => {
    const entry = entryWith({
      ...FACTS,
      queuedCount: 2,
      mcpConnected: true,
      statusReportsMissing: true,
    });
    const told = itemsOf({ entry, cliName: sanitizeForDisplay('Some CLI') }).slice(-7);

    expect(told.map(({ label }) => label)).toEqual([
      menus.windowId,
      menus.cli,
      menus.folder,
      menus.room,
      describeQueuedMessages(2),
      hints.mcpConnected,
      hints.statusReportsMissing,
    ]);
    expect(told.slice(1, 4).map(({ reason }) => reason)).toEqual(['Some CLI', '/work', 'main']);
    expect(render(WindowMenu, { props: menuProps({ entry }) }).body).toContain('>w-a<');
  });

  it('offers to continue in another CLI once the transcript is known, and says why not before', () => {
    const label = menus.continueInAnotherCli;
    const item = (transcript: WindowEntry['transcript']): string | null | undefined =>
      itemsOf({ entry: entryWith({ transcript }) }).find((each) => each.label === label)?.reason;

    expect(item('known')).toBeNull();
    expect(item('never')).toBe(menus.transcriptNeverTold);
    expect(item('awaited')).toBe(menus.transcriptAwaited);
    expect(menus.transcriptAwaited).toMatch(/may become known after the first exchange ends/);
    expect(menus.transcriptAwaited).toMatch(/shared folder/);
  });

  it('tells of a window that goes on with the work of another whether it received it', () => {
    const told = (started: boolean): string | null | undefined =>
      itemsOf({
        entry: entryWith({
          continues: { windowId: 'w-0', displayName: sanitizeForDisplay('first'), started },
        }),
      }).find(({ label }) => label === menus.continues)?.reason;

    expect(told(false)).toBe(continuing.factUnconfirmed(sanitizeForDisplay('first')));
    expect(told(true)).toBe(continuing.factReceived(sanitizeForDisplay('first')));
    expect(itemsOf({}).map(({ label }) => label)).not.toContain(menus.continues);
  });
});
