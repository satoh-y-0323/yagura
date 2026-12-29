/** The sections of the Settings page, in the order its nav lists them: what is changed most often first. */
export const SETTINGS_SECTIONS = [
  'permissions',
  'notifications',
  'appearance',
  'keyboard',
  'profiles',
  'roles',
  'integrations',
] as const;

/** One section of the Settings page. */
export type SettingsSection = (typeof SETTINGS_SECTIONS)[number];

/** The section the page shows the first time it opens while the app runs. */
export const FIRST_SETTINGS_SECTION: SettingsSection = 'permissions';

/** The focus scope of a section, so a request can name a place inside it. */
export function settingsSectionScope(section: SettingsSection): string {
  return `section:${section}`;
}
