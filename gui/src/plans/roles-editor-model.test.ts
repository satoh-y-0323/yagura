/**
 * The default role RolesEditor keeps: it follows the rows, so a default whose
 * row is gone is dropped before the table is saved. Also the note on a role
 * whose profile cannot take its task's instruction at launch. Also what a row's
 * prompt field reads and shows, and what a save of the table sends for the prompts.
 * Measured as pure functions so the property holds independent of Svelte's
 * reactivity, which this project's `environment: 'node'` vitest config cannot
 * exercise.
 */
import { describe, expect, it, vi } from 'vitest';

import { foldExternalText, formatCommandLine, sanitizeForDisplay } from '../display/untrusted-text';
import type {
  PromptCarry,
  RoleDetail,
  RoleEntry,
  RoleInfo,
  RolePromptSummary,
  RolePromptUnreadableReason,
  RoleTable,
} from '../ipc/plan-boundary';
import type { ProfileEntry, ProfileLimit } from '../ipc/session-client';
import { describeBoundaryNotice } from '../notices/boundary-notice';
import { keyedRows, keyedValues, type KeyedRow } from '../settings/keyed-rows';
import {
  draftValue,
  emptySettingsDrafts,
  putDraft,
  rolesDraftKey,
  settleDraft,
  unsavedSummary,
  type RoleDraftRow,
} from '../settings/settings-drafts';
import {
  chosenRoleIn,
  newWindowRoleOffer,
  ROLES_UNREAD,
  rolesReadFailed,
  rolesReadSucceeded,
  defaultRoleAfterEdit,
  editedRoleRows,
  openRolePromptField,
  roleDraftRows,
  roleLaunchNote,
  rolePromptBytes,
  rolePromptCarries,
  rolePromptCounter,
  rolePromptMark,
  rolePromptNote,
  rolePromptOverLimit,
  rolePromptRowMark,
  rolePromptSaveBlock,
  rolePromptUnreadableLine,
  rolePromptWaits,
  rolePromptWrites,
  roleSummary,
  saveRoleTable,
  type RoleSavePorts,
} from './roles-editor-model';

/** A role row as a draft holds it: loaded under its own name, with no prompt field opened. */
function draftRow(name: string, overrides: Partial<RoleDraftRow> = {}): RoleDraftRow {
  return {
    name,
    profile: 'codex-cli',
    model: '',
    effort: '',
    loadedName: name,
    prompt: null,
    ...overrides,
  };
}

/** A prompt field opened on `text` that has not been edited. */
function openedOn(text: string): NonNullable<RoleDraftRow['prompt']> {
  return { base: text, text, unreadable: null };
}

/** `row` with the text of its prompt field typed over; the field is opened on `base` when it was not open. */
function typed(row: RoleDraftRow, text: string, base = ''): RoleDraftRow {
  return { ...row, prompt: { ...(row.prompt ?? openedOn(base)), text } };
}

describe('roleDraftRows', () => {
  it('remembers under which name each row was loaded and opens no prompt field', () => {
    const rows = roleDraftRows([
      { name: 'review', profile: 'codex-cli', model: null, effort: null },
      { name: 'implement', profile: 'claude-code', model: 'opus', effort: 'high' },
    ]);

    expect(rows.map((row) => [row.name, row.loadedName, row.prompt])).toEqual([
      ['review', 'review', null],
      ['implement', 'implement', null],
    ]);
  });

  it('rebuilt from the table a save answered with, names a renamed row by its new name', () => {
    // After a successful save the draft is made again from the answer, so the
    // next save carries nothing for a row that was renamed in this one.
    const saved = roleDraftRows([{ name: 'b', profile: 'codex-cli', model: null, effort: null }]);

    expect(saved[0]?.loadedName).toBe('b');
    expect(rolePromptCarries(saved)).toEqual([]);
  });

  // A role the daemon stores without a model or an effort is edited as blank fields.
  it('lets a table that arrives end a draft reading the same, and only that one', () => {
    const stored: RoleEntry[] = [
      { name: 'review', profile: 'codex-cli', model: null, effort: null },
      { name: 'implement', profile: 'claude-code', model: 'opus', effort: 'high' },
    ];
    const edited: RoleDraftRow[] = [
      draftRow('review', { profile: 'codex-cli' }),
      draftRow('implement', { profile: 'claude-code', model: 'opus', effort: 'high' }),
    ];
    const before = { rows: keyedRows(edited.slice(0, 1)), defaultRole: null };
    const arrived = { rows: keyedRows(roleDraftRows(stored)), defaultRole: 'review' };
    const key = rolesDraftKey();

    const same = putDraft(
      emptySettingsDrafts(),
      key,
      { rows: keyedRows(edited), defaultRole: 'review' },
      before
    );
    const other = putDraft(
      emptySettingsDrafts(),
      key,
      {
        rows: keyedRows([...edited, draftRow('test', { loadedName: null })]),
        defaultRole: 'review',
      },
      before
    );

    expect(draftValue(settleDraft(same, key, arrived), key)).toBeNull();
    expect(unsavedSummary(settleDraft(same, key, arrived)).any).toBe(false);
    expect(draftValue(settleDraft(other, key, arrived), key)).not.toBeNull();
  });
});

describe('defaultRoleAfterEdit', () => {
  const rows = [{ name: 'review' }, { name: 'implement' }];

  it('keeps the default role while its row is still in the table', () => {
    expect(defaultRoleAfterEdit('review', rows)).toBe('review');
    expect(defaultRoleAfterEdit('implement', rows)).toBe('implement');
  });

  it('clears the default role once its row is deleted', () => {
    expect(defaultRoleAfterEdit('review', [{ name: 'implement' }])).toBeNull();
    expect(defaultRoleAfterEdit('review', [])).toBeNull();
  });

  it('clears the default role once its row is renamed to another name', () => {
    const renamed = [{ name: 'reviewer' }, { name: 'implement' }];
    expect(defaultRoleAfterEdit('review', renamed)).toBeNull();
  });

  it('leaves no default role as none', () => {
    expect(defaultRoleAfterEdit(null, rows)).toBeNull();
  });
});

function launchProfile(
  id: string,
  limits: ProfileLimit['capability'][],
  takesRole = true
): ProfileEntry {
  return {
    id,
    displayId: sanitizeForDisplay(id),
    displayName: sanitizeForDisplay(`${id} name`),
    displayDetection: null,
    displayDetectionWarning: null,
    cwd: null,
    displayCommand: formatCommandLine([id]),
    available: true,
    reason: null,
    unavailableKind: null,
    guidance: null,
    model: null,
    effort: null,
    enabled: true,
    takesRole,
    takesLaunchPrompt: true,
    limits: limits.map((capability) => ({
      capability,
      reason: foldExternalText(`the ${capability} cannot pass a .cmd file unchanged`),
      guidance: {
        text: foldExternalText('Use the WSL profile.'),
        command: null,
        displayCommand: null,
        url: null,
        displayUrl: null,
      },
    })),
  };
}

describe('roleLaunchNote', () => {
  const profiles = [
    launchProfile('muse-code', ['effort', 'launch_prompt']),
    launchProfile('effort-only', ['effort']),
    launchProfile('claude-code', []),
  ];

  it("notes a role whose profile cannot take the task's instruction at launch", () => {
    const note = roleLaunchNote(profiles, 'muse-code');

    expect(note).not.toBeNull();
    expect(note?.length).toBeGreaterThan(0);
  });

  it('notes nothing for a profile whose limits leave the launch instruction alone', () => {
    expect(roleLaunchNote(profiles, 'effort-only')).toBeNull();
    expect(roleLaunchNote(profiles, 'claude-code')).toBeNull();
  });

  it('notes nothing for a row with no profile yet or one the list does not hold', () => {
    expect(roleLaunchNote(profiles, '')).toBeNull();
    expect(roleLaunchNote(profiles, 'gone')).toBeNull();
  });
});

describe('the size of a prompt', () => {
  it('counts UTF-8 bytes, not characters', () => {
    expect(rolePromptBytes('')).toBe(0);
    expect(rolePromptBytes('abc')).toBe(3);
    expect(rolePromptBytes('é')).toBe(2);
    expect(rolePromptBytes('あ')).toBe(3);
    expect(rolePromptBytes('😀')).toBe(4);
  });

  it('counts a line break as the one byte it is saved as, however the text was typed', () => {
    expect(rolePromptBytes('a\r\nb')).toBe(3);
    expect(rolePromptBytes('a\r\n\r\nb')).toBe(4);
    expect(rolePromptBytes('a\rb')).toBe(3);
    expect(rolePromptBytes('a\nb')).toBe(3);
  });

  it('is over the limit from one byte past it, not at it', () => {
    expect(rolePromptOverLimit('x'.repeat(16_384))).toBe(false);
    expect(rolePromptOverLimit('x'.repeat(16_385))).toBe(true);
    expect(rolePromptOverLimit('\r\n'.repeat(10_000))).toBe(false);
  });

  it('is shown beside the limit with the thousands grouped', () => {
    expect(rolePromptCounter('x'.repeat(1842))).toBe('1,842 / 16,384 bytes');
    expect(rolePromptCounter('')).toBe('0 / 16,384 bytes');
  });
});

describe('rolePromptSaveBlock: a prompt over the limit cannot be saved', () => {
  const LIMIT = 16_384;

  // The limit's boundary and how bytes are counted are measured on rolePromptOverLimit and rolePromptBytes above.
  it('blocks a row whose prompt text is over the limit, and not one that is under it', () => {
    expect(rolePromptSaveBlock([typed(draftRow('a'), 'fine')])).toBeNull();
    expect(rolePromptSaveBlock([typed(draftRow('a'), 'x'.repeat(LIMIT + 1))])).not.toBeNull();
  });

  it('blocks the whole table when any one row is over, whichever row it is', () => {
    const rows = [
      typed(draftRow('a'), 'fine'),
      draftRow('b'),
      typed(draftRow('c'), 'x'.repeat(LIMIT + 1)),
    ];

    expect(rolePromptSaveBlock(rows)).not.toBeNull();
  });

  it('blocks nothing for rows whose prompt field was never opened', () => {
    expect(rolePromptSaveBlock([draftRow('a'), draftRow('b')])).toBeNull();
    expect(rolePromptSaveBlock([])).toBeNull();
  });
});

describe('rolePromptMark: what a folded row says about its prompt', () => {
  const profiles = [launchProfile('codex-cli', []), launchProfile('plain-shell', [], false)];

  it('names the size of a prompt that was read', () => {
    expect(rolePromptMark({ state: 'present', bytes: 1842 }, profiles, 'codex-cli')).toBe('1.8 KB');
  });

  it('says a prompt is waiting when its file waits in roles/removed/ to be moved into place', () => {
    expect(rolePromptMark({ state: 'waiting' }, profiles, 'codex-cli')).toBe('Waiting');
  });

  it('says there is no prompt when there is no file', () => {
    expect(rolePromptMark({ state: 'absent' }, profiles, 'codex-cli')).toBe('No prompt');
  });

  it.each<RolePromptUnreadableReason>(['io', 'too_large', 'not_utf8', 'empty', 'forbidden_char'])(
    "says it can't be read, whatever the reason (%s)",
    (reason) => {
      expect(rolePromptMark({ state: 'unreadable', reason }, profiles, 'codex-cli')).toBe(
        "Can't read"
      );
    }
  );

  it('says the prompt is not read when the row profile gives its windows no way to read it, before anything else', () => {
    const states: RolePromptSummary[] = [
      { state: 'absent' },
      { state: 'present', bytes: 1842 },
      { state: 'unreadable', reason: 'io' },
      { state: 'waiting' },
    ];
    for (const state of states) {
      expect(rolePromptMark(state, profiles, 'plain-shell')).toBe('Not read');
    }
  });

  it('does not say it for a profile the list does not hold or a row with none yet', () => {
    expect(rolePromptMark({ state: 'absent' }, profiles, 'gone')).toBe('No prompt');
    expect(rolePromptMark({ state: 'absent' }, profiles, '')).toBe('No prompt');
  });

  describe('rolePromptRowMark: the mark of a row, from its open field or else the saved table', () => {
    const row = draftRow('review');
    const saved = (prompt: RolePromptSummary) => [{ name: 'review', prompt }];

    it('reads the saved table for the name the row was saved under while its field is closed', () => {
      expect(
        rolePromptRowMark(row, null, saved({ state: 'present', bytes: 1842 }), profiles)
      ).toEqual({
        text: '1.8 KB',
        tone: 'on',
        isNone: false,
      });
      expect(rolePromptRowMark(row, null, saved({ state: 'absent' }), profiles)).toEqual({
        text: 'No prompt',
        tone: 'plain',
        isNone: true,
      });
      expect(
        rolePromptRowMark(row, null, saved({ state: 'unreadable', reason: 'io' }), profiles)
      ).toEqual({ text: "Can't read", tone: 'warn', isNone: false });
      expect(rolePromptRowMark(row, null, saved({ state: 'waiting' }), profiles)).toEqual({
        text: 'Waiting',
        tone: 'warn',
        isNone: false,
      });
    });

    it('follows a renamed row to the name it was saved under', () => {
      const renamed = draftRow('renamed', { loadedName: 'review' });

      expect(
        rolePromptRowMark(renamed, null, saved({ state: 'present', bytes: 1842 }), profiles).text
      ).toBe('1.8 KB');
    });

    it('says there is no prompt for a row the saved table does not hold', () => {
      expect(rolePromptRowMark(draftRow('new', { loadedName: null }), null, [], profiles)).toEqual({
        text: 'No prompt',
        tone: 'plain',
        isNone: true,
      });
      expect(
        rolePromptRowMark(
          row,
          null,
          [{ name: 'other', prompt: { state: 'present', bytes: 9 } }],
          profiles
        )
      ).toEqual({
        text: 'No prompt',
        tone: 'plain',
        isNone: true,
      });
    });

    it('reads the open field over the saved table: its size, or none once emptied', () => {
      const saved1842 = saved({ state: 'present', bytes: 1842 });

      expect(rolePromptRowMark(row, openedOn('x'.repeat(2048)), saved1842, profiles)).toEqual({
        text: '2.0 KB',
        tone: 'on',
        isNone: false,
      });
      expect(rolePromptRowMark(row, openedOn(''), saved1842, profiles)).toEqual({
        text: 'No prompt',
        tone: 'plain',
        isNone: true,
      });
    });

    it('keeps an unreadable file unreadable until something is typed over it', () => {
      const unreadable = { base: '', text: '', unreadable: 'io' as const };

      expect(rolePromptRowMark(row, unreadable, [], profiles)).toEqual({
        text: "Can't read",
        tone: 'warn',
        isNone: false,
      });
      expect(rolePromptRowMark(row, { ...unreadable, text: 'new' }, [], profiles)).toEqual({
        text: '3 B',
        tone: 'on',
        isNone: false,
      });
    });

    // The saved table is not updated by opening a field, but get_role settles the move first:
    // a body it read is in place, so the older table's `waiting` no longer holds.
    it('stops saying waiting once the open field was read from a body, and keeps saying it while nothing was read', () => {
      const waiting = saved({ state: 'waiting' });
      const waits = (prompt: RoleDraftRow['prompt']) => ({
        mark: rolePromptRowMark(row, prompt, waiting, profiles).text,
        line: rolePromptWaits(row, prompt, waiting),
      });

      expect(waits(null)).toEqual({ mark: 'Waiting', line: true });
      expect(waits(openedOn(''))).toEqual({ mark: 'Waiting', line: true });
      expect(waits(openedOn('body'))).toEqual({ mark: '4 B', line: false });
      expect(waits({ base: '', text: '', unreadable: 'io' })).toEqual({
        mark: "Can't read",
        line: true,
      });
    });

    it('says not read, drawn plain, for a profile that gives no way to read a role, before any state', () => {
      const shell = draftRow('review', { profile: 'plain-shell' });
      const states: RolePromptSummary[] = [
        { state: 'absent' },
        { state: 'present', bytes: 1842 },
        { state: 'unreadable', reason: 'io' },
      ];

      for (const state of states) {
        expect(rolePromptRowMark(shell, null, saved(state), profiles)).toEqual({
          text: 'Not read',
          tone: 'plain',
          isNone: false,
        });
      }
      expect(rolePromptRowMark(shell, openedOn('abc'), [], profiles)).toEqual({
        text: 'Not read',
        tone: 'plain',
        isNone: false,
      });
    });
  });
});

describe('roleSummary: what a closed row says the role gives', () => {
  const profiles = [launchProfile('codex-cli', [])];
  const name = profiles[0]?.displayName;

  it.each([
    {
      row: { profile: '', model: 'big', effort: 'high' },
      expected: 'Has no CLI yet; choose one in its fields.',
    },
    {
      row: { profile: 'codex-cli', model: '', effort: '' },
      expected: `Opens its windows with ${name}.`,
    },
    {
      row: { profile: 'codex-cli', model: 'big', effort: 'high' },
      expected: `Opens its windows with ${name} · big · high.`,
    },
    {
      row: { profile: 'gone', model: '', effort: 'high' },
      expected: 'Opens its windows with gone · high.',
    },
  ])('$expected', ({ row, expected }) => {
    expect(roleSummary(profiles, row)).toBe(expected);
  });
});

describe('editedRoleRows: the rows a page opened again shows open', () => {
  const saved = { rows: keyedRows([draftRow('owner'), draftRow('tester')]), defaultRole: null };
  const [owner, tester] = saved.rows;

  it('is empty while the draft reads as the saved table', () => {
    expect(editedRoleRows(saved, saved).size).toBe(0);
  });

  it('holds a new row and an edited one, and not the one left as it was', () => {
    if (owner === undefined || tester === undefined) throw new Error('two rows were saved');
    const edited = { ...tester, value: { ...tester.value, model: 'big' } };
    const added = { id: 'new', value: draftRow('', { loadedName: null }) };
    const draft = { rows: [owner, edited, added], defaultRole: null };

    expect([...editedRoleRows(draft, saved)]).toEqual([tester.id, 'new']);
  });
});

describe('rolePromptNote: the one line above the field of a row whose profile cannot give its windows a role', () => {
  const profiles = [launchProfile('codex-cli', []), launchProfile('plain-shell', [], false)];

  it('says the windows of the profile may never see the prompt, and where to go', () => {
    expect(rolePromptNote(profiles, 'plain-shell')).toBe(
      "Windows of this profile may never see this prompt: it doesn't set up yagura's MCP for them. Pick a launch profile that does, or keep this text for later."
    );
  });

  it('notes nothing for a profile that gives its windows a way to read the role', () => {
    expect(rolePromptNote(profiles, 'codex-cli')).toBeNull();
  });

  it('notes nothing for a profile the list does not hold, nor for a row with none yet', () => {
    expect(rolePromptNote(profiles, 'gone')).toBeNull();
    expect(rolePromptNote(profiles, '')).toBeNull();
  });
});

describe('rolePromptUnreadableLine: why a prompt file could not be read, by kind', () => {
  const REASONS: RolePromptUnreadableReason[] = [
    'io',
    'too_large',
    'not_utf8',
    'empty',
    'forbidden_char',
  ];
  const tester = sanitizeForDisplay('tester');

  it('says a file over the limit cannot be read and that saving moves it aside', () => {
    expect(rolePromptUnreadableLine(tester, 'too_large')).toBe(
      'roles/tester.md is larger than 16,384 bytes, so windows with this role get no prompt. Saving here moves it to roles/removed/ first.'
    );
  });

  it.each(REASONS)('names the file and what saving does, for the reason %s', (reason) => {
    const line = rolePromptUnreadableLine(tester, reason);

    expect(line).toContain('roles/tester.md');
    expect(line).toContain('windows with this role get no prompt');
    expect(line).toContain('Saving here moves it to roles/removed/ first.');
  });

  it('gives each kind a sentence of its own', () => {
    const lines = REASONS.map((reason) => rolePromptUnreadableLine(tester, reason));

    expect(new Set(lines).size).toBe(REASONS.length);
  });

  it('writes out the hidden characters of the name rather than passing them on', () => {
    const odd = sanitizeForDisplay('te\u202Ester');

    expect(rolePromptUnreadableLine(odd, 'io')).toContain('roles/te\\u{202E}ster.md');
  });
});

// The names below (rolePromptWaitingLine, roleSaveNotices, RoleSaveResult.movedAside) are
// not fixed by any design line; they are read inside each test so a different name fails only that test.
describe('the line above the field of a row whose prompt is waiting', () => {
  it('says where the text is, why it is not in place yet, and what saving does to it', async () => {
    const model = (await import('./roles-editor-model')) as unknown as {
      rolePromptWaitingLine: (name: ReturnType<typeof sanitizeForDisplay>) => string;
    };

    expect(model.rolePromptWaitingLine(sanitizeForDisplay('tester'))).toBe(
      "This role's prompt is still in roles/removed/: it couldn't be moved to roles/tester.md, perhaps because another program has the file open. yagura moves it the next time it reads the roles. Saving here keeps that text in roles/removed/."
    );
  });

  it('writes out the hidden characters of the name rather than passing them on', async () => {
    const model = (await import('./roles-editor-model')) as unknown as {
      rolePromptWaitingLine: (name: ReturnType<typeof sanitizeForDisplay>) => string;
    };

    expect(model.rolePromptWaitingLine(sanitizeForDisplay('te‮ster'))).toContain(
      'roles/te\\u{202E}ster.md'
    );
  });
});

describe('openRolePromptField: a field is read under the name the row was loaded with', () => {
  function detail(prompt: RoleDetail['prompt']): RoleDetail {
    return {
      role: { name: 'whatever', profile: 'codex-cli', model: null, effort: null },
      prompt,
      moved_aside: false,
    };
  }

  function getRoleReturning(prompt: RoleDetail['prompt']) {
    return vi.fn<(name: string) => Promise<RoleDetail>>(() => Promise.resolve(detail(prompt)));
  }

  it('reads a renamed row under the name it was loaded with, not its new name', async () => {
    const getRole = getRoleReturning({ state: 'absent' });

    await openRolePromptField(getRole, draftRow('b', { loadedName: 'a' }));

    expect(getRole.mock.calls).toEqual([['a']]);
  });

  it('opens on the text that was read, which is also what a later edit is measured against', async () => {
    const getRole = getRoleReturning({ state: 'present', text: 'Done when it ships.' });

    const opening = await openRolePromptField(getRole, draftRow('a'));

    expect(opening).toEqual({
      kind: 'opened',
      prompt: { base: 'Done when it ships.', text: 'Done when it ships.', unreadable: null },
    });
  });

  it('opens an empty field on a role that has no prompt file', async () => {
    const opening = await openRolePromptField(getRoleReturning({ state: 'absent' }), draftRow('a'));

    expect(opening).toEqual({ kind: 'opened', prompt: { base: '', text: '', unreadable: null } });
  });

  it.each<RolePromptUnreadableReason>(['io', 'too_large', 'not_utf8', 'empty', 'forbidden_char'])(
    'opens an empty field that remembers why the file could not be read (%s)',
    async (reason) => {
      const getRole = getRoleReturning({ state: 'unreadable', reason });

      const opening = await openRolePromptField(getRole, draftRow('a'));

      expect(opening).toEqual({
        kind: 'opened',
        prompt: { base: '', text: '', unreadable: reason },
      });
    }
  );

  it('does not ask the daemon about a row added in this draft, and opens it empty', async () => {
    const getRole = getRoleReturning({ state: 'absent' });

    const opening = await openRolePromptField(getRole, draftRow('fresh', { loadedName: null }));

    expect(getRole).not.toHaveBeenCalled();
    expect(opening).toEqual({ kind: 'opened', prompt: { base: '', text: '', unreadable: null } });
  });

  it('reads the renamed row under its old name and not the new row that took that name', async () => {
    const getRole = getRoleReturning({ state: 'present', text: 'old a' });
    const renamed = draftRow('b', { loadedName: 'a' });
    const added = draftRow('a', { loadedName: null });

    await openRolePromptField(getRole, renamed);
    await openRolePromptField(getRole, added);

    expect(getRole.mock.calls).toEqual([['a']]);
  });

  it('leaves the field closed when the daemon refuses, handing the failure back', async () => {
    const failure = new Error('the role is gone');
    const getRole = vi.fn<(name: string) => Promise<RoleDetail>>(() => Promise.reject(failure));

    const opening = await openRolePromptField(getRole, draftRow('a'));

    expect(opening).toEqual({ kind: 'failed', error: failure });
  });
});

describe('rolePromptCarries: the prompts that follow a renamed row', () => {
  it('names, for each renamed row, the name it was loaded under and the name it has now', () => {
    const rows = [draftRow('b', { loadedName: 'a' }), draftRow('d', { loadedName: 'c' })];

    expect(rolePromptCarries(rows)).toEqual<PromptCarry[]>([
      { from: 'a', to: 'b' },
      { from: 'c', to: 'd' },
    ]);
  });

  it('includes a renamed row whose prompt field was never opened, and one whose prompt cannot be read', () => {
    const unread = draftRow('b', { loadedName: 'a' });
    const unreadable = draftRow('d', {
      loadedName: 'c',
      prompt: { base: '', text: '', unreadable: 'too_large' },
    });

    expect(rolePromptCarries([unread, unreadable])).toEqual([
      { from: 'a', to: 'b' },
      { from: 'c', to: 'd' },
    ]);
  });

  it('includes a renamed row whose text was also edited: the file moves, then the new text is written', () => {
    const row = typed(draftRow('b', { loadedName: 'a' }), 'new', 'old');

    expect(rolePromptCarries([row])).toEqual([{ from: 'a', to: 'b' }]);
  });

  it('leaves out a row that kept its name, a row added in this draft, and a row that was deleted', () => {
    const kept = draftRow('keep');
    const added = draftRow('fresh', { loadedName: null });

    // A deleted row is no longer among the rows; only these two remain to be asked about.
    expect(rolePromptCarries([kept, added])).toEqual([]);
    expect(rolePromptCarries([])).toEqual([]);
  });

  it('carries each side of two names swapped', () => {
    const rows = [draftRow('b', { loadedName: 'a' }), draftRow('a', { loadedName: 'b' })];

    expect(rolePromptCarries(rows)).toEqual([
      { from: 'a', to: 'b' },
      { from: 'b', to: 'a' },
    ]);
  });

  it('carries nothing for a row renamed back to the name it was loaded under', () => {
    expect(rolePromptCarries([draftRow('a', { loadedName: 'a' })])).toEqual([]);
  });
});

describe('rolePromptWrites: the prompts a save writes after the table', () => {
  it('writes nothing for rows whose prompt field was never opened or was opened and left as it was', () => {
    const rows = [draftRow('a'), draftRow('b', { prompt: openedOn('kept as is') })];

    expect(rolePromptWrites(rows)).toEqual([]);
  });

  it('writes the typed text of a row whose text changed, under the name the row has now', () => {
    const row = typed(draftRow('b', { loadedName: 'a' }), 'new text', 'old text');

    expect(rolePromptWrites([row])).toEqual([{ name: 'b', text: 'new text', seen: 'old text' }]);
  });

  it('writes only the rows that changed, in row order', () => {
    const rows = [
      typed(draftRow('a'), 'first', ''),
      draftRow('b', { prompt: openedOn('same') }),
      typed(draftRow('c'), 'third', ''),
    ];

    expect(rolePromptWrites(rows)).toEqual([
      { name: 'a', text: 'first', seen: null },
      { name: 'c', text: 'third', seen: null },
    ]);
  });

  it('deletes the prompt of a row whose field was emptied, by writing null', () => {
    const row = typed(draftRow('a'), '', 'was here');

    expect(rolePromptWrites([row])).toEqual([{ name: 'a', text: null, seen: 'was here' }]);
  });

  it('writes nothing for a field typed into and then taken back to what it was', () => {
    expect(
      rolePromptWrites([
        typed(draftRow('a'), 'edited', 'orig'),
        typed(draftRow('b'), 'orig', 'orig'),
      ])
    ).toEqual([{ name: 'a', text: 'edited', seen: 'orig' }]);
  });

  it('leaves an unreadable file alone until something is written over it', () => {
    const untouched = draftRow('a', { prompt: { base: '', text: '', unreadable: 'too_large' } });
    const replaced = draftRow('b', { prompt: { base: '', text: 'fresh', unreadable: 'not_utf8' } });

    expect(rolePromptWrites([untouched, replaced])).toEqual([
      { name: 'b', text: 'fresh', seen: null },
    ]);
  });

  it('writes the text of a row added in this draft under its name, and nothing for one left empty', () => {
    const filled = typed(draftRow('fresh', { loadedName: null }), 'hello', '');
    const empty = draftRow('blank', { loadedName: null, prompt: openedOn('') });

    expect(rolePromptWrites([filled, empty])).toEqual([
      { name: 'fresh', text: 'hello', seen: null },
    ]);
  });

  it('never writes under the old name of a renamed row, and a deleted row is not asked about at all', () => {
    const renamed = typed(draftRow('b', { loadedName: 'a' }), '', 'old');

    const writes = rolePromptWrites([renamed]);

    expect(writes.map((write) => write.name)).toEqual(['b']);
    expect(rolePromptWrites([])).toEqual([]);
  });
});

describe('saveRoleTable: the table first, then the prompts that changed', () => {
  const TABLE: RoleEntry[] = [
    { name: 'b', profile: 'codex-cli', model: null, effort: null },
    { name: 'c', profile: 'codex-cli', model: null, effort: null },
  ];

  function infoOf(entry: RoleEntry, prompt: RolePromptSummary = { state: 'absent' }): RoleInfo {
    return { ...entry, displayName: sanitizeForDisplay(entry.name), prompt };
  }

  /** Ports that record every call in `log`, answering a table save with the rows it was sent. */
  function ports(log: string[], saved: Record<string, RolePromptSummary> = {}) {
    const saveRoles = vi.fn<RoleSavePorts['saveRoles']>((roles, defaultRole) => {
      log.push('save_roles');
      const answer: RoleTable = {
        roles: roles.map((entry) => infoOf(entry, saved[entry.name])),
        default_role: defaultRole,
      };
      return Promise.resolve(answer);
    });
    const saveRolePrompt = vi.fn<RoleSavePorts['saveRolePrompt']>((name, text) => {
      log.push(`save_role_prompt ${name}`);
      const prompt: RoleDetail['prompt'] =
        text === null ? { state: 'absent' } : { state: 'present', text };
      return Promise.resolve({
        role: { name, profile: 'codex-cli', model: null, effort: null },
        prompt,
        moved_aside: false,
      });
    });
    return { saveRoles, saveRolePrompt };
  }

  it('saves the table with the carries before it writes any prompt', async () => {
    const log: string[] = [];
    const port = ports(log);
    const rows = [
      typed(draftRow('b', { loadedName: 'a' }), 'new b', 'old b'),
      typed(draftRow('c'), 'new c', ''),
    ];

    await saveRoleTable(port, { table: TABLE, defaultRole: 'c', rows });

    expect(log).toEqual(['save_roles', 'save_role_prompt b', 'save_role_prompt c']);
    expect(port.saveRoles).toHaveBeenCalledWith(TABLE, 'c', [{ from: 'a', to: 'b' }]);
    // Each write carries the text its field was opened on (a renamed row's
    // was read under its old name); a field opened on nothing carries null.
    expect(port.saveRolePrompt.mock.calls).toEqual([
      ['b', 'new b', 'old b'],
      ['c', 'new c', null],
    ]);
  });

  it('writes no prompt when no text changed, and sends no delete for a renamed row’s old name', async () => {
    const log: string[] = [];
    const port = ports(log);
    const rows = [draftRow('b', { loadedName: 'a' }), draftRow('c', { prompt: openedOn('x') })];

    await saveRoleTable(port, { table: TABLE, defaultRole: null, rows });

    expect(log).toEqual(['save_roles']);
  });

  it('writes nothing when the table is refused, and hands the refusal on', async () => {
    const log: string[] = [];
    const port = ports(log);
    const refusal = new Error('the table was refused');
    port.saveRoles.mockImplementation(() => Promise.reject(refusal));
    const rows = [typed(draftRow('b'), 'text', '')];

    await expect(saveRoleTable(port, { table: TABLE, defaultRole: null, rows })).rejects.toBe(
      refusal
    );

    expect(port.saveRolePrompt).not.toHaveBeenCalled();
  });

  it('answers with the table the daemon stored and each row’s prompt as it stands after the writes', async () => {
    const log: string[] = [];
    const port = ports(log, {
      b: { state: 'present', bytes: 99 },
      c: { state: 'unreadable', reason: 'too_large' },
    });
    const rows = [typed(draftRow('b'), 'héllo', 'old'), draftRow('c')];

    const result = await saveRoleTable(port, { table: TABLE, defaultRole: null, rows });

    expect(result.failures).toEqual([]);
    expect(result.table.roles.map((role) => [role.name, role.prompt])).toEqual([
      ['b', { state: 'present', bytes: 6 }],
      ['c', { state: 'unreadable', reason: 'too_large' }],
    ]);
  });

  it('shows a prompt that was deleted as none', async () => {
    const port = ports([], { b: { state: 'present', bytes: 5 } });

    const result = await saveRoleTable(port, {
      table: TABLE,
      defaultRole: null,
      rows: [typed(draftRow('b'), '', 'hello')],
    });

    expect(result.table.roles[0]?.prompt).toEqual({ state: 'absent' });
  });

  it('keeps the table that was stored when a prompt could not be written, and tells which one', async () => {
    const log: string[] = [];
    const port = ports(log);
    const failure = new Error('the file is held open');
    port.saveRolePrompt.mockImplementation((name, text) => {
      log.push(`save_role_prompt ${name}`);
      if (name === 'b') {
        return Promise.reject(failure);
      }
      return Promise.resolve({
        role: { name, profile: 'codex-cli', model: null, effort: null },
        prompt: text === null ? { state: 'absent' } : { state: 'present', text },
        moved_aside: false,
      });
    });
    const rows = [typed(draftRow('b'), 'one', ''), typed(draftRow('c'), 'two', '')];

    const result = await saveRoleTable(port, { table: TABLE, defaultRole: null, rows });

    expect(result.failures).toEqual([{ name: 'b', error: failure }]);
    expect(result.table.roles.map((role) => role.name)).toEqual(['b', 'c']);
    expect(result.table.roles[1]?.prompt).toEqual({ state: 'present', bytes: 3 });
    expect(log).toEqual(['save_roles', 'save_role_prompt b', 'save_role_prompt c']);
  });

  async function saveMovingAside(asideFor: string[]) {
    const port = ports([]);
    port.saveRolePrompt.mockImplementation((name, text) =>
      Promise.resolve({
        role: { name, profile: 'codex-cli', model: null, effort: null },
        prompt: text === null ? { state: 'absent' } : { state: 'present', text },
        moved_aside: asideFor.includes(name),
      })
    );
    const rows = [typed(draftRow('b'), 'one', 'seen'), typed(draftRow('c'), 'two', 'seen')];
    return saveRoleTable(port, { table: TABLE, defaultRole: null, rows });
  }

  it('lists the rows whose earlier text the daemon moved aside, and no other', async () => {
    const result = (await saveMovingAside(['c'])) as unknown as { movedAside: string[] };
    const none = (await saveMovingAside([])) as unknown as { movedAside: string[] };

    expect(result.movedAside).toEqual(['c']);
    expect(none.movedAside).toEqual([]);
  });

  it('says in a warning that a prompt waits to be moved, naming the row and where the text is', async () => {
    const model = (await import('./roles-editor-model')) as unknown as {
      roleSaveNotices: (
        result: Awaited<ReturnType<typeof saveRoleTable>>
      ) => { tone: string; title: string; detail: string | null }[];
    };
    const port = ports([], { c: { state: 'waiting' } });
    const result = await saveRoleTable(port, {
      table: TABLE,
      defaultRole: null,
      rows: [draftRow('b'), draftRow('c')],
    });

    expect(model.roleSaveNotices(result)).toEqual([
      {
        tone: 'warning',
        title: 'Saved the roles. The prompt of c is waiting to be moved.',
        detail:
          "It's in roles/removed/ and couldn't be moved to roles/c.md, perhaps because another program has the file open. yagura moves it the next time it reads the roles.",
      },
    ]);
  });

  it('says in an info notice that the text found in the way was moved aside and nothing was deleted', async () => {
    const model = (await import('./roles-editor-model')) as unknown as {
      roleSaveNotices: (
        result: unknown
      ) => { tone: string; title: string; detail: string | null }[];
    };
    const result = await saveMovingAside(['b']);

    expect(model.roleSaveNotices(result)).toEqual([
      {
        tone: 'info',
        title: 'Saved the prompt for b.',
        detail:
          'roles/b.md had changed since you opened it, so the earlier text was moved to roles/removed/. Nothing was deleted.',
      },
    ]);
  });

  it('says nothing when no prompt waits and none was moved aside', async () => {
    const model = (await import('./roles-editor-model')) as unknown as {
      roleSaveNotices: (result: unknown) => unknown[];
    };

    expect(model.roleSaveNotices(await saveMovingAside([]))).toEqual([]);
  });
});

describe('rowsAfterRoleSave: the draft that is left once save_roles succeeded (DC-AM-002)', () => {
  type Rows = readonly KeyedRow<RoleDraftRow>[];
  type Failure = { name: string };

  // The function is named inside the tests, so a missing export fails only these.
  async function settle(current: Rows, sent: Rows, failures: readonly Failure[] = []) {
    const model = (await import('./roles-editor-model')) as unknown as {
      rowsAfterRoleSave: (
        current: Rows,
        sent: Rows,
        failures: readonly Failure[]
      ) => KeyedRow<RoleDraftRow>[];
    };
    return model.rowsAfterRoleSave(current, sent, failures);
  }

  const byName = (rows: Rows, name: string) => rows.find((row) => row.value.name === name)?.value;

  it('makes every saved row’s loaded name its saved name: renamed, unchanged and new rows alike', async () => {
    const sent = keyedRows([
      draftRow('b', { loadedName: 'a' }),
      draftRow('c'),
      draftRow('d', { loadedName: null }),
    ]);

    const after = await settle(sent, sent);

    expect(after.map((row) => [row.id, row.value.name, row.value.loadedName])).toEqual(
      sent.map((row) => [row.id, row.value.name, row.value.name])
    );
  });

  it('sends no carry for the old name on the next save, and a rename after the save carries from the saved name', async () => {
    const sent = keyedRows([draftRow('b', { loadedName: 'a' }), draftRow('c')]);

    const after = await settle(sent, sent);

    expect(rolePromptCarries(keyedValues(after))).toEqual([]);
    const renamed = after.map((row) =>
      row.value.name === 'c' ? { ...row, value: { ...row.value, name: 'e' } } : row
    );
    expect(rolePromptCarries(keyedValues(renamed))).toEqual([{ from: 'c', to: 'e' }]);
  });

  it('makes a written prompt the row’s base, so nothing is left to save for it', async () => {
    const sent = keyedRows([
      typed(draftRow('b', { loadedName: 'a' }), 'new b', 'old b'),
      typed(draftRow('c'), '', 'hello'),
    ]);

    const after = await settle(sent, sent);

    expect(byName(after, 'b')?.prompt).toEqual({ base: 'new b', text: 'new b', unreadable: null });
    expect(byName(after, 'c')?.prompt).toEqual({ base: '', text: '', unreadable: null });
    expect(rolePromptWrites(keyedValues(after))).toEqual([]);
  });

  it('leaves a prompt that could not be written as an edit of the draft, writes it again, and carries nothing', async () => {
    const sent = keyedRows([
      typed(draftRow('b', { loadedName: 'a' }), 'new b', 'old b'),
      typed(draftRow('c'), 'new c', 'old c'),
    ]);

    const after = await settle(sent, sent, [{ name: 'b' }]);

    const failed = byName(after, 'b');
    expect(failed?.loadedName).toBe('b');
    expect(failed?.prompt).toEqual({ base: 'old b', text: 'new b', unreadable: null });
    expect(byName(after, 'c')?.prompt).toEqual({ base: 'new c', text: 'new c', unreadable: null });
    expect(rolePromptWrites(keyedValues(after))).toEqual([
      { name: 'b', text: 'new b', seen: 'old b' },
    ]);
    expect(rolePromptCarries(keyedValues(after))).toEqual([]);
  });

  it('keeps an edit made after the save began, whichever field it touched', async () => {
    const sent = keyedRows([
      typed(draftRow('b'), 'new b', 'old b'),
      draftRow('c'),
      draftRow('d', { prompt: openedOn('d text') }),
    ]);
    const current = sent.map((row) => {
      switch (row.value.name) {
        case 'b':
          return { id: row.id, value: typed(row.value, 'new b, then more') };
        case 'c':
          return { id: row.id, value: { ...row.value, profile: 'claude-code', effort: 'high' } };
        default:
          return { id: row.id, value: typed(row.value, 'd text, edited') };
      }
    });

    const after = await settle(current, sent);

    expect(byName(after, 'b')?.prompt).toEqual({
      base: 'new b',
      text: 'new b, then more',
      unreadable: null,
    });
    expect(rolePromptWrites(keyedValues(after))).toEqual([
      { name: 'b', text: 'new b, then more', seen: 'new b' },
      { name: 'd', text: 'd text, edited', seen: 'd text' },
    ]);
    expect(byName(after, 'c')).toMatchObject({ profile: 'claude-code', effort: 'high' });
  });

  it('keeps a row renamed after the save began as a rename from the saved name', async () => {
    const sent = keyedRows([draftRow('b', { loadedName: 'a' }), draftRow('c')]);
    const current = sent.map((row) =>
      row.value.name === 'c' ? { id: row.id, value: { ...row.value, name: 'e' } } : row
    );

    const after = await settle(current, sent);

    expect(byName(after, 'e')?.loadedName).toBe('c');
    expect(byName(after, 'b')?.loadedName).toBe('b');
    expect(rolePromptCarries(keyedValues(after))).toEqual([{ from: 'c', to: 'e' }]);
  });

  it('keeps a row added after the save began as a new row, and drops a row removed after it', async () => {
    const sent = keyedRows([draftRow('b'), draftRow('c')]);
    const kept = sent.filter((row) => row.value.name === 'b');
    const added = keyedRows([draftRow('z', { loadedName: null, profile: 'codex-cli' })]);
    const current = [...kept, ...added];

    const after = await settle(current, sent);

    expect(after.map((row) => row.id)).toEqual(current.map((row) => row.id));
    expect(byName(after, 'z')?.loadedName).toBeNull();
    expect(rolePromptCarries(keyedValues(after))).toEqual([]);
  });

  it('leaves a row whose prompt could not be read, and one that was never opened, as they were', async () => {
    const unreadable = {
      base: '',
      text: '',
      unreadable: 'too_large' as RolePromptUnreadableReason,
    };
    const sent = keyedRows([draftRow('b', { prompt: unreadable }), draftRow('c')]);

    const after = await settle(sent, sent);

    expect(byName(after, 'b')?.prompt).toEqual(unreadable);
    expect(byName(after, 'c')?.prompt).toBeNull();
  });

  it('does not change the rows it is given', async () => {
    const sent = keyedRows([typed(draftRow('b', { loadedName: 'a' }), 'new b', 'old b')]);
    const before = structuredClone(sent);

    await settle(sent, sent, [{ name: 'b' }]);
    await settle(sent, sent);

    expect(sent).toEqual(before);
  });

  it('ends the draft of the table once the table that was saved is stored, so nothing is left to save', async () => {
    const TABLE: RoleEntry[] = [
      { name: 'b', profile: 'codex-cli', model: null, effort: null },
      { name: 'c', profile: 'codex-cli', model: null, effort: null },
    ];
    const sent = keyedRows([
      typed(draftRow('b', { loadedName: 'a' }), 'new b', 'old b'),
      draftRow('c', { loadedName: null }),
    ]);
    const after = await settle(sent, sent);
    const key = rolesDraftKey();
    const stored = { rows: keyedRows(roleDraftRows(TABLE)), defaultRole: null };
    const drafts = putDraft(
      emptySettingsDrafts(),
      key,
      { rows: after, defaultRole: null },
      {
        rows: [],
        defaultRole: 'x',
      }
    );

    expect(draftValue(settleDraft(drafts, key, stored), key)).toBeNull();
  });

  it('works on what saveRoleTable returns: the rows it failed to write stay edits, and a refused table changes nothing', async () => {
    const TABLE: RoleEntry[] = [{ name: 'b', profile: 'codex-cli', model: null, effort: null }];
    const sent = keyedRows([typed(draftRow('b', { loadedName: 'a' }), 'new b', 'old b')]);
    const table: RoleTable = {
      roles: TABLE.map((entry) => ({
        ...entry,
        displayName: sanitizeForDisplay(entry.name),
        prompt: { state: 'absent' },
      })),
      default_role: null,
    };
    const failure = new Error('held open');
    const write: RoleSavePorts = {
      saveRoles: () => Promise.resolve(table),
      saveRolePrompt: () => Promise.reject(failure),
    };

    const saved = await saveRoleTable(write, {
      table: TABLE,
      defaultRole: null,
      rows: keyedValues(sent),
    });
    const after = await settle(sent, sent, saved.failures);
    expect(byName(after, 'b')?.prompt).toEqual({ base: 'old b', text: 'new b', unreadable: null });
    expect(rolePromptCarries(keyedValues(after))).toEqual([]);

    const refusal = new Error('refused');
    const refuse: RoleSavePorts = {
      saveRoles: () => Promise.reject(refusal),
      saveRolePrompt: write.saveRolePrompt,
    };
    const rows = keyedValues(sent);
    const snapshot = structuredClone(rows);
    await expect(saveRoleTable(refuse, { table: TABLE, defaultRole: null, rows })).rejects.toBe(
      refusal
    );
    expect(rows).toEqual(snapshot);
    expect(rolePromptCarries(rows)).toEqual([{ from: 'a', to: 'b' }]);
  });
});

describe('the Role field of New window: what is known about the role table', () => {
  const profiles = [
    { id: 'claude-code', displayName: sanitizeForDisplay('Claude Code'), takesRole: true },
  ];
  const row = (name: string): RoleInfo => ({
    name,
    displayName: sanitizeForDisplay(name),
    profile: 'claude-code',
    model: null,
    effort: null,
    prompt: { state: 'absent' },
  });
  const table = [row('owner'), row('reviewer')];
  const failure = describeBoundaryNotice({ operation: 'rolesList', detail: 'unreachable' });
  const offerOf = (state: Parameters<typeof newWindowRoleOffer>[0], rows: RoleInfo[]) =>
    newWindowRoleOffer(state, rows, profiles);

  it('offers nothing and says nothing before the table was read', () => {
    const offer = offerOf(ROLES_UNREAD, []);

    expect(ROLES_UNREAD).toEqual({ known: false, failure: null });
    expect(offer).toEqual({ options: [], warning: null });
  });

  it('offers nothing and says nothing for a table that was read and has no rows', () => {
    expect(offerOf(rolesReadSucceeded(), [])).toEqual({ options: [], warning: null });
  });

  it("offers the rows once read, and never chooses one on the user's behalf", () => {
    const offer = offerOf(rolesReadSucceeded(), table);

    expect(offer.options.map((option) => option.name)).toEqual(['owner', 'reviewer']);
    expect(offer.warning).toBeNull();
    expect(chosenRoleIn(offer, '')).toBe('');
  });

  it('says the table cannot be read, and offers no role, when the very first read failed', () => {
    const state = rolesReadFailed(ROLES_UNREAD, failure);
    const offer = offerOf(state, []);

    expect(state).toEqual({ known: false, failure });
    expect(offer).toEqual({ options: [], warning: failure });
    expect(String(failure)).toContain('Could not list the roles');
  });

  it('keeps the table known after a failure that follows a success, and hides the roles meanwhile', () => {
    const failed = rolesReadFailed(rolesReadSucceeded(), failure);
    const hidden = offerOf(failed, table);

    expect(failed).toEqual({ known: true, failure });
    expect(hidden).toEqual({ options: [], warning: failure });
    expect(chosenRoleIn(hidden, 'owner')).toBe('');

    const again = offerOf(rolesReadSucceeded(), table);
    expect(again.warning).toBeNull();
    expect(again.options.map((option) => option.name)).toEqual(['owner', 'reviewer']);
  });

  it('puts a chosen role the table no longer has back to None, and keeps one it still has', () => {
    const offer = offerOf(rolesReadSucceeded(), [row('reviewer')]);

    expect(chosenRoleIn(offer, 'owner')).toBe('');
    expect(chosenRoleIn(offer, 'reviewer')).toBe('reviewer');
  });
});
