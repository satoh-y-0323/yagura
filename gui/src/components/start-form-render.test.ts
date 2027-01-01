/**
 * What the screen for the first window draws from what it is given: which parts
 * there are, and in which order they are read.
 */
import { render } from 'svelte/server';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import { defaultKeysFor } from '../keymap/default-keymap';
import type { LaunchValues } from '../profile/launch-form';
import componentStyles from '../styles/components.css?raw';
import { buttons, describeReopenOffer, forms, workArea } from '../ui-messages';
import type { ProfileOption } from './add-window-dialog-types';
import StartForm from './StartForm.svelte';

const noop = (): void => undefined;

function profile(id: string, overrides: Partial<ProfileOption> = {}): ProfileOption {
  const shown = sanitizeForDisplay(id);
  return {
    id,
    displayId: shown,
    displayName: shown,
    displayDetection: null,
    displayDetectionWarning: null,
    cwd: null,
    displayCommand: shown,
    available: true,
    reason: null,
    unavailableKind: null,
    guidance: null,
    model: { aliases: [] },
    effort: null,
    enabled: true,
    limits: [],
    takesRole: true,
    takesLaunchPrompt: true,
    ...overrides,
  };
}

const VALUES: LaunchValues = {
  profile: 'painter',
  command: '',
  cwd: '/work',
  name: '',
  role: '',
  model: '',
  effort: '',
  detection: '',
};

function drawn(props: Record<string, unknown> = {}): string {
  return render(StartForm, {
    props: {
      keys: defaultKeysFor('linux'),
      platform: 'linux',
      reopen: null,
      onChooseWindows: noop,
      isProfileListRead: true,
      profileWarning: null,
      profileOptions: [
        profile('painter'),
        profile('zeppelin', { available: false, unavailableKind: 'not_found' }),
      ],
      values: VALUES,
      onProfileChange: noop,
      onEdit: noop,
      onBrowse: noop,
      isDropTarget: false,
      onSubmitAttempt: noop,
      onSubmit: () => Promise.resolve(),
      isUserHere: () => true,
      onMoreOptions: noop,
      ...props,
    },
  }).body;
}

/** Where each of `texts` starts in what a user reads of `html`; -1 for one that is not there. */
function places(html: string, texts: readonly string[]): number[] {
  const words = html.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ');
  return texts.map((text) => words.indexOf(` ${text} `));
}

describe('a reason told under the buttons', () => {
  it('breaks anywhere, so a long one without a space is read whole', () => {
    const rule = /^\.form-error \{([^}]*)\}/m.exec(componentStyles)?.[1];
    expect(rule).toContain('overflow-wrap: anywhere;');
  });
});

describe('the screen for the first window', () => {
  it('has the offer to reopen, the CLI, the folder, the buttons and the keys, in that order', () => {
    const offer = { count: 2, savedAtEpochS: null };
    const order = places(drawn({ reopen: offer }), [
      describeReopenOffer(2, null),
      buttons.chooseWindows,
      forms.profileLegend,
      'painter',
      `zeppelin ${forms.profileUnavailableShort.not_found}`,
      forms.customCommand,
      forms.cwdLabel,
      forms.browseButton,
      workArea.openWindow,
      workArea.moreOptions,
      workArea.commands,
      workArea.settings,
    ]);
    expect(order).not.toContain(-1);
    expect(order).toEqual([...order].sort((a, b) => a - b));
  });

  it('asks for a command between the CLI and the folder, only once Custom command is chosen', () => {
    expect(places(drawn(), [forms.commandLabel])).toEqual([-1]);
    const order = places(drawn({ values: { ...VALUES, profile: '' } }), [
      forms.customCommand,
      forms.commandLabel,
      forms.cwdLabel,
    ]);
    expect(order).not.toContain(-1);
    expect(order).toEqual([...order].sort((a, b) => a - b));
  });

  it('tells a model it would send although it has no field for one', () => {
    expect(places(drawn(), [forms.modelLabel])).toEqual([-1]);
    const html = drawn({ values: { ...VALUES, model: 'large' } });
    expect(places(html, [`${forms.modelLabel} large`])).not.toContain(-1);
  });

  it('offers no CLI before the profiles were asked for, and says why when they cannot be read', () => {
    const offer = { count: 1, savedAtEpochS: null };
    const early = drawn({ isProfileListRead: false, profileOptions: [], reopen: offer });
    expect(places(early, [forms.profileLegend, workArea.openWindow])).toEqual([-1, -1]);
    expect(places(early, [buttons.chooseWindows])).not.toContain(-1);

    const warning = sanitizeForDisplay('the profiles cannot be read');
    const unread = drawn({ profileOptions: [], profileWarning: warning });
    expect(places(unread, [warning, workArea.openWindow])).not.toContain(-1);
  });
});

describe('the example in the Folder field', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it.each([
    ['Win32', forms.cwdPlaceholder.windows, 'C:\\'],
    ['MacIntel', forms.cwdPlaceholder.mac, '/Users/'],
    ['Linux x86_64', forms.cwdPlaceholder.linux, '/home/'],
  ])('is a path of the system on %s', (platform, example, start) => {
    vi.stubGlobal('navigator', { platform });
    expect(example).toContain(` ${start}`);
    expect(drawn()).toContain(`placeholder="${example}"`);
  });
});
