/**
 * Rows of an editable list that carry an id of their own, so a row keeps its
 * key (and the focus on it) while rows around it are removed or added and
 * while the values are read again. Saving and comparing go by the values
 * alone ({@link keyedValues}). No IPC, no DOM.
 */

/** One row: an id that stays with the row, and the row's value. */
export interface KeyedRow<T> {
  id: string;
  value: T;
}

let lastId = 0;

// Ids only need to differ within the running app; they are never saved.
function freshId(): string {
  lastId += 1;
  return `row-${lastId}`;
}

/** One row per value, in order, each with an id no other row has had. */
export function keyedRows<T>(values: readonly T[]): KeyedRow<T>[] {
  return values.map((value) => ({ id: freshId(), value }));
}

/** `rows` with a row for `value` added at the end, under a new id. */
export function addKeyedRow<T>(rows: readonly KeyedRow<T>[], value: T): KeyedRow<T>[] {
  return [...rows, { id: freshId(), value }];
}

/** `rows` without the row `id`; the other rows keep their ids. */
export function removeKeyedRow<T>(rows: readonly KeyedRow<T>[], id: string): KeyedRow<T>[] {
  return rows.filter((row) => row.id !== id);
}

/** `rows` with the value of row `id` replaced; every id stays as it was. */
export function editKeyedRow<T>(rows: readonly KeyedRow<T>[], id: string, value: T): KeyedRow<T>[] {
  return rows.map((row) => (row.id === id ? { id: row.id, value } : row));
}

/** The values of `rows`, in row order: what is saved and compared. */
export function keyedValues<T>(rows: readonly KeyedRow<T>[]): T[] {
  return rows.map((row) => row.value);
}

/**
 * The argument rows after the argv was read again. When it reads the same as
 * the rows on hand (the echo of the user's own save), `rows` itself comes
 * back, so nothing is redrawn. Otherwise an argument with the same value at
 * the same place keeps its id and every other gets a new one.
 */
export function reloadRowsByPosition(
  rows: readonly KeyedRow<string>[],
  values: readonly string[]
): readonly KeyedRow<string>[] {
  if (sameValues(rows, values, (a, b) => a === b)) {
    return rows;
  }
  return values.map((value, index) => {
    const before = rows[index];
    return before !== undefined && before.value === value
      ? { id: before.id, value }
      : { id: freshId(), value };
  });
}

/**
 * The role rows after the role table was read again. When it reads the same
 * as the rows on hand, `rows` itself comes back. Otherwise each role keeps
 * the id of the row on hand with its name, rows sharing a name paired from
 * the top down, and a role without such a row gets a new id.
 */
export function reloadRowsByName<T extends { name: string }>(
  rows: readonly KeyedRow<T>[],
  values: readonly T[]
): readonly KeyedRow<T>[] {
  if (sameValues(rows, values, sameFields)) {
    return rows;
  }
  const unpaired = new Map<string, string[]>();
  for (const row of rows) {
    const ids = unpaired.get(row.value.name);
    if (ids === undefined) {
      unpaired.set(row.value.name, [row.id]);
    } else {
      ids.push(row.id);
    }
  }
  return values.map((value) => ({ id: unpaired.get(value.name)?.shift() ?? freshId(), value }));
}

function sameValues<T>(
  rows: readonly KeyedRow<T>[],
  values: readonly T[],
  equal: (a: T, b: T) => boolean
): boolean {
  return (
    rows.length === values.length &&
    rows.every((row, index) => {
      const value = values[index];
      return value !== undefined && equal(row.value, value);
    })
  );
}

// A role is a flat record of values, so comparing its own fields is equality.
function sameFields(a: object, b: object): boolean {
  const left: [string, unknown][] = Object.entries(a);
  const right = new Map<string, unknown>(Object.entries(b));
  return (
    left.length === right.size &&
    left.every(([key, value]) => right.has(key) && Object.is(right.get(key), value))
  );
}
