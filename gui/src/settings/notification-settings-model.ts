/**
 * The rows of the Settings panel's Notifications table and the switch each of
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

/**
 * The table, top to bottom: the rows the desktop can be told about first, in
 * the Desktop column's order, then the other notice kinds in theirs.
 */
export const NOTIFICATION_TABLE: readonly NotificationTableEntry[] = [
  ...DESKTOP_CATEGORIES,
  ...NOTICE_CATEGORIES.filter((row) => !isDesktopCategory(row)),
].map(entryOf);
