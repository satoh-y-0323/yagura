/**
 * Unsaved Settings edits held outside the page: what each thing shows, which
 * arriving value or save ends a draft, and what the sidebar and the nav read.
 */
import { describe, expect, it } from 'vitest';

import type { LaunchOptionAlias } from '../ipc/model-boundary';
import { addKeyedRow, editKeyedRow, keyedRows, removeKeyedRow, type KeyedRow } from './keyed-rows';
import {
  argumentsDraftKey,
  discardDraft,
  draftValue,
  emptySettingsDrafts,
  modelAliasesDraftKey,
  pruneDrafts,
  putDraft,
  rolesDraftKey,
  settleDraft,
  shownValue,
  unsavedSummary,
  type DraftKey,
  type RoleDraftRow,
  type RolesDraft,
  type SettingsDrafts,
} from './settings-drafts';

const CLAUDE = 'claude-code';
const CODEX = 'codex-cli';

function role(name: string, profile = CODEX): RoleDraftRow {
  return { name, profile, model: '', effort: '', loadedName: name, prompt: null };
}

function roles(names: readonly string[], defaultRole: string | null = null): RolesDraft {
  return { rows: keyedRows(names.map((name) => role(name))), defaultRole };
}

function aliases(entries: Record<string, string>): LaunchOptionAlias[] {
  return Object.entries(entries).map(([alias, value]) => ({ alias, value }));
}

function ids<T>(rows: readonly KeyedRow<T>[]): string[] {
  return rows.map((row) => row.id);
}

function summaryOf(drafts: SettingsDrafts): {
  any: boolean;
  sections: string[];
  profiles: string[];
} {
  const summary = unsavedSummary(drafts);
  return {
    any: summary.any,
    sections: [...summary.sections].sort(),
    profiles: [...summary.profiles].sort(),
  };
}

const NOTHING_UNSAVED = { any: false, sections: [], profiles: [] };

/** One thing of each kind, with a saved value, an edit of it, and a value saved elsewhere. */
interface Case<T> {
  kind: string;
  key: DraftKey<T>;
  saved: () => T;
  edit: (saved: T) => T;
  arrived: () => T;
}

const ROLES: Case<RolesDraft> = {
  kind: 'the role table',
  key: rolesDraftKey(),
  saved: () => roles(['planner', 'reviewer'], 'planner'),
  edit: (saved) => {
    const first = saved.rows[0];
    if (first === undefined) {
      throw new Error('the saved table has no rows');
    }
    return { ...saved, rows: editKeyedRow(saved.rows, first.id, role('architect')) };
  },
  arrived: () => roles(['planner', 'reviewer', 'tester'], 'planner'),
};

const ARGUMENTS: Case<readonly KeyedRow<string>[]> = {
  kind: 'the arguments of a profile',
  key: argumentsDraftKey(CLAUDE),
  saved: () => keyedRows(['claude', '--verbose']),
  edit: (saved) => addKeyedRow(saved, '--debug'),
  arrived: () => keyedRows(['claude', '--model', 'opus']),
};

const MODEL_ALIASES: Case<readonly LaunchOptionAlias[]> = {
  kind: 'the Model aliases of a profile',
  key: modelAliasesDraftKey(CLAUDE),
  saved: () => aliases({ opus: 'claude-opus-4', sonnet: 'claude-sonnet-4' }),
  edit: () => aliases({ opus: 'claude-opus-5', sonnet: 'claude-sonnet-4' }),
  arrived: () => aliases({ opus: 'claude-opus-4', sonnet: 'claude-sonnet-5' }),
};

// The three kinds hold different values; each check below is generic over the value.
function eachKind(check: <T>(kind: Case<T>) => void): void {
  check(ROLES);
  check(ARGUMENTS);
  check(MODEL_ALIASES);
}

describe('what a thing shows', () => {
  it('shows the saved value itself while the thing has no draft', () => {
    eachKind((kind) => {
      const saved = kind.saved();
      expect(shownValue(emptySettingsDrafts(), kind.key, saved), kind.kind).toBe(saved);
      expect(draftValue(emptySettingsDrafts(), kind.key), kind.kind).toBeNull();
    });
  });

  it('shows the draft once one is put, and leaves the value it was put into as it was', () => {
    eachKind((kind) => {
      const saved = kind.saved();
      const edited = kind.edit(saved);
      const before = emptySettingsDrafts();
      const after = putDraft(before, kind.key, edited, saved);
      expect(shownValue(after, kind.key, saved), kind.kind).toEqual(edited);
      expect(draftValue(after, kind.key), kind.kind).toEqual(edited);
      expect(draftValue(before, kind.key), kind.kind).toBeNull();
    });
  });
});

describe('a saved value that arrives', () => {
  it('does not replace a draft, whether it is shown or settled against', () => {
    eachKind((kind) => {
      const saved = kind.saved();
      const edited = kind.edit(saved);
      const arrived = kind.arrived();
      const drafts = settleDraft(
        putDraft(emptySettingsDrafts(), kind.key, edited, saved),
        kind.key,
        arrived
      );
      expect(shownValue(drafts, kind.key, arrived), kind.kind).toEqual(edited);
      expect(draftValue(drafts, kind.key), kind.kind).toEqual(edited);
    });
  });

  it('is what a thing without a draft shows', () => {
    eachKind((kind) => {
      const arrived = kind.arrived();
      const drafts = settleDraft(emptySettingsDrafts(), kind.key, arrived);
      expect(shownValue(drafts, kind.key, arrived), kind.kind).toBe(arrived);
      expect(summaryOf(drafts), kind.kind).toEqual(NOTHING_UNSAVED);
    });
  });

  it('ends a draft that reads the same as it', () => {
    eachKind((kind) => {
      const saved = kind.saved();
      const edited = kind.edit(saved);
      const drafts = settleDraft(
        putDraft(emptySettingsDrafts(), kind.key, edited, saved),
        kind.key,
        edited
      );
      expect(draftValue(drafts, kind.key), kind.kind).toBeNull();
      expect(summaryOf(drafts), kind.kind).toEqual(NOTHING_UNSAVED);
    });
  });
});

describe('a draft that reads the same as the saved value', () => {
  it('is not unsaved once an edit is taken back', () => {
    eachKind((kind) => {
      const saved = kind.saved();
      const edited = putDraft(emptySettingsDrafts(), kind.key, kind.edit(saved), saved);
      const back = putDraft(edited, kind.key, saved, saved);
      expect(draftValue(back, kind.key), kind.kind).toBeNull();
      expect(summaryOf(back), kind.kind).toEqual(NOTHING_UNSAVED);
    });
  });

  it('is compared by its values, not by the ids of its rows', () => {
    const savedRoles = roles(['planner']);
    const retypedRoles: RolesDraft = { rows: keyedRows([role('planner')]), defaultRole: null };
    const savedArguments = keyedRows(['claude']);
    const retypedArguments = addKeyedRow(
      removeKeyedRow(savedArguments, ids(savedArguments)[0] ?? ''),
      'claude'
    );

    let drafts = putDraft(emptySettingsDrafts(), rolesDraftKey(), retypedRoles, savedRoles);
    drafts = putDraft(drafts, argumentsDraftKey(CLAUDE), retypedArguments, savedArguments);

    expect(ids(retypedArguments)).not.toEqual(ids(savedArguments));
    expect(summaryOf(drafts)).toEqual(NOTHING_UNSAVED);
  });

  it('is unsaved while only the default role differs', () => {
    const saved = roles(['planner', 'reviewer'], 'planner');
    const drafts = putDraft(
      emptySettingsDrafts(),
      rolesDraftKey(),
      { ...saved, defaultRole: 'reviewer' },
      saved
    );
    expect(summaryOf(drafts)).toEqual({ any: true, sections: ['roles'], profiles: [] });
  });
});

describe('Discard', () => {
  it('ends the draft of that thing only', () => {
    const savedArguments = keyedRows(['claude']);
    const savedAliases = aliases({ opus: 'claude-opus-4' });
    const savedRoles = roles(['planner']);
    let drafts = putDraft(
      emptySettingsDrafts(),
      argumentsDraftKey(CLAUDE),
      addKeyedRow(savedArguments, '-c'),
      savedArguments
    );
    drafts = putDraft(
      drafts,
      argumentsDraftKey(CODEX),
      addKeyedRow(savedArguments, '-x'),
      savedArguments
    );
    drafts = putDraft(
      drafts,
      modelAliasesDraftKey(CLAUDE),
      aliases({ opus: 'claude-opus-5' }),
      savedAliases
    );
    drafts = putDraft(drafts, rolesDraftKey(), roles(['planner', 'tester']), savedRoles);

    const after = discardDraft(drafts, argumentsDraftKey(CLAUDE));

    expect(draftValue(after, argumentsDraftKey(CLAUDE))).toBeNull();
    expect(shownValue(after, argumentsDraftKey(CLAUDE), savedArguments)).toBe(savedArguments);
    expect(draftValue(after, argumentsDraftKey(CODEX))).toEqual(
      draftValue(drafts, argumentsDraftKey(CODEX))
    );
    expect(draftValue(after, modelAliasesDraftKey(CLAUDE))).toEqual(
      aliases({ opus: 'claude-opus-5' })
    );
    expect(draftValue(after, rolesDraftKey())).toEqual(draftValue(drafts, rolesDraftKey()));
    expect(summaryOf(after)).toEqual({
      any: true,
      sections: ['profiles', 'roles'],
      profiles: [CLAUDE, CODEX],
    });
  });
});

describe('the return of the editor own save', () => {
  // The shell keeps the value it sent and settles the draft against it when the save succeeds.
  it('ends the draft when nothing was edited after the save began', () => {
    eachKind((kind) => {
      const saved = kind.saved();
      const sent = kind.edit(saved);
      const drafts = settleDraft(
        putDraft(emptySettingsDrafts(), kind.key, sent, saved),
        kind.key,
        sent
      );
      expect(draftValue(drafts, kind.key), kind.kind).toBeNull();
      expect(shownValue(drafts, kind.key, sent), kind.kind).toBe(sent);
    });
  });

  it('keeps an edit made after the save began', () => {
    const savedRoles = roles(['planner']);
    const sentRoles: RolesDraft = {
      ...savedRoles,
      rows: addKeyedRow(savedRoles.rows, role('reviewer')),
    };
    const laterRoles: RolesDraft = {
      ...sentRoles,
      rows: addKeyedRow(sentRoles.rows, role('tester')),
    };

    const savedArguments = keyedRows(['claude']);
    const sentArguments = addKeyedRow(savedArguments, '--verbose');
    const laterArguments = addKeyedRow(sentArguments, '--debug');

    const savedAliases = aliases({ opus: 'claude-opus-4', sonnet: 'claude-sonnet-4' });
    const sentAliases = aliases({ opus: 'claude-opus-5', sonnet: 'claude-sonnet-4' });
    const laterAliases = aliases({ opus: 'claude-opus-5', sonnet: 'claude-sonnet-5' });

    let drafts = putDraft(emptySettingsDrafts(), rolesDraftKey(), sentRoles, savedRoles);
    drafts = putDraft(drafts, argumentsDraftKey(CLAUDE), sentArguments, savedArguments);
    drafts = putDraft(drafts, modelAliasesDraftKey(CLAUDE), sentAliases, savedAliases);
    // The saves are under way with the sent values; the user goes on editing.
    drafts = putDraft(drafts, rolesDraftKey(), laterRoles, savedRoles);
    drafts = putDraft(drafts, argumentsDraftKey(CLAUDE), laterArguments, savedArguments);
    drafts = putDraft(drafts, modelAliasesDraftKey(CLAUDE), laterAliases, savedAliases);
    drafts = settleDraft(drafts, rolesDraftKey(), sentRoles);
    drafts = settleDraft(drafts, argumentsDraftKey(CLAUDE), sentArguments);
    drafts = settleDraft(drafts, modelAliasesDraftKey(CLAUDE), sentAliases);

    expect(shownValue(drafts, rolesDraftKey(), sentRoles)).toEqual(laterRoles);
    expect(shownValue(drafts, argumentsDraftKey(CLAUDE), sentArguments)).toEqual(laterArguments);
    expect(shownValue(drafts, modelAliasesDraftKey(CLAUDE), sentAliases)).toEqual(laterAliases);
    expect(summaryOf(drafts)).toEqual({
      any: true,
      sections: ['profiles', 'roles'],
      profiles: [CLAUDE],
    });
  });
});

describe('a profile that left the list', () => {
  it('takes its drafts with it and leaves the others', () => {
    const savedArguments = keyedRows(['claude']);
    const savedAliases = aliases({ opus: 'claude-opus-4' });
    const savedRoles = roles(['planner']);
    let drafts = putDraft(
      emptySettingsDrafts(),
      argumentsDraftKey(CLAUDE),
      addKeyedRow(savedArguments, '-c'),
      savedArguments
    );
    drafts = putDraft(
      drafts,
      modelAliasesDraftKey(CLAUDE),
      aliases({ opus: 'claude-opus-5' }),
      savedAliases
    );
    drafts = putDraft(
      drafts,
      argumentsDraftKey(CODEX),
      addKeyedRow(savedArguments, '-x'),
      savedArguments
    );
    drafts = putDraft(drafts, rolesDraftKey(), roles(['planner', 'tester']), savedRoles);

    const after = pruneDrafts(drafts, new Set([CODEX]));

    expect(draftValue(after, argumentsDraftKey(CLAUDE))).toBeNull();
    expect(draftValue(after, modelAliasesDraftKey(CLAUDE))).toBeNull();
    expect(draftValue(after, argumentsDraftKey(CODEX))).toEqual(
      draftValue(drafts, argumentsDraftKey(CODEX))
    );
    expect(draftValue(after, rolesDraftKey())).toEqual(draftValue(drafts, rolesDraftKey()));
    expect(summaryOf(after)).toEqual({
      any: true,
      sections: ['profiles', 'roles'],
      profiles: [CODEX],
    });
  });
});

describe('the unsaved summary', () => {
  it('reads nothing unsaved while there are no drafts', () => {
    expect(summaryOf(emptySettingsDrafts())).toEqual(NOTHING_UNSAVED);
  });

  it('counts Model aliases under Profiles, by profile', () => {
    const drafts = putDraft(
      emptySettingsDrafts(),
      modelAliasesDraftKey(CODEX),
      aliases({ gpt: 'gpt-6' }),
      aliases({ gpt: 'gpt-5' })
    );
    expect(summaryOf(drafts)).toEqual({ any: true, sections: ['profiles'], profiles: [CODEX] });
  });

  it('counts the role table under Roles, with no profile', () => {
    const saved = roles(['planner']);
    const drafts = putDraft(
      emptySettingsDrafts(),
      rolesDraftKey(),
      roles(['planner', 'tester']),
      saved
    );
    expect(summaryOf(drafts)).toEqual({ any: true, sections: ['roles'], profiles: [] });
  });

  it('counts the arguments under Profiles, by profile', () => {
    const saved = keyedRows(['claude']);
    const drafts = putDraft(
      emptySettingsDrafts(),
      argumentsDraftKey(CLAUDE),
      addKeyedRow(saved, '-c'),
      saved
    );
    expect(summaryOf(drafts)).toEqual({ any: true, sections: ['profiles'], profiles: [CLAUDE] });
  });
});

describe('the prompt a role row holds in the draft', () => {
  const key = rolesDraftKey();

  /** The saved table: every row loaded under its name, no prompt field opened. */
  const saved = (): RolesDraft => roles(['planner', 'reviewer'], 'planner');

  /** `table` with the prompt of its first row replaced. */
  function withFirstPrompt(table: RolesDraft, prompt: RoleDraftRow['prompt']): RolesDraft {
    const first = table.rows[0];
    if (first === undefined) {
      throw new Error('the table has no rows');
    }
    return { ...table, rows: editKeyedRow(table.rows, first.id, { ...first.value, prompt }) };
  }

  it('is no edit while the text is what was read: a field only opened, or an edit taken back', () => {
    const before = saved();
    const opened = withFirstPrompt(before, {
      base: 'Done when it ships.',
      text: 'Done when it ships.',
      unreadable: null,
    });

    expect(draftValue(putDraft(emptySettingsDrafts(), key, opened, before), key)).toBeNull();
  });

  it('is an unsaved edit of the role table once the text differs from what was read, and nothing else is', () => {
    const before = saved();
    const edited = withFirstPrompt(before, { base: 'orig', text: 'changed', unreadable: null });

    const drafts = putDraft(emptySettingsDrafts(), key, edited, before);

    expect(draftValue(drafts, key)).toBe(edited);
    expect(summaryOf(drafts)).toEqual({ any: true, sections: ['roles'], profiles: [] });
  });

  it('is an edit when a field over an unreadable file is written, and none while it is left empty', () => {
    const before = saved();
    const left = withFirstPrompt(before, { base: '', text: '', unreadable: 'too_large' });
    const written = withFirstPrompt(before, { base: '', text: 'fresh', unreadable: 'too_large' });

    expect(draftValue(putDraft(emptySettingsDrafts(), key, left, before), key)).toBeNull();
    expect(draftValue(putDraft(emptySettingsDrafts(), key, written, before), key)).not.toBeNull();
  });

  it('is compared by the text typed, so two different texts are two different edits', () => {
    const before = saved();
    const one = withFirstPrompt(before, { base: 'orig', text: 'one', unreadable: null });
    const other = withFirstPrompt(before, { base: 'orig', text: 'other', unreadable: null });
    const drafts = putDraft(emptySettingsDrafts(), key, one, before);

    expect(draftValue(settleDraft(drafts, key, other), key)).not.toBeNull();
    expect(draftValue(settleDraft(drafts, key, one), key)).toBeNull();
  });

  it('keeps a prompt edit made after the save began, and ends the draft when nothing was edited since', () => {
    const before = saved();
    const sent = withFirstPrompt(before, { base: 'orig', text: 'sent text', unreadable: null });
    const later = withFirstPrompt(before, {
      base: 'orig',
      text: 'sent text, then more',
      unreadable: null,
    });

    const untouched = putDraft(emptySettingsDrafts(), key, sent, before);
    const editedAgain = putDraft(emptySettingsDrafts(), key, later, before);

    expect(draftValue(settleDraft(untouched, key, sent), key)).toBeNull();
    expect(draftValue(settleDraft(editedAgain, key, sent), key)).not.toBeNull();
  });

  it('treats a row added in this draft as different from a saved row of the same name', () => {
    // Deleting a row and adding one of that name saves as an empty prompt: the saved file moves aside.
    const before = saved();
    const replaced: RolesDraft = {
      ...before,
      rows: [...before.rows.slice(0, 1), ...keyedRows([{ ...role('reviewer'), loadedName: null }])],
    };

    expect(draftValue(putDraft(emptySettingsDrafts(), key, replaced, before), key)).not.toBeNull();
  });

  it('keeps a draft that renames a row against a table that already holds the new name, which a save would still carry the old name for', () => {
    const before = saved();
    const first = before.rows[0];
    if (first === undefined) {
      throw new Error('the table has no rows');
    }
    const renamed: RolesDraft = {
      ...before,
      defaultRole: null,
      rows: editKeyedRow(before.rows, first.id, { ...first.value, name: 'architect' }),
    };
    const arrived: RolesDraft = {
      rows: keyedRows([role('architect'), role('reviewer')]),
      defaultRole: null,
    };
    const drafts = putDraft(emptySettingsDrafts(), key, renamed, before);

    expect(draftValue(settleDraft(drafts, key, arrived), key)).not.toBeNull();
    expect(draftValue(settleDraft(drafts, key, renamed), key)).toBeNull();
  });
});
