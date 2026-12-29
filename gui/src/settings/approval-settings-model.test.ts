/**
 * The pure model behind the Settings page's Permissions section: the rows it shows
 * for each gated tool and for new plans, the one line that explains
 * why the switches are frozen, and the line a failed switch leaves behind.
 *
 * Expected wording is read from the i18n resource, never copied here, so these
 * tests pin which message each state picks rather than the message itself.
 */
import { describe, it, expect } from 'vitest';

import {
  approvalSettingsNotice,
  approvalToolRows,
  approvalUpdateFailure,
  approvalToolName,
  changeApproval,
  isApprovalSettingsReadOnly,
  planWithoutReviewRow,
  type ApprovalToolRow,
  type PermissionRow,
} from './approval-settings-model';
import { sanitizeForDisplay } from '../display/untrusted-text';
import type { ApprovalSettingsInfo, PlaybookState, ToolAutoApprove } from '../ipc/session-client';
import { settings } from '../ui-messages';

/** One tool's switch as the boundary hands it on. */
function setting(tool: string, autoApprove: boolean): ToolAutoApprove {
  return { tool, displayTool: sanitizeForDisplay(tool), autoApprove };
}

/** The tools the daemon gates, as it names them on the wire. */
const GATED_TOOLS = [
  'open_window',
  'interrupt_window',
  'close_window',
  'send_message',
  'send_handoff',
  'send_chat',
  'broadcast_chat',
] as const;

/**
 * Reads one message from the resource and fails unless it is real text, so a
 * key that does not exist can never compare equal to a missing value.
 */
function text(value: unknown): string {
  expect(typeof value).toBe('string');
  expect((value as string).length).toBeGreaterThan(0);
  return value as string;
}

function info(overrides: Partial<ApprovalSettingsInfo> = {}): ApprovalSettingsInfo {
  return {
    playbook: 'loaded',
    tools: GATED_TOOLS.map((tool) => setting(tool, tool === 'send_chat')),
    plansRequireApproval: true,
    ...overrides,
  };
}

describe('approvalToolRows', () => {
  it('keeps the order the daemon sent, not a fixed order of its own', () => {
    const order = [
      'send_chat',
      'broadcast_chat',
      'interrupt_window',
      'close_window',
      'send_message',
      'send_handoff',
    ];
    const rows: ApprovalToolRow[] = approvalToolRows(
      info({ tools: order.map((tool) => setting(tool, false)) })
    );

    expect(rows.map((row) => row.id)).toEqual(order);
  });

  it('builds one row per tool the daemon sent and no more', () => {
    const rows: ApprovalToolRow[] = approvalToolRows(
      info({ tools: [setting('interrupt_window', true)] })
    );

    expect(rows.map((row) => row.id)).toEqual(['interrupt_window']);
  });

  it('is empty when the daemon sent no tools', () => {
    const rows: ApprovalToolRow[] = approvalToolRows(info({ tools: [] }));

    expect(rows).toEqual([]);
  });

  it.each(GATED_TOOLS)('gives the known tool %s a name and what happens once it is on', (tool) => {
    const rows: ApprovalToolRow[] = approvalToolRows(info({ tools: [setting(tool, false)] }));
    const row = rows[0];

    expect(row?.id).toBe(tool);
    expect(text(row?.name)).not.toBe(tool);
    expect(text(row?.whenOn)).not.toBe(text(settings.approvalUnknownToolWhenOn));
  });

  it('describes every known tool in its own words', () => {
    const rows: ApprovalToolRow[] = approvalToolRows(
      info({ tools: GATED_TOOLS.map((tool) => setting(tool, false)) })
    );

    expect(new Set(rows.map((row) => row.name)).size).toBe(GATED_TOOLS.length);
    expect(new Set(rows.map((row) => row.whenOn)).size).toBe(GATED_TOOLS.length);
  });

  it.each(['a_newer_tool', 'toString', 'constructor', '__proto__'])(
    'shows the unknown tool %s by its id',
    (tool) => {
      const rows: ApprovalToolRow[] = approvalToolRows(info({ tools: [setting(tool, true)] }));

      expect(rows).toEqual([
        {
          id: tool,
          name: tool,
          whenOn: text(settings.approvalUnknownToolWhenOn),
          cannotBeUndone: false,
          isOn: true,
          stateLabel: text(settings.approvalRunsByItself),
        },
      ]);
    }
  );

  it('keeps an unknown tool in its place among known ones', () => {
    const rows: ApprovalToolRow[] = approvalToolRows(
      info({
        tools: [
          setting('interrupt_window', false),
          setting('a_newer_tool', false),
          setting('send_chat', false),
        ],
      })
    );

    expect(rows.map((row) => row.id)).toEqual(['interrupt_window', 'a_newer_tool', 'send_chat']);
    expect(rows[1]?.name).toBe('a_newer_tool');
  });

  it('reads each row state from its own entry', () => {
    const rows: ApprovalToolRow[] = approvalToolRows(
      info({
        tools: [setting('send_message', true), setting('close_window', false)],
      })
    );

    expect(rows.map((row) => row.isOn)).toEqual([true, false]);
    expect(rows.map((row) => row.stateLabel)).toEqual([
      text(settings.approvalRunsByItself),
      text(settings.approvalAsksYou),
    ]);
  });
});

describe('planWithoutReviewRow', () => {
  it.each([
    { required: true, isOn: false, state: () => settings.approvalAsksYou },
    { required: false, isOn: true, state: () => settings.approvalRunsByItself },
  ])('is on ($isOn) exactly while no review is required', ({ required, isOn, state }) => {
    const row: PermissionRow = planWithoutReviewRow(info({ plansRequireApproval: required }));

    expect(row).toMatchObject({ isOn, stateLabel: text(state()) });
  });

  it('does not take its state from the tools', () => {
    const allAutomatic = GATED_TOOLS.map((tool) => setting(tool, true));
    const row = planWithoutReviewRow(info({ tools: allAutomatic, plansRequireApproval: true }));

    expect(row.isOn).toBe(false);
  });
});

describe('approvalSettingsNotice', () => {
  it.each<[PlaybookState, () => string]>([
    ['failed', () => text(settings.approvalPlaybookFailed)],
    ['not_configured', () => text(settings.approvalPlaybookNotConfigured)],
    ['unknown', () => text(settings.approvalPlaybookUnknown)],
  ])('explains the %s playbook state', (playbook, expected) => {
    const notice: string | null = approvalSettingsNotice(info({ playbook }));

    expect(notice).toBe(expected());
  });

  it('shows nothing for a loaded playbook', () => {
    expect(approvalSettingsNotice(info({ playbook: 'loaded' }))).toBeNull();
  });

  it('shows nothing before the settings have been read', () => {
    expect(approvalSettingsNotice(null)).toBeNull();
  });
});

describe('isApprovalSettingsReadOnly', () => {
  it('is editable for a loaded playbook', () => {
    expect(isApprovalSettingsReadOnly(info({ playbook: 'loaded' }))).toBe(false);
  });

  it.each<PlaybookState>(['failed', 'not_configured', 'unknown'])(
    'is read-only for the %s playbook state',
    (playbook) => {
      expect(isApprovalSettingsReadOnly(info({ playbook }))).toBe(true);
    }
  );

  it('is read-only before the settings have been read', () => {
    expect(isApprovalSettingsReadOnly(null)).toBe(true);
  });
});

describe('changeApproval', () => {
  const before = info({ plansRequireApproval: true });
  const after = info({ plansRequireApproval: false });
  const lost = new Error('the reply was lost');
  const gives = (value: ApprovalSettingsInfo) => () => Promise.resolve(value);
  const fails = (error: Error) => () => Promise.reject(error);

  it('takes what the daemon answered, without reading again', async () => {
    const read = fails(new Error('read again'));

    expect(await changeApproval(gives(after), read)).toEqual({ info: after, failure: null });
  });

  it.each([
    ['was made although its reply was lost', after],
    ['was not made', before],
  ])('tells what is in force after a failed change that %s', async (_what, inForce) => {
    expect(await changeApproval(fails(lost), gives(inForce))).toEqual({
      info: inForce,
      failure: { error: lost },
    });
  });

  it('knows nothing when that cannot be read either', async () => {
    expect(await changeApproval(fails(lost), fails(new Error('no daemon')))).toEqual({
      info: null,
      failure: { error: lost },
    });
  });
});

describe('approvalUpdateFailure', () => {
  const reason = sanitizeForDisplay('the playbook could not be written');

  it.each(['close_window', 'a_newer_tool'])('names the row of %s and the reason', (tool) => {
    const name = approvalToolRows(info({ tools: [setting(tool, false)] }))[0]?.name;
    const line: string = approvalUpdateFailure(approvalToolName(tool), reason, false);

    expect(line).toContain(text(name));
    expect(line).toContain(reason);
  });

  it('says whether what is in force now is known', () => {
    const name = approvalToolName('close_window');

    expect(approvalUpdateFailure(name, reason, true)).not.toBe(
      approvalUpdateFailure(name, reason, false)
    );
  });
});

/**
 * The Integrations section's state line for a registration whose arguments differ
 * (`differs_in` names `args`): its own English phrase, not the per-key
 * template, which would print the wire token as a word.
 */
describe('the registration state that names differing arguments', () => {
  it('words differing arguments in a phrase of their own', () => {
    const templated = settings
      .integrationDiffersIn(sanitizeForDisplay('some_key'))
      .replace('some_key', 'args');

    expect(settings.integrationDiffersIn(sanitizeForDisplay('args'))).not.toBe(templated);
    expect(settings.integrationDiffersIn(sanitizeForDisplay('args'))).not.toMatch(/\bargs\b/);
  });
});
