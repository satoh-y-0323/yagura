/**
 * What the rows of the Settings sections hold in each of their states, on the
 * rendered HTML. The Permissions rows say what an agent may do
 * without asking, so what is said of them is measured with the switch on and off.
 */
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import {
  formatCommandLine,
  formatOutputBlock,
  formatPathForDisplay,
  sanitizeForDisplay,
} from '../display/untrusted-text';
import type {
  McpRegistrationResultPayload,
  McpRegistrationRow,
  McpRegistrationState,
  McpRegistrationStatusInfo,
} from '../ipc/mcp-registration-boundary';
import { defaultKeysFor } from '../keymap/default-keymap';
import type { ActionId } from '../keymap/key-binding';
import { effectiveKeys, removeAction, type Keys } from '../keymap/keymap-model';
import { platformName } from '../settings/profile-detail-model';
import { noProfileSaves, profileRowScope } from '../settings/profile-settings-model';
import { emptySettingsDrafts } from '../settings/settings-drafts';
import type { KeymapLoadStatus } from '../settings/keyboard-settings-model';
import { settings } from '../ui-messages';

import ApprovalSettings from './ApprovalSettings.svelte';
import IntegrationSettings from './IntegrationSettings.svelte';
import KeyboardSettings from './KeyboardSettings.svelte';
import ProfileSettings from './ProfileSettings.svelte';
import type { ProfileOption } from './add-window-dialog-types';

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

/**
 * Asserts that `row` holds `left` on its left side, then `right` beside what
 * changes it, then `below` across its width, in that order.
 */
function expectRow(row: string, sides: Record<'left' | 'right' | 'below', string[]>): void {
  const wanted = [
    ...sides.left.map((text) => `>${text}<`),
    'settings-row__side',
    ...sides.right.map((text) => `${text}<`),
    ...sides.below.flatMap((text) => ['settings-row__below', text]),
  ];
  // Rendering puts line breaks around the text of an element.
  const drawn = row.replace(/<!--.*?-->/g, '').replace(/\s*([<>])\s*/g, '$1');
  let from = 0;
  for (const part of wanted) {
    const at = drawn.indexOf(part, from);
    expect(at, `${part} in its place`).toBeGreaterThanOrEqual(from);
    from = at + 1;
  }
}

describe('Settings > Permissions', () => {
  const tools = [
    'open_window',
    'send_chat',
    'broadcast_chat',
    'send_message',
    'send_handoff',
    'interrupt_window',
    'close_window',
    'a_newer_tool',
  ];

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
        failure: null,
        onSetAutoApprove: noop,
        onSetPlanApprovalRequired: noop,
      },
    }).body;
  }

  describe.each([true, false])('with every switch on: %s', (isOn) => {
    const html = renderPermissions(isOn);

    it.each([
      ['tool:open_window', true],
      ['tool:send_chat', false],
      ['tool:broadcast_chat', false],
      ['tool:send_message', false],
      ['tool:send_handoff', false],
      ['tool:interrupt_window', false],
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

describe('Settings > Profiles', () => {
  const NAME = sanitizeForDisplay('Alpha CLI');

  function rowWith(overrides: Partial<ProfileOption>): string {
    const id = 'alpha';
    const option: ProfileOption = {
      id,
      displayId: sanitizeForDisplay(id),
      displayName: NAME,
      displayDetection: null,
      displayDetectionWarning: null,
      cwd: null,
      displayCommand: formatCommandLine(['alpha', '--fast']),
      available: true,
      reason: null,
      unavailableKind: null,
      guidance: null,
      model: null,
      effort: null,
      enabled: true,
      limits: [],
      takesRole: true,
      takesLaunchPrompt: true,
      ...overrides,
    };
    const html = render(ProfileSettings, {
      props: {
        profileOptions: [option],
        roles: [],
        profileSaves: noProfileSaves,
        updateFailure: null,
        onSetEnabled: noop,
        details: {
          openId: null,
          detail: null,
          failure: null,
          isSavingCommand: false,
          commandFailure: null,
          platformName: platformName('linux'),
        },
        detailActions: {
          onToggle: noop,
          onSaveCommand: noop,
          onResetCommand: noop,
          onRetryDetail: noop,
          onCopyText: noop,
        },
        shippedModels: {},
        modelChoices: new Map(),
        modelAliasSaves: noProfileSaves,
        onSelectModelProfile: noop,
        onRefreshModelChoices: noop,
        onSaveModelAliases: noop,
        drafts: emptySettingsDrafts(),
        onPutDraft: noop,
        onDiscardDraft: noop,
        onShowHome: noop,
      },
    }).body;
    return rowOf(html, profileRowScope(id));
  }

  it('says what the row does on the left and Ready on the right, over the command', () => {
    expectRow(rowWith({}), {
      left: [NAME, settings.profileRowNote(NAME)],
      right: [settings.profileReady, settings.profileEnabled],
      below: ['alpha --fast'],
    });
  });

  it('says on the right that the program is not found, and why under the row', () => {
    expectRow(rowWith({ available: false, unavailableKind: 'not_found' }), {
      left: [NAME, settings.profileRowNote(NAME)],
      right: [settings.profileNotFound],
      below: ['alpha --fast', settings.profileUnavailableReason.not_found],
    });
  });
});

describe('Settings > Integrations', () => {
  const NAME = sanitizeForDisplay('Alpha CLI');
  const ADD = formatCommandLine(['alpha', 'mcp', 'add', 'yagura']);
  const REMOVE = formatCommandLine(['alpha', 'mcp', 'remove', 'yagura']);

  function rowIn(
    state: McpRegistrationState,
    overrides: Partial<McpRegistrationRow> = {},
    refusedByClaim: McpRegistrationStatusInfo['refusedByClaim'] = null,
    results: ReadonlyMap<string, McpRegistrationResultPayload> = new Map()
  ): string {
    const html = render(IntegrationSettings, {
      props: {
        listed: {
          requestId: 1,
          bridge: formatPathForDisplay('/opt/bridge'),
          running: null,
          rows: [
            {
              profile: 'alpha',
              displayName: NAME,
              group: null,
              add: { displayCommand: ADD, displayArgv: ADD },
              remove: { displayCommand: REMOVE, displayArgv: REMOVE },
              tomlSet: null,
              entries: [],
              ...overrides,
            },
          ],
        },
        statuses: new Map([
          [
            'alpha',
            {
              profile: 'alpha',
              state,
              differsIn: [],
              displayDiffersIn: [],
              reason: null,
              add: null,
              remove: null,
              refusedByClaim,
            },
          ],
        ]),
        running: null,
        results,
        notice: null,
        failure: null,
        onRun: noop,
      },
    }).body;
    return rowOf(html, 'integration:alpha');
  }

  it.each([
    ['not_registered', settings.integrationNotRegistered, ADD],
    ['registered', settings.integrationRegistered, REMOVE],
  ] as const)(
    '%s: a line on what it does, its state, and the command below',
    (state, label, command) => {
      expectRow(rowIn(state), {
        left: [NAME, settings.integrationRowNote(NAME)],
        right: [label],
        below: [command],
      });
    }
  );

  it('has the same form where files are written in place of a command', () => {
    const entry = {
      fileKey: 'settings.json',
      file: formatPathForDisplay('settings.json'),
      name: formatPathForDisplay('mcp.yagura'),
      content: formatPathForDisplay('{}'),
    };

    expectRow(rowIn('not_registered', { add: null, remove: null, entries: [entry] }), {
      left: [NAME, settings.integrationRowNote(NAME)],
      right: [settings.integrationNotRegistered],
      below: [settings.integrationFileWritesLead],
    });
  });

  it('folds what is run and written, and keeps out of it what must be seen without opening', () => {
    const file = formatPathForDisplay('hooks.json');
    const entry = {
      fileKey: 'hooks.json',
      file,
      name: formatPathForDisplay('Event'),
      content: formatPathForDisplay('hash-1'),
    };
    const claim = formatPathForDisplay('/claimed');
    const notice = sanitizeForDisplay('Asks about every folder.');
    const output = formatOutputBlock('Added the server.');
    const row = rowIn(
      'not_registered',
      { entries: [entry], notice },
      claim,
      new Map([
        [
          'alpha',
          {
            requestId: 1,
            profile: 'alpha',
            action: 'register',
            steps: [{ displayCommand: null, exitCode: 0, output }],
            error: null,
            status: {
              profile: 'alpha',
              state: 'registered',
              differsIn: [],
              displayDiffersIn: [],
              reason: null,
              add: null,
              remove: null,
              refusedByClaim: null,
            },
            replay: false,
          },
        ],
      ])
    );
    const [closed = '', rest = ''] = row.split('<details');
    const [folded = '', after = ''] = rest.split('</details>');
    const [summary = '', body = ''] = folded.split('</summary>');

    expect(folded).not.toMatch(/^[^>]*\sopen/);
    expect(summary).toContain(
      settings.integrationDoes(settings.integrationRegisterButton, 1, [{ file, count: 1 }])
    );
    for (const part of [ADD, 'hash-1']) {
      expect(body).toContain(part);
      expect(closed + summary + after).not.toContain(part);
    }
    for (const part of [notice, '/claimed', output]) {
      expect(after).toContain(part);
    }
  });
});
