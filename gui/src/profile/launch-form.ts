/**
 * What the forms that open a window hold: the New window dialog and the screen
 * shown while no window is open. Both start from the CLI and folder of the last
 * launch, keep what the user entered over a profile list that arrives late, and
 * send the same request for the same input, so the rules live here once.
 */
import { get, writable, type Readable } from 'svelte/store';

import type { OpenWindowSubmission } from '../components/add-window-dialog-types';
import {
  initialLaunchChoice,
  mappedLaunchOptionValues,
  profileChoiceAfterReload,
  roleOpenRequest,
  type LaunchProfile,
} from './launch-profile-choices';
import type { MoreOptionsValues } from './more-options';
import type { ProfileMemory } from './profile-store';

/** Everything a form that opens a window can send. */
export interface LaunchValues extends MoreOptionsValues {
  /** The Custom command, one token per line. */
  command: string;
  cwd: string;
}

/** A launch profile as a form reads it when it picks one: with the folder it declares. */
export type OfferedProfile = Pick<LaunchProfile, 'id' | 'available'> & {
  cwd: string | null;
};

/** The values of one form, which only an open form holds. */
export interface LaunchForm extends Readable<LaunchValues> {
  /**
   * Starts anew on the CLI, folder and options of the last launch.
   *
   * @param folder the folder to start with instead, `null` for none
   * @returns the number of this opening, for {@link LaunchForm.reloaded}
   */
  open: (offered: readonly OfferedProfile[], folder: string | null) => number;
  /** Starts anew on `values`, which count as the user's own. Returns as {@link LaunchForm.open}. */
  openWith: (values: LaunchValues) => number;
  /** Forgets every value; until it is opened again, the form takes none. */
  close: () => void;
  /** Takes what the user entered. */
  edit: (values: Partial<LaunchValues>) => void;
  /** The user chose `profile` (`''` for Custom), which brings the options last launched with it. */
  chooseProfile: (profile: string) => void;
  /** Takes a role the form no longer offers out, without counting it as the user's edit. */
  settleRole: (role: string) => void;
  /** The user submitted, whatever becomes of it. */
  submitted: () => void;
  /**
   * Picks again from a profile list that was read, unless the user has edited or
   * submitted since the form opened.
   *
   * @param opening the opening the read was made for; the present one when left out
   * @returns the profile that was replaced, `null` when nothing changed
   */
  reloaded: (offered: readonly OfferedProfile[], opening?: number) => string | null;
}

const NO_VALUES: LaunchValues = {
  profile: '',
  command: '',
  cwd: '',
  name: '',
  role: '',
  model: '',
  effort: '',
  detection: '',
};

/** Creates a closed form that starts from what `memory` has of the last launch. */
export function createLaunchForm(memory: Pick<ProfileMemory, 'read'>): LaunchForm {
  const values = writable<LaunchValues>(NO_VALUES);
  let openings = 0;
  let isOpen = false;
  let touched = false;
  let submitted = false;
  let folderAsked: string | null = null;

  function begin(first: LaunchValues, isUsers: boolean): number {
    openings += 1;
    isOpen = true;
    touched = isUsers;
    submitted = false;
    values.set(first);
    return openings;
  }

  /** The model and effort last launched with `profile`; Custom has no id to look them up by. */
  function rememberedOptions(profile: string): Pick<LaunchValues, 'model' | 'effort'> {
    const record = profile === '' ? undefined : memory.read().options[profile];
    return { model: record?.model ?? '', effort: record?.effort ?? '' };
  }

  /** `id` with the folder asked for, else the one the profile declares, else the one used last. */
  function choice(offered: readonly OfferedProfile[], id: string): Partial<LaunchValues> {
    const profile = offered.find((entry) => entry.id === id);
    return {
      profile: id,
      cwd: folderAsked ?? profile?.cwd ?? memory.read().cwd ?? '',
      ...rememberedOptions(id),
    };
  }

  return {
    subscribe: values.subscribe,
    open: (offered, folder) => {
      folderAsked = folder;
      const first = initialLaunchChoice(offered, memory.read().profileId);
      return begin({ ...NO_VALUES, ...choice(offered, first) }, false);
    },
    openWith: (given) => {
      folderAsked = null;
      return begin(given, true);
    },
    close: () => {
      isOpen = false;
      values.set(NO_VALUES);
    },
    edit: (entered) => {
      if (isOpen) {
        touched = true;
        values.update((held) => ({ ...held, ...entered }));
      }
    },
    chooseProfile: (profile) => {
      if (isOpen) {
        touched = true;
        values.update((held) => ({ ...held, profile, ...rememberedOptions(profile) }));
      }
    },
    settleRole: (role) => {
      if (get(values).role !== role) {
        values.update((held) => ({ ...held, role }));
      }
    },
    submitted: () => {
      submitted = true;
    },
    reloaded: (offered, opening = openings) => {
      const previous = get(values).profile;
      const next = profileChoiceAfterReload({
        profiles: offered,
        rememberedId: memory.read().profileId,
        selected: previous,
        requestedIn: opening,
        openNow: isOpen ? openings : null,
        touched,
        submitted,
      });
      if (next === null) {
        return null;
      }
      values.update((held) => ({ ...held, ...choice(offered, next) }));
      return previous;
    },
  };
}

/**
 * What a form sends: the chosen profile, which the daemon expands into a
 * command of its own, or the Custom command's argument vector.
 *
 * A blank directory, name or option is left out: the core tells "not provided"
 * apart from an empty value, and validates both. `null` means that Custom has no
 * command yet, the one refusal a form makes by itself.
 */
export function launchSubmission(
  values: LaunchValues,
  profiles: readonly LaunchProfile[]
): OpenWindowSubmission | null {
  const { profile, role } = values;
  const cwd = values.cwd || undefined;
  const name = values.name.trim() || undefined;
  if (profile === '') {
    // One line is one token, so a path containing spaces needs no quoting.
    const tokens = values.command
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line !== '');
    const detection = values.detection.trim() || undefined;
    return tokens.length === 0 ? null : { kind: 'custom', tokens, cwd, name, detection };
  }
  if (role !== '') {
    // What was entered wins over the role's own; the role then gives the prompt only.
    return { kind: 'profile', cwd, name, ...roleOpenRequest(role, values, profiles) };
  }
  // An option is sent only when the profile maps it and can take it here: one typed and then
  // hidden by choosing another profile must not slip into a launch that does not offer it.
  const { model, effort } = mappedLaunchOptionValues(profiles, profile, values);
  return {
    kind: 'profile',
    profile,
    cwd,
    name,
    model: model || undefined,
    effort: effort || undefined,
    role: undefined,
  };
}
