/**
 * The launch-profile choices every profile picker shares: the options a
 * profile select offers, the model / effort fields the chosen profile maps,
 * and which launch-option text is kept for the chosen profile. The window
 * dialog, the role table and the plan board's assignment editor all read
 * these, so the three cannot drift apart.
 */
import { describe, expect, it } from 'vitest';

import {
  foldExternalText,
  formatCommandLine,
  formatPathForDisplay,
  sanitizeForDisplay,
} from '../display/untrusted-text';
import type {
  LaunchOptionAliasInfo,
  LaunchOptionInfo,
  ProfileEntry,
  ProfileLimit,
} from '../ipc/session-client';
import {
  initialLaunchChoice,
  launchOptionAxes,
  launchOptionLimit,
  mappedLaunchOptionValues,
  profileChoiceAfterReload,
  profileChoiceLabel,
  profileChoices,
} from './launch-profile-choices';
import { forms } from '../ui-messages';

function profile(
  id: string,
  displayName: string,
  model: LaunchOptionInfo | null,
  effort: LaunchOptionInfo | null,
  reason: string | null = null
): ProfileEntry {
  return {
    id,
    displayId: sanitizeForDisplay(id),
    displayName: sanitizeForDisplay(displayName),
    displayDetection: null,
    displayDetectionWarning: null,
    cwd: null,
    displayCommand: formatCommandLine([id]),
    available: reason === null,
    reason: reason === null ? null : foldExternalText(reason),
    unavailableKind: null,
    guidance: null,
    model,
    effort,
    enabled: true,
    limits: [],
  };
}

function alias(name: string, value: string): LaunchOptionAliasInfo {
  return {
    alias: name,
    value,
    displayAlias: sanitizeForDisplay(name),
    displayValue: sanitizeForDisplay(value),
  };
}

const CODEX_MODEL: LaunchOptionInfo = {
  aliases: [alias('fast', 'gpt-mini'), alias('deep', 'gpt-large')],
};
const CLAUDE_MODEL: LaunchOptionInfo = { aliases: [alias('opus', 'claude-opus')] };
const CLAUDE_EFFORT: LaunchOptionInfo = {
  aliases: [alias('high', 'high'), alias('low', 'low')],
};

const profiles: ProfileEntry[] = [
  profile('codex-cli', 'Codex CLI', CODEX_MODEL, null),
  profile('claude-code', 'Claude Code', CLAUDE_MODEL, CLAUDE_EFFORT),
  profile('plain-shell', 'Shell', null, null, 'not installed'),
];

describe('profileChoices', () => {
  it('offers every profile by id with its display name, in the order it was given', () => {
    const offered = profileChoices(profiles, 'codex-cli');
    expect(offered.map((choice) => [choice.id, choice.displayName])).toEqual([
      ['codex-cli', 'Codex CLI'],
      ['claude-code', 'Claude Code'],
      ['plain-shell', 'Shell'],
    ]);
  });

  it("carries each profile's availability and reason, so an unavailable one can be shown as such", () => {
    const shell = profileChoices(profiles, 'codex-cli').find(
      (choice) => choice.id === 'plain-shell'
    );
    expect(shell).toMatchObject({ available: false, reason: 'not installed' });
  });

  it('adds nothing when the selection is one of the listed profiles', () => {
    expect(profileChoices(profiles, 'claude-code')).toHaveLength(profiles.length);
  });

  it('adds nothing for a blank selection', () => {
    const offered = profileChoices(profiles, '');
    expect(offered.map((choice) => choice.id)).not.toContain('');
    expect(offered).toHaveLength(profiles.length);
  });

  it('keeps a selected profile the list no longer holds as a choice of its own, so the select cannot fall to another profile', () => {
    const offered = profileChoices(profiles, 'removed-profile');
    const ids = offered.map((choice) => choice.id);
    expect(ids.filter((id) => id === 'removed-profile')).toHaveLength(1);
    for (const listed of profiles) {
      expect(ids.filter((id) => id === listed.id)).toHaveLength(1);
    }
  });

  it('keeps that selection even when the daemon lists no profiles at all', () => {
    const offered = profileChoices([], 'removed-profile');
    expect(offered.map((choice) => choice.id)).toEqual(['removed-profile']);
  });
});

describe('launchOptionAxes', () => {
  it('offers only the axes the chosen profile maps, with its aliases as candidates', () => {
    expect(launchOptionAxes(profiles, 'codex-cli')).toEqual([
      { key: 'model', aliases: CODEX_MODEL.aliases },
    ]);
  });

  it('offers model before effort when the profile maps both', () => {
    expect(launchOptionAxes(profiles, 'claude-code')).toEqual([
      { key: 'model', aliases: CLAUDE_MODEL.aliases },
      { key: 'effort', aliases: CLAUDE_EFFORT.aliases },
    ]);
  });

  it('still offers an axis the profile maps with no aliases, with no candidates', () => {
    const bare = [profile('bare', 'Bare', { aliases: [] }, null)];
    expect(launchOptionAxes(bare, 'bare')).toEqual([{ key: 'model', aliases: [] }]);
  });

  it('offers no axis for a profile that maps none, one the list does not hold, or a blank selection', () => {
    expect(launchOptionAxes(profiles, 'plain-shell')).toEqual([]);
    expect(launchOptionAxes(profiles, 'removed-profile')).toEqual([]);
    expect(launchOptionAxes(profiles, '')).toEqual([]);
  });
});

describe('mappedLaunchOptionValues', () => {
  it('drops the text of an axis the chosen profile does not map, so a hidden field cannot be saved', () => {
    expect(
      mappedLaunchOptionValues(profiles, 'codex-cli', { model: 'fast', effort: 'high' })
    ).toEqual({ model: 'fast', effort: '' });
    expect(
      mappedLaunchOptionValues(profiles, 'plain-shell', { model: 'fast', effort: 'high' })
    ).toEqual({ model: '', effort: '' });
  });

  it('keeps the text of every axis the chosen profile maps, including text that is not an alias', () => {
    expect(
      mappedLaunchOptionValues(profiles, 'claude-code', {
        model: 'my-own-model',
        effort: 'high',
      })
    ).toEqual({ model: 'my-own-model', effort: 'high' });
  });

  it('leaves the text as entered for a profile the list does not hold, whose axes cannot be known', () => {
    expect(
      mappedLaunchOptionValues(profiles, 'removed-profile', {
        model: 'fast',
        effort: 'high',
      })
    ).toEqual({ model: 'fast', effort: 'high' });
  });
});

describe('profileChoices: a selection the list no longer holds', () => {
  it('offers it under its own id as unavailable, with no reason', () => {
    const offered = profileChoices(profiles, 'removed-profile');

    expect(offered[offered.length - 1]).toEqual({
      id: 'removed-profile',
      displayName: 'removed-profile',
      available: false,
      reason: null,
      unavailableKind: null,
    });
  });
});

describe('profileChoiceLabel', () => {
  const native: ProfileEntry = {
    ...profile('codex-cli', 'Codex CLI', null, null, 'daemon sentence. Install guidance.'),
    unavailableKind: 'needs_native_program',
    guidance: {
      text: foldExternalText('Install guidance.'),
      command: null,
      displayCommand: null,
      url: null,
      displayUrl: null,
    },
  };

  it('carries the kind of reason into the choice', () => {
    expect(profileChoices([native], '')[0]?.unavailableKind).toBe('needs_native_program');
  });

  it('follows an unavailable profile with the short wording for its kind, not the daemon sentence', () => {
    const [choice] = profileChoices([native], '');

    expect(choice && profileChoiceLabel(choice)).toBe(
      `Codex CLI — ${forms.profileUnavailableShort.needs_native_program}`
    );
  });

  it('falls back to the reason the daemon gave when it names no kind', () => {
    const shell = profileChoices(profiles, '').find((choice) => choice.id === 'plain-shell');

    expect(shell && profileChoiceLabel(shell)).toBe('Shell — not installed');
  });

  it('shows only the name of an available profile', () => {
    const [choice] = profileChoices(profiles, '');

    expect(choice && profileChoiceLabel(choice)).toBe('Codex CLI');
  });
});

const MUSE_GUIDANCE = {
  text: foldExternalText('Use the WSL: Muse Code profile (wsl-muse-code) for those.'),
  command: null,
  displayCommand: null,
  url: 'https://example.com/muse',
  displayUrl: formatPathForDisplay('https://example.com/muse'),
};

function limited(
  id: string,
  capabilities: readonly ProfileLimit['capability'][],
  model: LaunchOptionInfo | null = CLAUDE_MODEL,
  effort: LaunchOptionInfo | null = CLAUDE_EFFORT
): ProfileEntry {
  return {
    ...profile(id, `${id} name`, model, effort),
    limits: capabilities.map((capability) => ({
      capability,
      reason: foldExternalText(`the ${capability} option cannot pass a .cmd file unchanged`),
      guidance: MUSE_GUIDANCE,
    })),
  };
}

describe('launchOptionLimit', () => {
  const choices: ProfileEntry[] = [
    limited('muse-code', ['effort', 'launch_prompt']),
    limited('model-limited', ['model']),
    profile('claude-code', 'Claude Code', CLAUDE_MODEL, CLAUDE_EFFORT),
  ];

  it('disables the effort field of a profile whose effort is limited, with a reason and the guidance', () => {
    const effort = launchOptionLimit(choices, 'muse-code', 'effort');

    expect(effort).not.toBeNull();
    expect(effort?.reason.length).toBeGreaterThan(0);
    expect(effort?.guidance).toMatchObject({ text: MUSE_GUIDANCE.text, url: MUSE_GUIDANCE.url });
  });

  it('leaves the other field of that profile enabled', () => {
    expect(launchOptionLimit(choices, 'muse-code', 'model')).toBeNull();
  });

  it('disables the model field in the same form when the model is limited', () => {
    const model = launchOptionLimit(choices, 'model-limited', 'model');

    expect(model?.reason.length).toBeGreaterThan(0);
    expect(model?.guidance).toMatchObject({ text: MUSE_GUIDANCE.text });
    expect(launchOptionLimit(choices, 'model-limited', 'effort')).toBeNull();
  });

  it('disables nothing for a profile without limits or one the list does not hold', () => {
    expect(launchOptionLimit(choices, 'claude-code', 'effort')).toBeNull();
    expect(launchOptionLimit(choices, 'claude-code', 'model')).toBeNull();
    expect(launchOptionLimit(choices, 'gone', 'effort')).toBeNull();
  });

  it('never sends text left in a field the chosen profile disables', () => {
    expect(
      mappedLaunchOptionValues(choices, 'muse-code', { model: 'strong', effort: 'high' })
    ).toEqual({ model: 'strong', effort: '' });
    expect(
      mappedLaunchOptionValues(choices, 'model-limited', { model: 'strong', effort: 'high' })
    ).toEqual({ model: '', effort: 'high' });
  });
});

describe('initialLaunchChoice', () => {
  const shell = profile('plain-shell', 'Shell', null, null, 'not installed');
  const codex = profile('codex-cli', 'Codex CLI', CODEX_MODEL, null);
  const claude = profile('claude-code', 'Claude Code', CLAUDE_MODEL, CLAUDE_EFFORT);
  const offered = [shell, codex, claude];

  it('opens on the remembered profile when the list holds it and it is available', () => {
    expect(initialLaunchChoice(offered, 'claude-code')).toBe('claude-code');
  });

  it('opens on the first available profile, in list order, when the remembered one is unavailable', () => {
    expect(initialLaunchChoice(offered, 'plain-shell')).toBe('codex-cli');
  });

  it('opens on the first available profile when the remembered one is not listed or nothing is remembered', () => {
    expect(initialLaunchChoice(offered, 'removed-profile')).toBe('codex-cli');
    expect(initialLaunchChoice(offered, null)).toBe('codex-cli');
  });

  it('opens on Custom when no listed profile is available or the list is empty', () => {
    expect(initialLaunchChoice([shell], 'plain-shell')).toBe('');
    expect(initialLaunchChoice([shell], null)).toBe('');
    expect(initialLaunchChoice([], 'codex-cli')).toBe('');
    expect(initialLaunchChoice([], null)).toBe('');
  });
});

describe('profileChoiceAfterReload', () => {
  const codex = profile('codex-cli', 'Codex CLI', CODEX_MODEL, null);
  const codexGone = profile('codex-cli', 'Codex CLI', CODEX_MODEL, null, 'not found');
  const claude = profile('claude-code', 'Claude Code', CLAUDE_MODEL, CLAUDE_EFFORT);

  // The dialog opened on the stale list's default, which the reloaded list
  // no longer offers as available.
  const untouched = {
    profiles: [codexGone, claude],
    rememberedId: 'codex-cli',
    selected: 'codex-cli',
    requestedIn: 3,
    openNow: 3,
    touched: false,
    submitted: false,
  };

  it('re-decides the default from the reloaded list when nothing was touched or sent in the same opening', () => {
    expect(profileChoiceAfterReload(untouched)).toBe('claude-code');
  });

  it('picks the remembered profile once the reloaded list holds it', () => {
    expect(
      profileChoiceAfterReload({
        ...untouched,
        profiles: [codex, claude],
        rememberedId: 'claude-code',
      })
    ).toBe('claude-code');
  });

  it('falls to Custom when the reloaded list offers nothing available', () => {
    expect(profileChoiceAfterReload({ ...untouched, profiles: [codexGone] })).toBe('');
  });

  it('changes nothing when the re-decided default is the current selection', () => {
    expect(profileChoiceAfterReload({ ...untouched, profiles: [codex, claude] })).toBeNull();
    expect(
      profileChoiceAfterReload({ ...untouched, profiles: [codexGone], selected: '' })
    ).toBeNull();
  });

  it('changes nothing once the user picked a profile radio', () => {
    expect(profileChoiceAfterReload({ ...untouched, selected: '', touched: true })).toBeNull();
  });

  it('changes nothing once the user changed any other field, with the stale default still chosen', () => {
    expect(
      profileChoiceAfterReload({ ...untouched, selected: 'codex-cli', touched: true })
    ).toBeNull();
  });

  it('changes nothing once a submission started, even if it was refused and the dialog is still open', () => {
    expect(profileChoiceAfterReload({ ...untouched, submitted: true })).toBeNull();
  });

  it('applies no answer that arrives after the dialog closed or reopened', () => {
    expect(profileChoiceAfterReload({ ...untouched, openNow: null })).toBeNull();
    expect(profileChoiceAfterReload({ ...untouched, openNow: 4 })).toBeNull();
  });
});
