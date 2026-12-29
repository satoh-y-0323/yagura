/**
 * The "Open folders" cards of the New window dialog: one card per working
 * directory of an open window, in sidebar order, capped, with a parent name
 * added only where two visible cards would read the same. Names and paths
 * are the display forms of the raw directory; the raw directory is what a
 * pressed card puts into the Folder field.
 */
import { describe, it, expect } from 'vitest';

import { formatPathForDisplay, type DisplayLine } from '../display/untrusted-text';
import { openFolderCards } from './open-folders';

/** The part of a registry window the cards are drawn from. */
interface Source {
  windowId: string;
  cwd: string;
  displayCwd: DisplayLine;
  room: { roomId: string; displayName: DisplayLine } | null;
  display: { isMinimized: boolean };
}

function windowAt(windowId: string, cwd: string, roomId: string | null = null): Source {
  return {
    windowId,
    cwd,
    displayCwd: formatPathForDisplay(cwd),
    room: roomId === null ? null : { roomId, displayName: formatPathForDisplay(roomId) },
    display: { isMinimized: false },
  };
}

function idsOf(windows: readonly Source[]): string[] {
  return windows.map((window) => window.windowId);
}

describe('openFolderCards: which directories become cards', () => {
  it('makes one card for windows whose directory is the same string', () => {
    const windows = [
      windowAt('w-a', 'C:\\work\\yagura'),
      windowAt('w-b', 'C:\\work\\yagura'),
      windowAt('w-c', 'C:\\work\\notes'),
    ];

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards.map((card) => card.cwd)).toEqual(['C:\\work\\yagura', 'C:\\work\\notes']);
  });

  it('keeps two cards for POSIX directories that differ only in case', () => {
    const windows = [windowAt('w-a', '/home/dev/Yagura'), windowAt('w-b', '/home/dev/yagura')];

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards.map((card) => card.cwd)).toEqual(['/home/dev/Yagura', '/home/dev/yagura']);
  });

  it('carries the raw directory on the card and its display form as the second line', () => {
    const cwd = 'C:\\work\\ya\u202Egura';
    const windows = [windowAt('w-a', cwd)];

    const [card] = openFolderCards(windows, idsOf(windows));

    expect(card?.cwd).toBe(cwd);
    expect(card?.path).toBe(formatPathForDisplay(cwd));
  });
});

describe('openFolderCards: order and cap', () => {
  it('follows the sidebar order: rooms as they first appear, each room in tab order', () => {
    // Neither the input order nor the tab order alone gives the sidebar order.
    const windows = [
      windowAt('w-a', 'C:\\work\\alpha', 'room-1'),
      windowAt('w-b', 'C:\\work\\beta'),
      windowAt('w-c', 'C:\\work\\gamma', 'room-1'),
    ];

    const cards = openFolderCards(windows, ['w-c', 'w-b', 'w-a']);

    expect(cards.map((card) => card.cwd)).toEqual([
      'C:\\work\\gamma',
      'C:\\work\\alpha',
      'C:\\work\\beta',
    ]);
  });

  it('places a shared directory where it first appears in the sidebar order', () => {
    const windows = [
      windowAt('w-a', 'C:\\work\\alpha', 'room-1'),
      windowAt('w-b', 'C:\\work\\beta', 'room-2'),
      windowAt('w-c', 'C:\\work\\beta', 'room-1'),
    ];

    const cards = openFolderCards(windows, ['w-a', 'w-b', 'w-c']);

    expect(cards.map((card) => card.cwd)).toEqual(['C:\\work\\alpha', 'C:\\work\\beta']);
  });

  it('keeps the first six directories and drops the rest', () => {
    const windows = Array.from({ length: 8 }, (_, index) =>
      windowAt(`w-${index}`, `C:\\work\\folder${index}`)
    );

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards.map((card) => card.cwd)).toEqual(
      Array.from({ length: 6 }, (_, index) => `C:\\work\\folder${index}`)
    );
  });

  it('merges a shared directory before cutting, so a seventh window can still make the sixth card', () => {
    const cwds = ['a', 'a', 'b', 'c', 'd', 'e', 'f'].map((leaf) => `C:\\work\\${leaf}`);
    const windows = cwds.map((cwd, index) => windowAt(`w-${index}`, cwd));

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards.map((card) => card.cwd)).toEqual(
      ['a', 'b', 'c', 'd', 'e', 'f'].map((leaf) => `C:\\work\\${leaf}`)
    );
  });
});

describe('openFolderCards: the name on the first line', () => {
  it('ignores a trailing separator on either kind of directory', () => {
    const windows = [windowAt('w-a', 'C:\\Users\\dev\\yagura\\'), windowAt('w-b', '/srv/notes/')];

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards.map((card) => card.name)).toEqual(['yagura', 'notes']);
  });

  it('splits the raw directory before writing out hidden characters, so the name stays whole', () => {
    const windows = [
      windowAt('w-a', 'C:\\work\\ya\u202Egura'),
      windowAt('w-b', '/srv/no\u200Ctes'),
    ];

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards.map((card) => card.name)).toEqual([
      formatPathForDisplay('ya\u202Egura'),
      formatPathForDisplay('no\u200Ctes'),
    ]);
    expect(cards.map((card) => card.name)).toEqual(['ya\\u{202E}gura', 'no\\u{200C}tes']);
  });
});

describe('openFolderCards: telling apart cards with the same name', () => {
  it('adds the parent name only to the cards whose names collide, and only when there is a parent', () => {
    const windows = [
      windowAt('w-a', 'C:\\work\\yagura'),
      windowAt('w-b', 'D:\\home\\yagura'),
      windowAt('w-c', 'C:\\work\\notes'),
    ];

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards.map((card) => card.name)).toEqual(['yagura · work', 'yagura · home', 'notes']);

    const atRoot = [windowAt('w-a', '/yagura'), windowAt('w-b', '/work/yagura')];
    expect(openFolderCards(atRoot, idsOf(atRoot)).map((card) => card.name)).toEqual([
      'yagura',
      'yagura · work',
    ]);
  });

  it('adds as many folders above as it takes when the parents also collide', () => {
    const windows = [
      windowAt('w-a', 'C:\\a\\work\\yagura'),
      windowAt('w-b', 'D:\\b\\work\\yagura'),
      windowAt('w-c', 'D:\\home\\yagura'),
    ];
    expect(openFolderCards(windows, idsOf(windows)).map((card) => card.name)).toEqual([
      'yagura · a\\work',
      'yagura · b\\work',
      'yagura · home',
    ]);

    // One path ends like the other: the shorter one has nothing more to add.
    const nested = [windowAt('w-a', '/work/yagura'), windowAt('w-b', '/home/work/yagura')];
    expect(openFolderCards(nested, idsOf(nested)).map((card) => card.name)).toEqual([
      'yagura · work',
      'yagura · home/work',
    ]);

    const drives = [windowAt('w-a', 'C:\\work\\yagura'), windowAt('w-b', 'D:\\work\\yagura')];
    expect(openFolderCards(drives, idsOf(drives)).map((card) => card.name)).toEqual([
      'yagura · C:\\work',
      'yagura · D:\\work',
    ]);
  });

  it('writes out whole the folders that would read the same with the folders above them', () => {
    const windows = [
      windowAt('w-a', '/work/app'),
      windowAt('w-b', '/play/app'),
      windowAt('w-c', '/evil/app · work'),
    ];
    expect(openFolderCards(windows, idsOf(windows)).map((card) => card.name)).toEqual([
      '/work/app',
      'app · play',
      '/evil/app · work',
    ]);
  });

  it('judges collisions among the cards that are shown, not the ones cut off', () => {
    const shown = ['yagura', 'b', 'c', 'd', 'e', 'f'].map((leaf) => `C:\\work\\${leaf}`);
    const windows = [...shown, 'D:\\home\\yagura'].map((cwd, index) => windowAt(`w-${index}`, cwd));

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards).toHaveLength(6);
    expect(cards[0]?.name).toBe('yagura');
  });

  it('writes out hidden characters in the added parent after splitting the raw directory', () => {
    const windows = [windowAt('w-a', 'C:\\wo\u202Erk\\yagura'), windowAt('w-b', '/home/yagura')];

    const cards = openFolderCards(windows, idsOf(windows));

    expect(cards.map((card) => card.name)).toEqual([
      `yagura · ${formatPathForDisplay('wo\u202Erk')}`,
      'yagura · home',
    ]);
  });
});
