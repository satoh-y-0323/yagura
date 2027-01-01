import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { LaunchProfile } from './launch-profile-choices';
import { setOptions, type MoreOptionsValues } from './more-options';

const AXIS = { aliases: [] };

function profile(id: string, overrides: Partial<LaunchProfile>): LaunchProfile {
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

const PROFILES = [profile('both', {}), profile('neither', { model: null, effort: null })];

const NOTHING: MoreOptionsValues = {
  profile: 'both',
  role: '',
  model: '',
  effort: '',
  name: '',
  detection: '',
};

function told(values: Partial<MoreOptionsValues>): string[] {
  return setOptions({ ...NOTHING, ...values }, PROFILES).map(({ key, value }) => `${key} ${value}`);
}

describe('setOptions: what More options holds that Open would send', () => {
  it('tells nothing while every field has its default', () => {
    expect(told({})).toEqual([]);
    expect(told({ name: '  ' })).toEqual([]);
  });

  it('tells each value that is set, in the order of the fields', () => {
    expect(told({ role: 'reviewer', model: 'large', effort: 'high', name: ' api ' })).toEqual([
      'role reviewer',
      'model large',
      'effort high',
      'name api',
    ]);
  });

  it('leaves out what the profile does not take, and what belongs to the other kind of window', () => {
    expect(told({ profile: 'neither', model: 'large', effort: 'high' })).toEqual([]);
    expect(told({ detection: 'mine' })).toEqual([]);
    expect(told({ profile: '', role: 'reviewer', model: 'large', detection: 'mine' })).toEqual([
      'detection mine',
    ]);
  });

  it('writes no hidden character of a value on the screen', () => {
    const [option] = setOptions({ ...NOTHING, model: 'a\u202Eb' }, PROFILES);
    expect(option?.value).toBe(sanitizeForDisplay('a\u202Eb'));
    expect(option?.value).not.toContain('\u202E');
  });
});
