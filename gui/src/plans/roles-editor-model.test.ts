/**
 * The default role RolesEditor keeps: it follows the rows, so a default whose
 * row is gone is dropped before the table is saved. Also the note on a role
 * whose profile cannot take its task's instruction at launch.
 * Measured as pure functions so the property holds independent of Svelte's
 * reactivity, which this project's `environment: 'node'` vitest config cannot
 * exercise.
 */
import { describe, expect, it } from 'vitest';

import { foldExternalText, formatCommandLine, sanitizeForDisplay } from '../display/untrusted-text';
import type { RoleEntry } from '../ipc/plan-boundary';
import type { ProfileEntry, ProfileLimit } from '../ipc/session-client';
import { keyedRows } from '../settings/keyed-rows';
import {
  draftValue,
  emptySettingsDrafts,
  putDraft,
  rolesDraftKey,
  settleDraft,
  unsavedSummary,
  type RoleDraftRow,
} from '../settings/settings-drafts';
import { defaultRoleAfterEdit, roleDraftRows, roleLaunchNote } from './roles-editor-model';

describe('roleDraftRows', () => {
  // A role the daemon stores without a model or an effort is edited as blank fields.
  it('lets a table that arrives end a draft reading the same, and only that one', () => {
    const stored: RoleEntry[] = [
      { name: 'review', profile: 'codex-cli', model: null, effort: null },
      { name: 'implement', profile: 'claude-code', model: 'opus', effort: 'high' },
    ];
    const edited: RoleDraftRow[] = [
      { name: 'review', profile: 'codex-cli', model: '', effort: '' },
      { name: 'implement', profile: 'claude-code', model: 'opus', effort: 'high' },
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
        rows: keyedRows([...edited, { name: 'test', profile: 'codex-cli', model: '', effort: '' }]),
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

function launchProfile(id: string, limits: ProfileLimit['capability'][]): ProfileEntry {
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
