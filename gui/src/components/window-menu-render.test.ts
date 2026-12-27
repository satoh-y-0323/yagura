/**
 * The window menu carries every operation a narrow window header drops, so an
 * operation is never lost with its button.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { WindowActions } from '../session/window-actions';
import type { WindowEntry } from '../stores/window-registry';
import {
  buttons,
  describeActionBlock,
  describeUnknownExplanation,
  hints,
  menus,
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

/** The menu's items: each one's label and, for one that cannot act, the reason beside it. */
function itemsOf(props: Record<string, unknown>): { label: string; reason: string | null }[] {
  const { body } = render(WindowMenu, {
    props: {
      entry: entryWith({}),
      actions: ACTIONS,
      isOpen: true,
      anchor: undefined,
      onClose: noop,
      themeValue: '',
      themeOptions: [],
      onThemeChange: noop,
      onRename: noop,
      offersSizeControls: true,
      ...props,
    },
  });
  const textOf = (html: string, className: string): string | null =>
    new RegExp(`class="${className}[^"]*"[^>]*>([^<]*)<`).exec(html)?.[1]?.trim() ?? null;
  return Array.from(
    body.matchAll(/<button\b([^>]*role="menuitem"[^>]*)>([\s\S]*?)<\/button>/g),
    ([, attributes = '', content = '']) => ({
      label: textOf(content, 'popup-menu__label') ?? '',
      reason: attributes.includes('aria-disabled="true"')
        ? textOf(content, 'popup-menu__badge')
        : null,
    })
  );
}

describe('WindowMenu', () => {
  it('offers what a narrow Canvas header drops', () => {
    expect(itemsOf({ ticketChip: CHIP, onOpenTicketChip: noop })).toEqual(
      [menus.rename, buttons.interrupt, buttons.minimize, buttons.maximize, menus.openPlan].map(
        (label) => ({ label, reason: null })
      )
    );
  });

  it('offers no size change in Focus, and Restore for a maximized window', () => {
    const labels = (props: Record<string, unknown>): string[] =>
      itemsOf(props).map(({ label }) => label);

    expect(labels({ offersSizeControls: false })).toEqual([menus.rename, buttons.interrupt]);
    expect(labels({ entry: entryWith({}, true) })).toContain(buttons.restore);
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
});
