import { describe, expect, it } from 'vitest';

import { NOTICE_CATEGORIES } from '../notices/notice-model';
import { DESKTOP_CATEGORIES } from '../notices/notification-preferences';
import { NOTIFICATION_GROUPS } from './notification-settings-model';

describe('NOTIFICATION_GROUPS', () => {
  const entries = NOTIFICATION_GROUPS.flatMap((group) => group.entries);

  it('has a row for every kind, and no kind twice', () => {
    const rows = entries.map((entry) => entry.row);

    expect(new Set(rows)).toEqual(new Set([...NOTICE_CATEGORIES, ...DESKTOP_CATEGORIES]));
    expect(rows).toHaveLength(new Set(rows).size);
  });

  it('has every switch of both columns', () => {
    const switchesOf = (column: 'inApp' | 'desktop') =>
      new Set(entries.map((entry) => entry[column]).filter((kind) => kind !== null));

    expect(switchesOf('inApp')).toEqual(new Set(NOTICE_CATEGORIES));
    expect(switchesOf('desktop')).toEqual(new Set(DESKTOP_CATEGORIES));
  });
});
