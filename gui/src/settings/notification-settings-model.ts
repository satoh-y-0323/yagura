/**
 * The rows of the Settings page's Notifications table and the switch each of
 * its two columns has in that row. Pure data: the component renders these and
 * the shell owns the preferences the switches change.
 */
import { NOTICE_CATEGORIES, type NoticeCategory } from '../notices/notice-model';
import { DESKTOP_CATEGORIES, type DesktopCategory } from '../notices/notification-preferences';

/**
 * One row of the table: a notice kind, or the permission requests, which the
 * app always shows as a dialog and so have no in-app switch.
 */
export type NotificationTableRow = NoticeCategory | 'permission-requests';

/** What one row of the table holds. */
export interface NotificationTableEntry {
  row: NotificationTableRow;
  /** The row of the In app column's switch, `null` when the row always shows in the app. */
  inApp: NoticeCategory | null;
  /** The row of the Desktop column's switch, `null` when the kind is never sent to the desktop. */
  desktop: DesktopCategory | null;
}

function isDesktopCategory(row: NotificationTableRow): row is DesktopCategory {
  return (DESKTOP_CATEGORIES as readonly NotificationTableRow[]).includes(row);
}

function entryOf(row: NotificationTableRow): NotificationTableEntry {
  return {
    row,
    inApp: row === 'permission-requests' ? null : row,
    desktop: isDesktopCategory(row) ? row : null,
  };
}

/** The parts of the table: what waits for the user, and what only tells them something. */
export type NotificationGroupId = 'needs-you' | 'for-your-information';

/** One part of the table and its rows, top to bottom. */
export interface NotificationGroup {
  id: NotificationGroupId;
  entries: readonly NotificationTableEntry[];
}

const NEEDS_YOU: readonly NotificationTableRow[] = [
  'permission-requests',
  'needs-approval',
  'needs-input',
];

/** The table, top to bottom; a notice kind that is not named above only tells something. */
export const NOTIFICATION_GROUPS: readonly NotificationGroup[] = [
  { id: 'needs-you', entries: NEEDS_YOU.map(entryOf) },
  {
    id: 'for-your-information',
    entries: NOTICE_CATEGORIES.filter((row) => !NEEDS_YOU.includes(row)).map(entryOf),
  },
];
