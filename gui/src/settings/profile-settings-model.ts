/**
 * Pure decisions behind the Settings page's Profiles section. No IPC, no DOM:
 * the component renders these rows and hands the switch back to its caller.
 */
import type { ProfileOption } from '../components/add-window-dialog-types';
import type { DisplayLine } from '../display/untrusted-text';
import type { UiText } from '../display/ui-text';
import type { ProfileGuidance } from '../ipc/session-client';
import type { RoleInfo } from '../ipc/plan-boundary';
import { unavailableText } from '../profile/launch-profile-choices';
import { settings } from '../ui-messages';

/** What a ready profile cannot do on this host, and what its profile says to do instead. */
export interface ProfileLimitNote {
  /** One line per limit. */
  items: readonly (UiText | DisplayLine)[];
  /** The first guidance a limit carries, `null` when none does. */
  guidance: ProfileGuidance | null;
}

/** What one row of the Profiles section shows. */
export interface ProfileSettingsRow {
  /** The profile identifier. */
  id: string;
  /** `id` for display. */
  displayId: DisplayLine;
  /** The profile's declared display name. */
  displayName: DisplayLine;
  /** The argv the daemon would run, on one line. */
  commandLine: DisplayLine;
  /** Whether the profile currently resolves to something launchable. */
  isReady: boolean;
  /**
   * The profile's state in words. Not ready reads "Not found" only for a
   * program that could not be found, "Unavailable" for every other reason.
   */
  stateLabel: UiText;
  /** Why the profile is not ready, `null` when it is or when the daemon gave no reason. */
  unavailableLine: UiText | null;
  /** The profile's own install guidance, shown under the heading; `null` when it has none. */
  guidance: ProfileGuidance | null;
  /** Whether the user left this profile switched on. */
  enabled: boolean;
  /**
   * The display names of the roles that still point at this profile, only
   * while it is disabled: those roles' tasks cannot open windows until it is
   * switched back on.
   */
  rolesUsing: readonly DisplayLine[];
  /** What this profile cannot do here although it is launchable; `null` when nothing. */
  limitNote: ProfileLimitNote | null;
}

/** The profile a switch press is about: its id to send, and its id as the row shows it. */
export type ProfileSwitchTarget = Pick<ProfileSettingsRow, 'id' | 'displayId'>;

/** Names the roles whose profile is exactly `profileId`, in table order. */
export function rolesUsingProfile(
  roles: readonly RoleInfo[],
  profileId: string
): readonly DisplayLine[] {
  return roles.filter((role) => role.profile === profileId).map((role) => role.displayName);
}

function stateLabel(profile: ProfileOption): UiText {
  if (profile.available) {
    return settings.profileReady;
  }
  return profile.unavailableKind === 'not_found'
    ? settings.profileNotFound
    : settings.profileUnavailable;
}

function unavailableLine(profile: ProfileOption): UiText | null {
  if (profile.available) {
    return null;
  }
  const why = unavailableText(
    profile.unavailableKind,
    profile.reason,
    settings.profileUnavailableReason
  );
  return why === null ? null : settings.profileCannotStart(why);
}

function limitNoteOf(profile: ProfileOption): ProfileLimitNote | null {
  if (profile.limits.length === 0) {
    return null;
  }
  return {
    items: profile.limits.map((limit) =>
      limit.capability === 'unknown' ? limit.reason : settings.profileLimitItem[limit.capability]
    ),
    guidance: profile.limits.find((limit) => limit.guidance !== null)?.guidance ?? null,
  };
}

/** Builds one row per profile, in the order the profiles arrived in. */
export function profileSettingsRows(
  profiles: readonly ProfileOption[],
  roles: readonly RoleInfo[]
): ProfileSettingsRow[] {
  return profiles.map((profile) => ({
    id: profile.id,
    displayId: profile.displayId,
    displayName: profile.displayName,
    commandLine: profile.displayCommand,
    isReady: profile.available,
    stateLabel: stateLabel(profile),
    unavailableLine: unavailableLine(profile),
    guidance:
      !profile.available && profile.unavailableKind === 'needs_native_program'
        ? profile.guidance
        : null,
    enabled: profile.enabled,
    rolesUsing: profile.enabled ? [] : rolesUsingProfile(roles, profile.id),
    limitNote: limitNoteOf(profile),
  }));
}

/**
 * The profiles whose switch is being saved, each with how many saves for it
 * are in flight, so one profile's save finishing never clears another's.
 */
export type ProfileSaves = ReadonlyMap<string, number>;

/** The focus scope of a profile's row, so a request can name a place inside it. */
export function profileRowScope(id: string): string {
  return `profile:${id}`;
}

/** No profile is being saved. */
export const noProfileSaves: ProfileSaves = new Map();

/** `saves` with one more save in flight for `id`. */
export function beginProfileSave(saves: ProfileSaves, id: string): ProfileSaves {
  return new Map(saves).set(id, (saves.get(id) ?? 0) + 1);
}

/**
 * `saves` with one save for `id` finished. `id` stops saving once every save
 * started for it has finished; finishing one that was not saving changes nothing.
 */
export function endProfileSave(saves: ProfileSaves, id: string): ProfileSaves {
  const count = saves.get(id);
  if (count === undefined) {
    return saves;
  }
  const next = new Map(saves);
  if (count > 1) {
    next.set(id, count - 1);
  } else {
    next.delete(id);
  }
  return next;
}

/** Whether a save for `id` is in flight. */
export function isProfileSaving(saves: ProfileSaves, id: string): boolean {
  return saves.has(id);
}
