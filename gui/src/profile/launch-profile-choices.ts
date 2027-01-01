/**
 * The choices every launch-profile picker offers: the profile options, the
 * model / effort fields the chosen profile maps, and which of that text is
 * kept for the chosen profile. The window dialog, the role table and the plan
 * board all read these, so the three pickers cannot drift apart.
 */
import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
import type { UiText } from '../display/ui-text';
import type { RoleEntry, RoleInfo } from '../ipc/plan-boundary';
import type {
  LaunchOptionInfo,
  ProfileCapability,
  ProfileGuidance,
  ProfileLimit,
  ProfileUnavailableKind,
} from '../ipc/session-client';
import { continuing, forms } from '../ui-messages';

/** The least of a daemon profile entry the pickers read. */
export interface LaunchProfile {
  id: string;
  displayName: DisplayLine;
  available: boolean;
  reason: DisplayLine | null;
  unavailableKind: ProfileUnavailableKind | null;
  model: LaunchOptionInfo | null;
  effort: LaunchOptionInfo | null;
  /** What the profile cannot do on this host, apart from `available`. */
  limits: readonly ProfileLimit[];
  /** Whether yagura can hand a window of this profile a role. */
  takesRole: boolean;
  /** Whether a window of this profile can be opened with its first request. */
  takesLaunchPrompt: boolean;
}

/** One option a profile select renders. */
export interface ProfileChoice {
  id: string;
  displayName: DisplayLine;
  available: boolean;
  reason: DisplayLine | null;
  unavailableKind: ProfileUnavailableKind | null;
}

/** One launch-option field the chosen profile maps, with its alias candidates. */
export interface LaunchOptionAxis {
  key: 'model' | 'effort';
  aliases: LaunchOptionInfo['aliases'];
}

/** The model / effort text of a picker. */
export interface LaunchOptionValues {
  model: string;
  effort: string;
}

/**
 * Every profile, in the order given. A non-blank selection the list no longer
 * holds is kept as a choice of its own: a `<select>` cannot show a value it
 * has no option for, and would otherwise show another profile as chosen.
 */
export function profileChoices(
  profiles: readonly LaunchProfile[],
  selected: string
): ProfileChoice[] {
  const choices = profiles.map((profile) => ({
    id: profile.id,
    displayName: profile.displayName,
    available: profile.available,
    reason: profile.reason,
    unavailableKind: profile.unavailableKind,
  }));
  if (selected === '' || profiles.some((profile) => profile.id === selected)) {
    return choices;
  }
  return [
    ...choices,
    {
      id: selected,
      displayName: sanitizeForDisplay(selected),
      available: false,
      reason: null,
      unavailableKind: null,
    },
  ];
}

/**
 * The selection a launch dialog opens on: the remembered profile when the list
 * holds it and it can be launched, else the first launchable profile in list
 * order, else `''` for the Custom form.
 */
export function initialLaunchChoice(
  offered: readonly Pick<LaunchProfile, 'id' | 'available'>[],
  rememberedId: string | null
): string {
  const remembered = offered.find((entry) => entry.id === rememberedId && entry.available);
  return (remembered ?? offered.find((entry) => entry.available))?.id ?? '';
}

/** What decides whether a reloaded profile list re-picks the selection of an open dialog. */
export interface ProfileReload {
  /** The reloaded list, in the order it is offered. */
  profiles: readonly Pick<LaunchProfile, 'id' | 'available'>[];
  /** The profile remembered from the last launch, `null` for none. */
  rememberedId: string | null;
  /** The current selection; `''` is Custom. */
  selected: string;
  /** The opening of the dialog the reload was started from. */
  requestedIn: number;
  /** The opening the dialog shows now, `null` while it is closed. */
  openNow: number | null;
  /** Whether the user changed any value the dialog sends in this opening. */
  touched: boolean;
  /** Whether the user submitted in this opening, even one the dialog or the daemon refused. */
  submitted: boolean;
}

/**
 * The selection to switch to once the reloaded list arrives, `''` for Custom,
 * or `null` to change nothing. Only an opening the user has neither edited
 * nor submitted is re-picked, so a late answer never overwrites their input.
 */
export function profileChoiceAfterReload(reload: ProfileReload): string | null {
  if (reload.openNow !== reload.requestedIn || reload.touched || reload.submitted) {
    return null;
  }
  const choice = initialLaunchChoice(reload.profiles, reload.rememberedId);
  return choice === reload.selected ? null : choice;
}

/**
 * The wording for why a profile is unavailable, from `wording` for a kind
 * this build knows. A daemon that names no kind, or one this build does not
 * know, is answered with its own reason text.
 */
export function unavailableText(
  kind: ProfileUnavailableKind | null,
  reason: DisplayLine | null,
  wording: Readonly<Record<Exclude<ProfileUnavailableKind, 'unknown'>, UiText>>
): UiText | DisplayLine | null {
  if (kind === null || kind === 'unknown') {
    return reason;
  }
  return wording[kind];
}

/** What a profile option reads: its name, then why it cannot be chosen when it cannot. */
export function profileChoiceLabel(choice: ProfileChoice): UiText | DisplayLine {
  const why = unavailableText(choice.unavailableKind, choice.reason, forms.profileUnavailableShort);
  return why === null
    ? choice.displayName
    : forms.profileChoiceUnavailable(choice.displayName, why);
}

/** The axes the chosen profile maps, model before effort; none for an unlisted profile. */
export function launchOptionAxes(
  profiles: readonly LaunchProfile[],
  profileId: string
): LaunchOptionAxis[] {
  const profile = profiles.find((entry) => entry.id === profileId);
  if (profile === undefined) {
    return [];
  }
  const axes: LaunchOptionAxis[] = [];
  if (profile.model !== null) {
    axes.push({ key: 'model', aliases: profile.model.aliases });
  }
  if (profile.effort !== null) {
    axes.push({ key: 'effort', aliases: profile.effort.aliases });
  }
  return axes;
}

/** The limit `profileId` has on `capability`, `null` for no such limit or an unlisted profile. */
export function profileLimit(
  profiles: readonly Pick<LaunchProfile, 'id' | 'limits'>[],
  profileId: string,
  capability: ProfileCapability
): ProfileLimit | null {
  const profile = profiles.find((entry) => entry.id === profileId);
  return profile?.limits.find((limit) => limit.capability === capability) ?? null;
}

/** Why a launch-option field cannot be used with the chosen profile here, and what to do instead. */
export interface LaunchOptionLimit {
  reason: UiText;
  guidance: ProfileGuidance | null;
}

/** The limit that disables the `key` field of the chosen profile, `null` when the field is usable. */
export function launchOptionLimit(
  profiles: readonly LaunchProfile[],
  profileId: string,
  key: 'model' | 'effort'
): LaunchOptionLimit | null {
  const limit = profileLimit(profiles, profileId, key);
  if (limit === null) {
    return null;
  }
  return {
    reason: key === 'model' ? forms.modelLimited : forms.effortLimited,
    guidance: limit.guidance,
  };
}

function isLimited(profile: LaunchProfile, capability: 'model' | 'effort'): boolean {
  return profile.limits.some((limit) => limit.capability === capability);
}

/**
 * Blanks the text of an axis the chosen profile does not map or cannot take
 * here, so a field the picker hides or disables is never saved or sent. An
 * unlisted profile's axes cannot be known, so its text is left as entered for
 * the daemon to judge.
 */
export function mappedLaunchOptionValues(
  profiles: readonly LaunchProfile[],
  profileId: string,
  values: LaunchOptionValues
): LaunchOptionValues {
  const profile = profiles.find((entry) => entry.id === profileId);
  if (profile === undefined) {
    return { model: values.model, effort: values.effort };
  }
  return {
    model: profile.model === null || isLimited(profile, 'model') ? '' : values.model,
    effort: profile.effort === null || isLimited(profile, 'effort') ? '' : values.effort,
  };
}

/** One option of the Role picker: the role, how it reads, and why it cannot be chosen when it cannot. */
export interface RoleChoice {
  name: string;
  label: UiText | DisplayLine;
  unavailableReason: UiText | null;
}

/**
 * The Role picker's options, one per role in table order; none when the
 * table has no row. A role whose profile the list holds and which gives its
 * windows no way to read a role cannot be chosen. A profile the list does
 * not hold is not judged: it is told by its id and the daemon refuses the
 * launch itself.
 */
export function roleChoices(
  roles: readonly RoleInfo[],
  profiles: readonly Pick<LaunchProfile, 'id' | 'displayName' | 'takesRole'>[]
): RoleChoice[] {
  return roles.map((role) => {
    const profile = profiles.find((entry) => entry.id === role.profile);
    const profileName = profile?.displayName ?? sanitizeForDisplay(role.profile);
    if (profile !== undefined && !profile.takesRole) {
      return {
        name: role.name,
        label: forms.roleChoiceUnavailable(
          role.displayName,
          profileName,
          forms.roleUnavailableReason
        ),
        unavailableReason: forms.roleUnavailableReason,
      };
    }
    const parts: DisplayLine[] = [profileName];
    if (role.model !== null) {
      parts.push(sanitizeForDisplay(role.model));
    }
    if (role.effort !== null) {
      parts.push(sanitizeForDisplay(role.effort));
    }
    return {
      name: role.name,
      label: forms.roleChoiceLabel(role.displayName, parts, role.prompt.state),
      unavailableReason: null,
    };
  });
}

/** What choosing a role fills in below it: the row's profile, model and effort as text. */
export function roleLaunchValues(
  roles: readonly RoleEntry[],
  name: string
): (LaunchOptionValues & { profile: string }) | null {
  const role = roles.find((entry) => entry.name === name);
  if (role === undefined) {
    return null;
  }
  return { profile: role.profile, model: role.model ?? '', effort: role.effort ?? '' };
}

/** What a launch with a role sends. */
export interface RoleOpenRequest {
  role: string;
  profile: string;
  model: string | undefined;
  effort: string | undefined;
}

/**
 * What a launch with `role` sends: the profile, model and effort as entered
 * below, which win over the role's own once changed, and the role, which then
 * only gives the window its prompt. Text of an axis the profile does not map
 * is left out, as in every other launch.
 */
export function roleOpenRequest(
  role: string,
  entered: LaunchOptionValues & { profile: string },
  profiles: readonly LaunchProfile[]
): RoleOpenRequest {
  const mapped = mappedLaunchOptionValues(profiles, entered.profile, entered);
  return {
    role,
    profile: entered.profile,
    model: mapped.model !== '' ? mapped.model : undefined,
    effort: mapped.effort !== '' ? mapped.effort : undefined,
  };
}

/** Why a launch profile cannot be chosen while a role is: the line beside it, and the full reason. */
export interface ProfileBlock {
  short: UiText;
  why: UiText;
}

/** The block on `profileId` while a role is chosen; `null` for a profile that can take one or that is not listed. */
export function profileRoleBlock(
  profiles: readonly Pick<LaunchProfile, 'id' | 'takesRole'>[],
  profileId: string
): ProfileBlock | null {
  const profile = profiles.find((entry) => entry.id === profileId);
  if (profile === undefined || profile.takesRole) {
    return null;
  }
  return { short: forms.profileRoleBlockShort, why: forms.profileRoleBlockWhy };
}

/** The block on `profileId` where a window is opened with its first request; `null` for a profile that can take one. */
export function launchPromptBlock(
  profiles: readonly Pick<LaunchProfile, 'id' | 'limits' | 'takesLaunchPrompt'>[],
  profileId: string
): ProfileBlock | null {
  const profile = profiles.find((entry) => entry.id === profileId);
  if (profile === undefined) {
    return null;
  }
  if (profileLimit(profiles, profileId, 'launch_prompt') !== null) {
    return { short: continuing.cliLimitedShort, why: continuing.cliLimitedWhy };
  }
  return profile.takesLaunchPrompt
    ? null
    : { short: continuing.cliTakesNoRequestShort, why: continuing.cliTakesNoRequestWhy };
}

/** Why the Custom command cannot be chosen while a role is. */
export function customRoleBlock(): UiText {
  return forms.customRoleBlock;
}
