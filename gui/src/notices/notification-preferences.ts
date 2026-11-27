import { NOTICE_CATEGORIES, type NoticeCategory } from './notice-model';

/** The `localStorage` key the preferences are kept under. */
export const NOTIFICATION_PREFERENCES_KEY = 'yagura.notification-preferences';

const FORMAT_VERSION = 1;

/** The rows of the Desktop column: the permission requests and the two window calls. */
export const DESKTOP_CATEGORIES = ['permission-requests', 'needs-approval', 'needs-input'] as const;

/** One row of the Desktop column. */
export type DesktopCategory = (typeof DESKTOP_CATEGORIES)[number];

/**
 * Which notice kinds the user lets appear, one switch per settings row: on
 * the notification bar (`inApp`) and as the system's notifications
 * (`desktop`).
 */
export interface NotificationPreferences {
  inApp: Readonly<Record<NoticeCategory, boolean>>;
  desktop: Readonly<Record<DesktopCategory, boolean>>;
}

/** The two columns of switches, by the key each is stored under. */
export type PreferenceColumn = keyof NotificationPreferences;

/** The rows a column has. */
export type PreferenceRow<C extends PreferenceColumn> = keyof NotificationPreferences[C];

function allOnInApp(): Record<NoticeCategory, boolean> {
  return Object.fromEntries(NOTICE_CATEGORIES.map((row) => [row, true])) as Record<
    NoticeCategory,
    boolean
  >;
}

function allOnDesktop(): Record<DesktopCategory, boolean> {
  return Object.fromEntries(DESKTOP_CATEGORIES.map((row) => [row, true])) as Record<
    DesktopCategory,
    boolean
  >;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** `column` with the rows `stored` holds as a boolean switched to that value. */
function readColumn<R extends NoticeCategory | DesktopCategory>(
  column: Record<R, boolean>,
  stored: unknown
): Record<R, boolean> {
  if (!isRecord(stored)) {
    return column;
  }
  for (const row of Object.keys(column) as R[]) {
    const value = stored[row];
    if (typeof value === 'boolean') {
      column[row] = value;
    }
  }
  return column;
}

/**
 * Reads the stored preferences. Anything that cannot be read as the current
 * format — nothing stored, broken JSON, another version, a column that is
 * not a record, a value that is not a boolean — reads as on, so a lost
 * setting never silences a notice. A column is read on its own, so text
 * stored before the Desktop column existed keeps its in-app rows. Keys it
 * does not know are dropped.
 * @param raw the stored text, `null` when nothing is stored
 */
export function readPreferences(raw: string | null): NotificationPreferences {
  let parsed: unknown = null;
  if (raw !== null) {
    try {
      parsed = JSON.parse(raw);
    } catch {
      parsed = null;
    }
  }
  const stored: Record<string, unknown> =
    isRecord(parsed) && parsed.v === FORMAT_VERSION ? parsed : {};
  return {
    inApp: readColumn(allOnInApp(), stored.inApp),
    desktop: readColumn(allOnDesktop(), stored.desktop),
  };
}

/**
 * The text to store for the preferences: the format version and only the
 * rows it knows.
 * @param prefs the preferences to store
 */
export function writePreferences(prefs: NotificationPreferences): string {
  const inApp = Object.fromEntries(NOTICE_CATEGORIES.map((row) => [row, prefs.inApp[row]]));
  const desktop = Object.fromEntries(DESKTOP_CATEGORIES.map((row) => [row, prefs.desktop[row]]));
  return JSON.stringify({ v: FORMAT_VERSION, inApp, desktop });
}

/**
 * New preferences with one row of one column switched; the ones given, and
 * the other column, are left unchanged.
 * @param prefs the current preferences
 * @param column the column the row is switched in
 * @param row the row to switch
 * @param enabled whether that kind may appear where the column says
 */
export function withPreference<C extends PreferenceColumn>(
  prefs: NotificationPreferences,
  column: C,
  row: PreferenceRow<C>,
  enabled: boolean
): NotificationPreferences {
  return { ...prefs, [column]: { ...prefs[column], [row]: enabled } };
}
