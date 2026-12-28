/**
 * Ordering arithmetic for the Navigator's window rows: where a dragged row
 * lands, where the Move up / Move down menu items put a window, and where the
 * row keys go. The gui test environment is `node`, so the judgement lives in
 * pure functions.
 */
import { describe, it, expect } from 'vitest';

/** The module under test is loaded per test so a missing function fails only its own test. */
async function rowOrder() {
  return import('./row-order');
}

/** Three 100px-tall rows stacked edge to edge; centres are 50 / 150 / 250. */
const THREE_ROWS = [
  { windowId: 'w-a', left: 0, top: 0, width: 300, height: 100 },
  { windowId: 'w-b', left: 0, top: 100, width: 300, height: 100 },
  { windowId: 'w-c', left: 0, top: 200, width: 300, height: 100 },
];

/** A pointer position on {@link THREE_ROWS}. */
const at = (y: number, x = 10) => ({ x, y });

describe('reorderTabs: moves one row within the order', () => {
  it('moves a row to the front', async () => {
    const { reorderTabs } = await rowOrder();
    expect(reorderTabs(['w-a', 'w-b', 'w-c'], 'w-c', 0)).toEqual(['w-c', 'w-a', 'w-b']);
  });

  it('moves a row to the end', async () => {
    const { reorderTabs } = await rowOrder();
    expect(reorderTabs(['w-a', 'w-b', 'w-c'], 'w-a', 2)).toEqual(['w-b', 'w-c', 'w-a']);
  });

  it('leaves the order unchanged when the target index is the position it already has', async () => {
    const { reorderTabs } = await rowOrder();
    expect(reorderTabs(['w-a', 'w-b', 'w-c'], 'w-b', 1)).toEqual(['w-a', 'w-b', 'w-c']);
  });

  it('leaves the order unchanged for a window id that is not in it', async () => {
    const { reorderTabs } = await rowOrder();
    expect(reorderTabs(['w-a', 'w-b'], 'w-missing', 0)).toEqual(['w-a', 'w-b']);
  });

  it('returns an empty order for an empty order', async () => {
    const { reorderTabs } = await rowOrder();
    expect(reorderTabs([], 'w-a', 0)).toEqual([]);
  });

  it('clamps a target index past the end to the last position', async () => {
    const { reorderTabs } = await rowOrder();
    expect(reorderTabs(['w-a', 'w-b', 'w-c'], 'w-a', 99)).toEqual(['w-b', 'w-c', 'w-a']);
  });

  it('clamps a negative target index to the first position', async () => {
    const { reorderTabs } = await rowOrder();
    expect(reorderTabs(['w-a', 'w-b', 'w-c'], 'w-c', -4)).toEqual(['w-c', 'w-a', 'w-b']);
  });

  it('keeps the same ids, without duplicates and without losses', async () => {
    const { reorderTabs } = await rowOrder();
    const before = ['w-a', 'w-b', 'w-c', 'w-d'];

    const after = reorderTabs(before, 'w-b', 3);

    expect([...after].sort()).toEqual([...before].sort());
    expect(new Set(after).size).toBe(after.length);
  });

  it('does not mutate the order it was given', async () => {
    const { reorderTabs } = await rowOrder();
    const before = ['w-a', 'w-b', 'w-c'];

    reorderTabs(before, 'w-a', 2);

    expect(before).toEqual(['w-a', 'w-b', 'w-c']);
  });
});

describe('resolveDropIndex: the drag threshold separates a click from a drag', () => {
  it('returns no drop slot while the pointer is still inside the threshold', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({ rows: THREE_ROWS, windowId: 'w-a', origin: at(10), pointer: at(15) })
    ).toBeNull();
  });

  it('returns a drop slot once the pointer moves outside the threshold', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({ rows: THREE_ROWS, windowId: 'w-a', origin: at(10), pointer: at(16) })
    ).not.toBeNull();
  });

  it('applies the threshold to upward movement as well', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({ rows: THREE_ROWS, windowId: 'w-b', origin: at(150), pointer: at(144) })
    ).not.toBeNull();
  });
});

describe('resolveDropIndex: rows that share a line', () => {
  // w-a and w-b on one line, w-c on the next.
  const LINES = [
    { windowId: 'w-a', left: 0, top: 0, width: 80, height: 20 },
    { windowId: 'w-b', left: 80, top: 0, width: 80, height: 20 },
    { windowId: 'w-c', left: 0, top: 20, width: 80, height: 20 },
    { windowId: 'w-d', left: 80, top: 20, width: 80, height: 20 },
  ];

  it.each([
    ['a sideways move inside the threshold is a click', 'w-a', at(10, 10), at(10, 15), null],
    ['before the centre of the next one', 'w-a', at(10, 10), at(10, 119), 0],
    ['past the centre of the next one', 'w-a', at(10, 10), at(10, 121), 1],
    ['to the start of its line', 'w-d', at(30, 100), at(30, 5), 2],
    ['on the line below, past its first', 'w-a', at(10, 10), at(30, 60), 2],
    ['on the line above, before its last', 'w-c', at(30, 10), at(10, 100), 1],
    ['below every line', 'w-a', at(10, 10), at(90, 0), 3],
  ])('%s', async (_, windowId, origin, pointer, slot) => {
    const { resolveDropIndex } = await rowOrder();
    expect(resolveDropIndex({ rows: LINES, windowId, origin, pointer })).toBe(slot);
  });

  it('leaves a sideways move on a row with a line of its own a click', async () => {
    const { resolveDropIndex } = await rowOrder();
    const query = { rows: THREE_ROWS, windowId: 'w-b', origin: at(150), pointer: at(150, 200) };
    expect(resolveDropIndex(query)).toBeNull();
  });
});

describe('resolveDropIndex: maps a pointer position to a drop slot', () => {
  it('drops before every other row when the pointer is above all their centres', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({ rows: THREE_ROWS, windowId: 'w-c', origin: at(250), pointer: at(4) })
    ).toBe(0);
  });

  it('drops after every other row when the pointer is below all their centres', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({ rows: THREE_ROWS, windowId: 'w-a', origin: at(50), pointer: at(290) })
    ).toBe(2);
  });

  it('moves one slot when the pointer has passed exactly one neighbour centre', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({ rows: THREE_ROWS, windowId: 'w-a', origin: at(50), pointer: at(160) })
    ).toBe(1);
  });

  it('returns no drop slot for a window id that has no row', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({
        rows: THREE_ROWS,
        windowId: 'w-missing',
        origin: at(10),
        pointer: at(290),
      })
    ).toBeNull();
  });

  it('returns no drop slot when there are no rows', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({ rows: [], windowId: 'w-a', origin: at(10), pointer: at(290) })
    ).toBeNull();
  });

  it('has not passed a row centre while the pointer is exactly on it', async () => {
    const { resolveDropIndex } = await rowOrder();
    expect(
      resolveDropIndex({ rows: THREE_ROWS, windowId: 'w-a', origin: at(10), pointer: at(150) })
    ).toBe(0);
    expect(
      resolveDropIndex({ rows: THREE_ROWS, windowId: 'w-a', origin: at(10), pointer: at(151) })
    ).toBe(1);
  });
});

describe('orderIndexAtSlot: where in the order a row goes to be drawn at a slot', () => {
  // The part of the list that holds the row reads a, b, c; x and y are listed elsewhere.
  const order = ['a', 'x', 'b', 'y', 'c'];
  const rows = ['a', 'b', 'c'];

  async function rowsAfter(windowId: string, slot: number): Promise<string[] | null> {
    const { orderIndexAtSlot, reorderTabs } = await rowOrder();
    const index = orderIndexAtSlot(order, rows, windowId, slot);
    return index === null ? null : reorderTabs(order, windowId, index);
  }

  it('moves a row past its neighbour only, wherever the windows of other parts are', async () => {
    expect(await rowsAfter('b', 0)).toEqual(['b', 'a', 'x', 'y', 'c']);
    expect(await rowsAfter('b', 2)).toEqual(['a', 'x', 'y', 'c', 'b']);
  });

  it('moves a row over several others, as a drag does', async () => {
    expect(await rowsAfter('a', 2)).toEqual(['x', 'b', 'y', 'c', 'a']);
    expect(await rowsAfter('c', 0)).toEqual(['c', 'a', 'x', 'b', 'y']);
  });

  it('has nowhere to go past either end, at its own slot, or for a window that is not a row', async () => {
    expect(await rowsAfter('a', -1)).toBeNull();
    expect(await rowsAfter('c', 3)).toBeNull();
    expect(await rowsAfter('b', 1)).toBeNull();
    expect(await rowsAfter('x', 0)).toBeNull();
  });
});

describe('rowKeyTarget: where the row keys go in the list', () => {
  const ids = ['w-a', 'w-b', 'w-c'];

  it('moves one row down and one row up', async () => {
    const { rowKeyTarget } = await rowOrder();
    expect(rowKeyTarget(ids, 'w-b', 'ArrowDown')).toBe('w-c');
    expect(rowKeyTarget(ids, 'w-b', 'ArrowUp')).toBe('w-a');
  });

  it('stops at the last row instead of wrapping to the first', async () => {
    const { rowKeyTarget } = await rowOrder();
    expect(rowKeyTarget(ids, 'w-c', 'ArrowDown')).toBe('w-c');
  });

  it('stops at the first row instead of wrapping to the last', async () => {
    const { rowKeyTarget } = await rowOrder();
    expect(rowKeyTarget(ids, 'w-a', 'ArrowUp')).toBe('w-a');
  });

  it('goes to the first row on Home and the last row on End', async () => {
    const { rowKeyTarget } = await rowOrder();
    expect(rowKeyTarget(ids, 'w-b', 'Home')).toBe('w-a');
    expect(rowKeyTarget(ids, 'w-b', 'End')).toBe('w-c');
  });
});

describe('rowTabStop: the one Tab stop of the list', () => {
  const ids = ['w-a', 'w-b', 'w-c'];

  it('stops on the current window when it is among the visible rows', async () => {
    const { rowTabStop } = await rowOrder();
    expect(rowTabStop(ids, 'w-b')).toBe('w-b');
  });

  it('falls back to the first visible row when the current window is not visible', async () => {
    const { rowTabStop } = await rowOrder();
    expect(rowTabStop(ids, 'w-hidden')).toBe('w-a');
  });

  it('falls back to the first visible row when there is no current window', async () => {
    const { rowTabStop } = await rowOrder();
    expect(rowTabStop(ids, null)).toBe('w-a');
  });

  it('is null when there are no rows', async () => {
    const { rowTabStop } = await rowOrder();
    expect(rowTabStop([], 'w-a')).toBeNull();
    expect(rowTabStop([], null)).toBeNull();
  });
});
