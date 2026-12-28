import { describe, expect, it } from 'vitest';

import { isTileKey, sectionColumns, tileKeyTarget, type TileBounds } from './map-tiles';

const TILE = { width: 100, height: 50 };
const GAP = 10;

/** The tiles of one section, laid out in rows of `columns` from `left` and `top`. */
function section(
  sectionId: string,
  count: number,
  { columns, left, top }: { columns: number; left: number; top: number }
): TileBounds[] {
  return Array.from({ length: count }, (_, index) => ({
    windowId: `${sectionId}${index + 1}`,
    sectionId,
    left: left + (index % columns) * (TILE.width + GAP),
    top: top + Math.floor(index / columns) * (TILE.height + GAP),
    ...TILE,
  }));
}

// a1 a2 a3 | b1 b2
// a4 a5    |
//          (a and b stand side by side)
// c1 c2 c3 c4 c5 c6
const TILES = [
  ...section('a', 5, { columns: 3, left: 0, top: 0 }),
  ...section('b', 2, { columns: 2, left: 400, top: 0 }),
  ...section('c', 6, { columns: 6, left: 0, top: 200 }),
];

describe('tileKeyTarget', () => {
  it.each([
    ['the next one in the row', 'a1', 'ArrowRight', 'a2'],
    ['the one before it', 'a2', 'ArrowLeft', 'a1'],
    ['the one below', 'a1', 'ArrowDown', 'a4'],
    ['the one above', 'a5', 'ArrowUp', 'a2'],
    ['the closest one of a shorter row', 'a3', 'ArrowDown', 'a5'],
    ['the section on the right, at the end of a row', 'a3', 'ArrowRight', 'b1'],
    ['the section on the left', 'b1', 'ArrowLeft', 'a3'],
    ['the section on the right though it has no such row', 'a5', 'ArrowRight', 'b1'],
    ['the section below', 'a4', 'ArrowDown', 'c1'],
    ['the section below, past the empty part of a section', 'b1', 'ArrowDown', 'c5'],
    ['the section above, at its nearest row', 'c2', 'ArrowUp', 'a5'],
    ['the section above that is over it', 'c5', 'ArrowUp', 'b1'],
    ['the first tile', 'b2', 'Home', 'a1'],
    ['the last tile', 'a1', 'End', 'c6'],
  ] as const)('goes to %s: %s %s', (_what, from, key, to) => {
    expect(tileKeyTarget(TILES, from, key)).toBe(to);
  });

  it.each([
    ['a1', 'ArrowLeft'],
    ['a1', 'ArrowUp'],
    ['b2', 'ArrowRight'],
    ['c6', 'ArrowRight'],
    ['c1', 'ArrowDown'],
  ] as const)('stays at the edge of the map: %s %s', (from, key) => {
    expect(tileKeyTarget(TILES, from, key)).toBe(from);
  });

  it('stays where it is for a window that has no tile', () => {
    expect(tileKeyTarget(TILES, 'gone', 'ArrowRight')).toBe('gone');
    expect(tileKeyTarget([], 'gone', 'Home')).toBe('gone');
  });

  it('reaches every tile with the arrows alone', () => {
    const reached = new Set(['a1']);
    for (const from of reached) {
      for (const key of ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'] as const) {
        reached.add(tileKeyTarget(TILES, from, key));
      }
    }
    expect(reached.size).toBe(TILES.length);
  });
});

describe('isTileKey', () => {
  it('leaves the keys that open and close alone', () => {
    expect(['ArrowUp', 'Home', 'End'].every(isTileKey)).toBe(true);
    expect(['Enter', ' ', 'Escape', 'Tab', 'a'].some(isTileKey)).toBe(false);
  });
});

describe('sectionColumns: how many tiles a section asks to have side by side', () => {
  it.each([
    [1, 1],
    [2, 2],
    [3, 2],
    [7, 4],
    [15, 8],
  ])('%i windows ask for %i', (windows, columns) => {
    expect(sectionColumns(windows)).toBe(columns);
  });
});
