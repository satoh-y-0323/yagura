import { get } from 'svelte/store';
import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { LaunchProfile } from './launch-profile-choices';
import {
  createLaunchForm,
  launchSubmission,
  type LaunchValues,
  type OfferedProfile,
} from './launch-form';
import type { RememberedProfile } from './profile-store';

const offered = (id: string, cwd: string | null = null, available = true): OfferedProfile => ({
  id,
  cwd,
  available,
});

const OFFERED = [offered('first'), offered('second'), offered('homed', '/home/of/it')];

/** A form over a memory of the last launch, and what it holds now. */
function formOver(remembered: Partial<RememberedProfile> = {}) {
  const form = createLaunchForm({
    read: () => ({ profileId: null, cwd: null, options: {}, ...remembered }),
  });
  return { form, held: () => get(form) };
}

const LAST = {
  profileId: 'second',
  cwd: '/last',
  options: { second: { model: 'large', effort: null } },
};

describe('a form that opens a window', () => {
  it('starts on the CLI, folder and options of the last launch', () => {
    const { form, held } = formOver(LAST);
    form.open(OFFERED, null);
    expect(held()).toMatchObject({ profile: 'second', cwd: '/last', model: 'large', effort: '' });
  });

  it('starts on the first CLI there is when the last one is gone, with no options of another', () => {
    const { form, held } = formOver({ ...LAST, profileId: 'removed' });
    form.open([offered('missing', null, false), ...OFFERED], null);
    expect(held()).toMatchObject({ profile: 'first', cwd: '/last', model: '' });
  });

  it('starts on Custom when there is no CLI', () => {
    const { form, held } = formOver(LAST);
    form.open([offered('second', null, false)], null);
    expect(held().profile).toBe('');
  });

  it('takes the folder asked for before the one of the profile, and that before the last one', () => {
    const { form, held } = formOver({ ...LAST, profileId: 'homed' });
    form.open(OFFERED, null);
    expect(held().cwd).toBe('/home/of/it');
    form.open(OFFERED, '/asked');
    expect(held().cwd).toBe('/asked');
  });

  it('brings the options of the CLI the user chooses, and leaves the folder', () => {
    const { form, held } = formOver(LAST);
    form.open(OFFERED, null);
    form.edit({ cwd: '/typed' });
    form.chooseProfile('first');
    expect(held()).toMatchObject({ profile: 'first', cwd: '/typed', model: '' });
    form.chooseProfile('second');
    expect(held()).toMatchObject({ profile: 'second', model: 'large' });
  });

  it('picks again from a list that arrives late, and says what it replaced', () => {
    const { form, held } = formOver(LAST);
    form.open([], null);
    expect(form.reloaded(OFFERED)).toBe('');
    expect(held()).toMatchObject({ profile: 'second', model: 'large' });
    expect(form.reloaded(OFFERED)).toBeNull();
  });

  it.each([
    ['an edit', (form: ReturnType<typeof createLaunchForm>) => form.edit({ cwd: '/typed' })],
    ['a choice', (form: ReturnType<typeof createLaunchForm>) => form.chooseProfile('')],
    ['a submission', (form: ReturnType<typeof createLaunchForm>) => form.submitted()],
  ])('keeps what it holds after %s, whatever list arrives', (_what, act) => {
    const { form, held } = formOver(LAST);
    form.open([], null);
    act(form);
    const before = held();
    expect(form.reloaded(OFFERED)).toBeNull();
    expect(held()).toEqual(before);
  });

  it('does not take the list read for an earlier opening', () => {
    const { form, held } = formOver(LAST);
    const earlier = form.open([], null);
    form.open([], null);
    expect(form.reloaded(OFFERED, earlier)).toBeNull();
    expect(held().profile).toBe('');
  });

  it('starts on the values of another form and keeps them over a list that arrives', () => {
    const { form: start, held: chosen } = formOver(LAST);
    start.open(OFFERED, null);
    start.chooseProfile('');
    start.edit({ command: 'python\nscript.py', cwd: '/typed' });

    const { form: dialog, held } = formOver(LAST);
    const opening = dialog.openWith(chosen());
    expect(dialog.reloaded(OFFERED, opening)).toBeNull();
    expect(held()).toMatchObject({ profile: '', command: 'python\nscript.py', cwd: '/typed' });

    dialog.edit({ cwd: '/other' });
    dialog.close();
    expect(chosen().cwd).toBe('/typed');
  });

  it('holds nothing once closed, and takes neither a late folder nor a late list', () => {
    const { form, held } = formOver(LAST);
    form.open(OFFERED, null);
    form.close();
    form.edit({ cwd: '/picked' });
    form.chooseProfile('first');
    expect(form.reloaded(OFFERED)).toBeNull();
    expect(held()).toMatchObject({ profile: '', cwd: '', model: '' });
  });

  it('gives back what the user entered once it was put aside, and reads the rest anew', () => {
    const remembered: Partial<RememberedProfile> = { ...LAST };
    const { form, held } = formOver(remembered);
    form.open(OFFERED, null);
    form.chooseProfile('');
    form.edit({ command: 'python' });
    form.putAside();
    expect(held()).toMatchObject({ profile: '', command: '', cwd: '' });

    form.open(OFFERED, null);
    expect(held()).toMatchObject({ profile: '', command: 'python', cwd: '/last', model: '' });
    // They are still the user's own: a list keeps them, and so does going away once more.
    expect(form.reloaded(OFFERED)).toBeNull();
    form.putAside();
    form.open(OFFERED, null);
    expect(held()).toMatchObject({ profile: '', command: 'python' });
  });

  it('starts anew after it was put aside when the user had entered nothing', () => {
    const { form, held } = formOver(LAST);
    form.open([], null);
    form.submitted();
    form.putAside();
    form.open([], null);
    expect(form.reloaded(OFFERED)).toBe('');
    expect(held()).toMatchObject({ profile: 'second', cwd: '/last' });
  });

  it('gives back the rest when the CLI the user chose is no longer offered', () => {
    const { form, held } = formOver(LAST);
    form.open(OFFERED, null);
    form.chooseProfile('first');
    form.edit({ cwd: '/typed' });
    form.putAside();
    form.open([offered('second')], null);
    expect(held()).toMatchObject({ profile: 'second', cwd: '/typed', model: 'large' });
  });

  it.each([
    ['before', 'it went away'],
    ['after', 'it had gone away'],
  ])('gives nothing back of what was launched, told %s %s', (when) => {
    const { form, held } = formOver(LAST);
    form.open(OFFERED, null);
    form.chooseProfile('');
    form.edit({ command: 'python', cwd: '/typed' });
    if (when === 'before') {
      form.launched();
      form.putAside();
    } else {
      form.putAside();
      form.launched();
    }
    form.open(OFFERED, null);
    expect(held()).toMatchObject({ profile: 'second', command: '', cwd: '/last' });
  });

  it('takes a CLI that is no longer offered out, without counting it as an edit', () => {
    const { form, held } = formOver(LAST);
    form.open(OFFERED, null);
    form.settleProfile([offered('first'), offered('second')]);
    expect(held().profile).toBe('second');
    form.settleProfile([offered('first')]);
    expect(held()).toMatchObject({ profile: 'first', cwd: '/last', model: '' });
    form.putAside();
    form.open(OFFERED, null);
    expect(held().profile).toBe('second');
  });

  it.each([
    { folder: null, expected: '/first' },
    { folder: '/mine', expected: '/mine' },
  ])('takes the folder of the next CLI unless one was entered: $folder', ({ folder, expected }) => {
    const { form, held } = formOver(LAST);
    form.open(OFFERED, null);
    if (folder !== null) {
      form.edit({ cwd: folder });
    }
    form.submitted();
    form.settleProfile([{ ...offered('first'), cwd: '/first' }]);
    expect(held()).toMatchObject({ profile: 'first', cwd: expected });
  });

  it('drops a role that is no longer offered without counting it as an edit', () => {
    const { form, held } = formOver(LAST);
    form.open([], null);
    form.settleRole('');
    expect(form.reloaded(OFFERED)).toBe('');
    form.edit({ role: 'reviewer' });
    form.settleRole('');
    expect(held().role).toBe('');
  });
});

const AXIS = { aliases: [] };

function profile(id: string, overrides: Partial<LaunchProfile> = {}): LaunchProfile {
  return {
    id,
    displayName: sanitizeForDisplay(id),
    available: true,
    reason: null,
    unavailableKind: null,
    model: AXIS,
    effort: AXIS,
    limits: [],
    takesRole: true,
    takesLaunchPrompt: true,
    ...overrides,
  };
}

const PROFILES = [profile('both'), profile('neither', { model: null, effort: null })];

const NOTHING: LaunchValues = {
  profile: '',
  command: '',
  cwd: '',
  name: '',
  role: '',
  model: '',
  effort: '',
  detection: '',
};

describe('what a form sends', () => {
  const sent = (values: Partial<LaunchValues>) =>
    launchSubmission({ ...NOTHING, ...values }, PROFILES);

  it('is nothing for Custom without a command', () => {
    expect(sent({ command: ' \n\t\r\n' })).toBeNull();
  });

  it('is one token for each line of the Custom command, and no option of a profile', () => {
    const command = 'my program\r\n  --flag \n\nlast';
    expect(sent({ command, cwd: '/w', model: 'large', role: 'reviewer' })).toEqual({
      kind: 'custom',
      tokens: ['my program', '--flag', 'last'],
      cwd: '/w',
      name: undefined,
      detection: undefined,
    });
    expect(sent({ command: 'x', name: ' api ', detection: 'generic' })).toMatchObject({
      name: 'api',
      detection: 'generic',
    });
  });

  it('leaves out what is blank and what the profile does not take', () => {
    expect(sent({ profile: 'both', model: 'large' })).toEqual({
      kind: 'profile',
      profile: 'both',
      cwd: undefined,
      name: undefined,
      model: 'large',
      effort: undefined,
      role: undefined,
    });
    expect(sent({ profile: 'neither', model: 'large', effort: 'high' })).toMatchObject({
      model: undefined,
      effort: undefined,
    });
  });

  it('is what was entered below a role, and the role', () => {
    expect(sent({ profile: 'both', role: 'reviewer', effort: 'high' })).toMatchObject({
      kind: 'profile',
      profile: 'both',
      role: 'reviewer',
      model: undefined,
      effort: 'high',
    });
  });
});
