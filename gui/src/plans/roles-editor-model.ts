import type { UiText } from '../display/ui-text';
import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
import type { RoleEntry } from '../ipc/plan-boundary';
import { profileLimit, type LaunchProfile } from '../profile/launch-profile-choices';
import type { RoleDraftRow } from '../settings/settings-drafts';
import { plans } from '../ui-messages';

/** One choice of the Default role picker: the row's name and that name for display. */
export interface DefaultRoleChoice {
  name: string;
  label: DisplayLine;
}

/**
 * Why a task of a role that uses `profileId` cannot open a window here,
 * `null` when it can or the profile is unknown. Only a profile that cannot
 * take the task's instruction at launch is noted.
 */
export function roleLaunchNote(
  profiles: readonly Pick<LaunchProfile, 'id' | 'displayName' | 'limits'>[],
  profileId: string
): UiText | null {
  const limit = profileLimit(profiles, profileId, 'launch_prompt');
  const profile = profiles.find((entry) => entry.id === profileId);
  if (limit === null || profile === undefined) {
    return null;
  }
  return plans.roleLaunchLimited(profile.displayName, limit.guidance?.text ?? null);
}

/** The role table as the rows a draft of it holds: every field is text, blank meaning not set. */
export function roleDraftRows(roles: readonly RoleEntry[]): RoleDraftRow[] {
  return roles.map((role) => ({
    name: role.name,
    profile: role.profile,
    model: role.model ?? '',
    effort: role.effort ?? '',
  }));
}

/**
 * The default role once the rows are edited: kept while a row still carries
 * its name, `null` once that row is deleted or renamed.
 */
export function defaultRoleAfterEdit(
  defaultRole: string | null,
  rows: readonly { name: string }[]
): string | null {
  return rows.some((row) => row.name === defaultRole) ? defaultRole : null;
}

/** The Default role picker's choices, one per row in row order; a row's name may be one just typed. */
export function defaultRoleChoices(rows: readonly { name: string }[]): DefaultRoleChoice[] {
  return rows.map((row) => ({ name: row.name, label: sanitizeForDisplay(row.name) }));
}
