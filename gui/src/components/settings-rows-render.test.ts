/**
 * What the rows of Settings > Permissions and Settings > Keyboard hold in each of
 * their states, on the rendered HTML. The Permissions rows say what an agent may do
 * without asking, so what is said of them is measured with the switch on and off.
 */
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import { defaultKeysFor } from '../keymap/default-keymap';
import type { ActionId } from '../keymap/key-binding';
import { effectiveKeys, removeAction, type Keys } from '../keymap/keymap-model';
import type { KeymapLoadStatus } from '../settings/keyboard-settings-model';
import { settings } from '../ui-messages';

import ApprovalSettings from './ApprovalSettings.svelte';
import KeyboardSettings from './KeyboardSettings.svelte';

const noop = (): void => undefined;

/** The HTML of the row with the focus scope `scope`, up to the next row. */
function rowOf(html: string, scope: string): string {
  const [, row] = html.split(`data-focus-scope="${scope}"`);
  if (row === undefined) throw new Error(`no row ${scope}`);
  return row.split('data-focus-scope=')[0] ?? '';
}

/** The text of the elements an element's attribute `attribute` names by id, in order. */
function namedBy(html: string, row: string, attribute: string): string[] {
  const ids = new RegExp(`${attribute}="([^"]*)"`).exec(row)?.[1]?.split(' ') ?? [];
  return ids.map((id) => new RegExp(`id="${id}"[^>]*>([^<]*)<`).exec(html)?.[1]?.trim() ?? '');
}

describe('Settings > Permissions', () => {
  const tools = ['open_window', 'send_message', 'close_window', 'a_newer_tool'];

  function renderPermissions(isOn: boolean): string {
    return render(ApprovalSettings, {
      props: {
        info: {
          playbook: 'loaded',
          tools: tools.map((tool) => ({
            tool,
            displayTool: sanitizeForDisplay(tool),
            autoApprove: isOn,
          })),
          plansRequireApproval: !isOn,
        },
        notice: null,
        isReadOnly: false,
        isSaving: false,
        updateFailure: null,
        onSetAutoApprove: noop,
        onSetPlanApprovalRequired: noop,
      },
    }).body;
  }

  describe.each([true, false])('with every switch on: %s', (isOn) => {
    const html = renderPermissions(isOn);

    it.each([
      ['tool:open_window', true],
      ['tool:send_message', false],
      ['tool:close_window', true],
      ['tool:a_newer_tool', false],
      ['gate:plan-review', true],
    ])('%s says it cannot be undone: %s, also as the description of its switch', (scope, says) => {
      const row = rowOf(html, scope);

      expect(row).toContain(`aria-checked="${isOn}"`);
      expect(row.includes(settings.approvalCannotBeUndone)).toBe(says);
      const description = namedBy(html, row, 'aria-describedby');
      expect(description).not.toContain('');
      expect(description.includes(settings.approvalCannotBeUndone)).toBe(says);
    });

    it('names an action this version does not know by its id', () => {
      expect(namedBy(html, rowOf(html, 'tool:a_newer_tool'), 'aria-labelledby')).toEqual([
        'a_newer_tool',
      ]);
    });
  });
});

describe('Settings > Keyboard', () => {
  const defaults = defaultKeysFor('linux');
  const keys = effectiveKeys(defaults, {}, 'linux').keys;
  const ACTION: ActionId = 'toggle-chat';

  function rowWith(shown: Keys, action: ActionId = ACTION, loadStatus?: KeymapLoadStatus): string {
    const html = render(KeyboardSettings, {
      props: {
        keys: shown,
        platform: 'linux',
        loadStatus: loadStatus ?? {
          kind: 'loaded',
          result: { keys: {}, legacy_entries: 0, failure: 'not_found' },
        },
        saveFailure: null,
        keyFilePath: null,
        onBeginRecording: noop,
        onCancelRecording: noop,
        onCommit: () => Promise.resolve(true),
      },
    }).body;
    return rowOf(html, `action:${action}`);
  }

  const buttons = (row: string): string[] =>
    [...row.matchAll(/<button[^>]*>([^<]*)</g)].map((found) => found[1]?.trim() ?? '');

  it('has the key itself as a button, and Remove but no Reset on a default', () => {
    expect(buttons(rowWith(keys))).toEqual(['Ctrl+Shift+L', settings.keyboardRemove]);
  });

  it('has Reset too on a changed key', () => {
    expect(buttons(rowWith({ ...keys, [ACTION]: 'Ctrl+Shift+y' }))).toEqual([
      'Ctrl+Shift+Y',
      settings.keyboardRemove,
      settings.keyboardReset,
    ]);
  });

  it('offers to set a key where one was removed, with Reset and no Remove', () => {
    expect(buttons(rowWith(removeAction(keys, ACTION)))).toEqual([
      settings.keyboardSetKey,
      settings.keyboardReset,
    ]);
  });

  it('has only the key button where there is no key by default', () => {
    expect(buttons(rowWith(keys, 'rename-window'))).toEqual([settings.keyboardSetKey]);
  });

  it('says why its buttons cannot act while the file could not be read', () => {
    const row = rowWith(keys, ACTION, { kind: 'rejected' });

    expect(row.match(/aria-disabled="true"/g)).toHaveLength(2);
    expect(row.match(/aria-describedby="keyboard-settings-blocked"/g)).toHaveLength(2);
  });
});
