import { describe, it, expect } from 'vitest';

import type { NoticeCategory } from './notice-model';
import type { NotificationPreferences } from './notification-preferences';

// `satisfies` makes the compiler hold this list to exactly the rows `NoticeCategory` names.
const ROW_SET = {
  'needs-approval': true,
  'needs-input': true,
  'window-exits': true,
  reconnected: true,
  'failed-actions': true,
  'setup-problems': true,
  'last-session': true,
} satisfies Record<NoticeCategory, true>;
const ROWS = Object.keys(ROW_SET) as NoticeCategory[];

/** The rows of the Desktop column: the two window calls and the permission requests. */
type DesktopRow = 'permission-requests' | 'needs-approval' | 'needs-input';
const DESKTOP_ROWS: readonly DesktopRow[] = [
  'permission-requests',
  'needs-approval',
  'needs-input',
];

const ALL_ON: NotificationPreferences = {
  inApp: Object.fromEntries(ROWS.map((row) => [row, true])) as Record<NoticeCategory, boolean>,
  desktop: Object.fromEntries(DESKTOP_ROWS.map((row) => [row, true])) as Record<
    DesktopRow,
    boolean
  >,
};

function allOnExcept(row: NoticeCategory): NotificationPreferences {
  return { ...ALL_ON, inApp: { ...ALL_ON.inApp, [row]: false } };
}

function desktopOffFor(row: DesktopRow): NotificationPreferences {
  return { ...ALL_ON, desktop: { ...ALL_ON.desktop, [row]: false } };
}

async function load() {
  return await import('./notification-preferences');
}

describe('readPreferences', () => {
  it.each([
    ['nothing stored', null],
    ['an empty string', ''],
    ['text that is not JSON', 'not json'],
    ['truncated JSON', '{"v":1,"inApp":{'],
    ['a JSON array', '[]'],
    ['JSON null', 'null'],
    ['a JSON number', '42'],
    ['a JSON string', '"x"'],
    ['an object with neither key', '{}'],
  ])('reads %s as every row on', async (_name, raw) => {
    const { readPreferences } = await load();
    expect(readPreferences(raw)).toEqual(ALL_ON);
  });

  it('has exactly the seven rows, each on by default', async () => {
    const { readPreferences } = await load();
    const prefs = readPreferences(null);
    expect(Object.keys(prefs.inApp).sort()).toEqual([...ROWS].sort());
    expect(Object.values(prefs.inApp).every((on) => on === true)).toBe(true);
  });

  it('has exactly the three desktop rows, each on by default', async () => {
    const { readPreferences } = await load();
    const prefs = readPreferences(null);
    expect(Object.keys(prefs.desktop).sort()).toEqual([...DESKTOP_ROWS].sort());
    expect(Object.values(prefs.desktop).every((on) => on === true)).toBe(true);
  });

  it.each([
    ['an array', [false, false]],
    ['null', null],
    ['a string', 'off'],
    ['a number', 0],
  ])('reads every desktop row on when desktop is %s', async (_name, desktop) => {
    const { readPreferences } = await load();
    expect(readPreferences(JSON.stringify({ v: 1, inApp: {}, desktop })).desktop).toEqual(
      ALL_ON.desktop
    );
  });

  it('reads a desktop value that is not a boolean as on and keeps the desktop rows that are', async () => {
    const { readPreferences } = await load();
    const raw = JSON.stringify({
      v: 1,
      inApp: {},
      desktop: { 'needs-input': 0, 'needs-approval': 'false', 'permission-requests': false },
    });
    expect(readPreferences(raw)).toEqual(desktopOffFor('permission-requests'));
  });

  it('keeps the in-app rows stored before the desktop column existed, with every desktop row on', async () => {
    const { readPreferences } = await load();
    const raw = JSON.stringify({ v: 1, inApp: { 'needs-approval': false } });
    expect(readPreferences(raw)).toEqual(allOnExcept('needs-approval'));
  });

  it('reads every row on when the version differs', async () => {
    const { readPreferences } = await load();
    const raw = JSON.stringify({ v: 2, inApp: { 'needs-input': false } });
    expect(readPreferences(raw)).toEqual(ALL_ON);
  });

  it('reads every row on when the version is missing', async () => {
    const { readPreferences } = await load();
    const raw = JSON.stringify({ inApp: { 'needs-input': false } });
    expect(readPreferences(raw)).toEqual(ALL_ON);
  });

  it.each([
    ['an array', [false, false]],
    ['null', null],
    ['a string', 'off'],
    ['a number', 0],
  ])('reads every row on when inApp is %s', async (_name, inApp) => {
    const { readPreferences } = await load();
    expect(readPreferences(JSON.stringify({ v: 1, inApp }))).toEqual(ALL_ON);
  });

  it('reads a value that is not a boolean as on and keeps the rows that are', async () => {
    const { readPreferences } = await load();
    const raw = JSON.stringify({
      v: 1,
      inApp: {
        'needs-input': 0,
        'needs-approval': 'false',
        reconnected: null,
        'failed-actions': {},
        'window-exits': false,
      },
    });
    expect(readPreferences(raw)).toEqual(allOnExcept('window-exits'));
  });

  it('reads a row that is missing as on', async () => {
    const { readPreferences } = await load();
    const raw = JSON.stringify({ v: 1, inApp: { 'last-session': false } });
    expect(readPreferences(raw)).toEqual(allOnExcept('last-session'));
  });

  it('drops keys it does not know, at both levels', async () => {
    const { readPreferences } = await load();
    const raw = JSON.stringify({
      v: 1,
      sound: { 'needs-input': false },
      inApp: { 'needs-input': false, 'permission-requests': false },
    });
    expect(readPreferences(raw)).toEqual(allOnExcept('needs-input'));
  });
});

describe('writePreferences', () => {
  it('reads back what it wrote, with each row off on its own', async () => {
    const { readPreferences, writePreferences } = await load();
    for (const row of ROWS) {
      const prefs = allOnExcept(row);
      expect(readPreferences(writePreferences(prefs)), row).toEqual(prefs);
    }
    for (const row of DESKTOP_ROWS) {
      const prefs = desktopOffFor(row);
      expect(readPreferences(writePreferences(prefs)), row).toEqual(prefs);
    }
  });

  it('writes the version, the seven rows under inApp and the three under desktop', async () => {
    const { writePreferences } = await load();
    const written: unknown = JSON.parse(writePreferences(allOnExcept('needs-approval')));
    expect(written).toEqual({
      v: 1,
      inApp: { ...ALL_ON.inApp, 'needs-approval': false },
      desktop: ALL_ON.desktop,
    });
  });

  it('writes only the keys it knows', async () => {
    const { writePreferences } = await load();
    const withExtras = {
      inApp: { ...ALL_ON.inApp, 'permission-requests': false },
      desktop: { ...ALL_ON.desktop, 'window-exits': false },
      sound: { 'needs-input': false },
    } as unknown as NotificationPreferences;
    const written = JSON.parse(writePreferences(withExtras)) as {
      inApp: Record<string, unknown>;
      desktop: Record<string, unknown>;
    };
    expect(Object.keys(written).sort()).toEqual(['desktop', 'inApp', 'v']);
    expect(Object.keys(written.inApp).sort()).toEqual([...ROWS].sort());
    expect(Object.keys(written.desktop).sort()).toEqual([...DESKTOP_ROWS].sort());
  });
});

describe('withPreference', () => {
  it('turns each row off on its own and leaves the rest', async () => {
    const { withPreference } = await load();
    for (const row of ROWS) {
      expect(withPreference(ALL_ON, 'inApp', row, false), row).toEqual(allOnExcept(row));
    }
  });

  it('turns each desktop row off on its own and leaves the rest and the in-app column', async () => {
    const { withPreference } = await load();
    for (const row of DESKTOP_ROWS) {
      expect(withPreference(ALL_ON, 'desktop', row, false), row).toEqual(desktopOffFor(row));
    }
  });

  it('switches one column without touching the same row in the other', async () => {
    const { withPreference } = await load();
    const inAppOff = withPreference(ALL_ON, 'inApp', 'needs-input', false);
    expect(inAppOff.desktop['needs-input']).toBe(true);
    const desktopOff = withPreference(ALL_ON, 'desktop', 'needs-input', false);
    expect(desktopOff.inApp['needs-input']).toBe(true);
    expect(withPreference(desktopOff, 'desktop', 'needs-input', true)).toEqual(ALL_ON);
  });

  it('turns a row back on', async () => {
    const { withPreference } = await load();
    expect(withPreference(allOnExcept('needs-input'), 'inApp', 'needs-input', true)).toEqual(
      ALL_ON
    );
  });

  it('keeps the other rows that are off', async () => {
    const { withPreference } = await load();
    const result = withPreference(allOnExcept('reconnected'), 'inApp', 'needs-input', false);
    expect(result.inApp.reconnected).toBe(false);
    expect(result.inApp['needs-input']).toBe(false);
    expect(Object.values(result.inApp).filter((on) => !on)).toHaveLength(2);
  });

  it('does not change the preferences it was given', async () => {
    const { withPreference } = await load();
    const before = allOnExcept('last-session');
    const snapshot = JSON.stringify(before);
    withPreference(before, 'inApp', 'needs-approval', false);
    expect(JSON.stringify(before)).toBe(snapshot);
  });
});
