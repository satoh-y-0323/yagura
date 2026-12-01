/**
 * Rows that carry an id of their own, so a row keeps its key while rows
 * around it are removed or added and while the values are read again.
 */
import { describe, expect, it } from 'vitest';

import {
  addKeyedRow,
  editKeyedRow,
  keyedRows,
  keyedValues,
  reloadRowsByName,
  reloadRowsByPosition,
  removeKeyedRow,
  type KeyedRow,
} from './keyed-rows';
import { canSaveCommand, isCommandDirty } from './profile-detail-model';

interface Role {
  name: string;
  profile: string;
  model: string;
  effort: string;
}

function role(name: string, profile = 'codex-cli'): Role {
  return { name, profile, model: '', effort: '' };
}

function ids<T>(rows: readonly KeyedRow<T>[]): string[] {
  return rows.map((row) => row.id);
}

describe('keyed rows', () => {
  it('gives every row its own id, even rows with the same value', () => {
    const rows = keyedRows(['codex', '--model', '--model']);

    expect(new Set(ids(rows)).size).toBe(3);
  });

  it('keeps the ids of the remaining rows when a row is removed', () => {
    const rows = keyedRows(['codex', '--model', 'gpt']);
    const [first, second, third] = rows;

    const left = removeKeyedRow(rows, second?.id ?? '');

    expect(ids(left)).toEqual([first?.id, third?.id]);
    expect(keyedValues(left)).toEqual(['codex', 'gpt']);
  });

  it('gives an added row an id no other row has had', () => {
    const rows = keyedRows(['codex', '--model']);
    const removedId = rows[1]?.id;

    const added = addKeyedRow(removeKeyedRow(rows, removedId ?? ''), '');
    const addedId = added[added.length - 1]?.id;

    expect(ids(added).slice(0, -1)).toEqual([rows[0]?.id]);
    expect(addedId).not.toBe(rows[0]?.id);
    expect(addedId).not.toBe(removedId);
    expect(keyedValues(added)).toEqual(['codex', '']);
  });

  it('keeps the id of a row whose value changes', () => {
    const rows = keyedRows(['codex', '--model']);

    const edited = editKeyedRow(rows, rows[1]?.id ?? '', '--effort');

    expect(ids(edited)).toEqual(ids(rows));
    expect(keyedValues(edited)).toEqual(['codex', '--effort']);
  });

  it('gives back the values in row order, which is what saving compares', () => {
    const saved = ['codex', '--model', 'gpt'];
    const rows = keyedRows(saved);

    expect(keyedValues(rows)).toEqual(saved);
    expect(isCommandDirty(keyedValues(rows), saved)).toBe(false);

    const edited = editKeyedRow(rows, rows[2]?.id ?? '', 'o3');
    expect(isCommandDirty(keyedValues(edited), saved)).toBe(true);
    expect(canSaveCommand(keyedValues(edited), saved)).toBe(true);
  });
});

describe('reloadRowsByPosition (arguments)', () => {
  it('keeps the rows as they are when the values read again are the ones on hand', () => {
    const taken = keyedRows(['codex', '--model', 'gpt']);
    const onHand = addKeyedRow(editKeyedRow(taken, taken[2]?.id ?? '', 'o3'), '--full');

    expect(reloadRowsByPosition(taken, ['codex', '--model', 'gpt'])).toBe(taken);
    expect(reloadRowsByPosition(onHand, ['codex', '--model', 'o3', '--full'])).toBe(onHand);
  });

  it('keeps the id of an argument with the same value at the same place, and gives the rest new ids', () => {
    const rows = keyedRows(['codex', '--model', 'gpt']);

    const reloaded = reloadRowsByPosition(rows, ['codex', 'gpt', 'o3', '--full']);

    expect(keyedValues(reloaded)).toEqual(['codex', 'gpt', 'o3', '--full']);
    expect(reloaded[0]?.id).toBe(rows[0]?.id);
    const fresh = ids(reloaded).slice(1);
    expect(new Set(fresh).size).toBe(3);
    for (const id of fresh) {
      expect(ids(rows)).not.toContain(id);
    }
  });
});

describe('reloadRowsByName (roles)', () => {
  it('keeps the rows as they are when the roles read again are the ones on hand', () => {
    const taken = keyedRows([role('reviewer'), role('writer')]);
    const rows = editKeyedRow(taken, taken[1]?.id ?? '', role('writer', 'claude-code'));

    const reloaded = reloadRowsByName(rows, [role('reviewer'), role('writer', 'claude-code')]);

    expect(reloaded).toBe(rows);
  });

  it('carries a role row id over by name, whatever its place and other values', () => {
    const rows = keyedRows([role('reviewer'), role('writer'), role('tester')]);
    const [reviewer, writer] = rows;

    const reloaded = reloadRowsByName(rows, [
      role('writer', 'claude-code'),
      role('reviewer'),
      role('planner'),
    ]);

    expect(keyedValues(reloaded)).toEqual([
      role('writer', 'claude-code'),
      role('reviewer'),
      role('planner'),
    ]);
    expect(reloaded[0]?.id).toBe(writer?.id);
    expect(reloaded[1]?.id).toBe(reviewer?.id);
    expect(ids(rows)).not.toContain(reloaded[2]?.id);
  });

  it('pairs rows that share a name from the top down and gives a row without a pair a new id', () => {
    const rows = keyedRows([role('dup', 'first'), role('dup', 'second')]);
    const [first, second] = rows;

    const reloaded = reloadRowsByName(rows, [
      role('dup', 'a'),
      role('other'),
      role('dup', 'b'),
      role('dup', 'c'),
    ]);

    expect(reloaded[0]?.id).toBe(first?.id);
    expect(reloaded[2]?.id).toBe(second?.id);
    const fresh = [reloaded[1]?.id, reloaded[3]?.id];
    expect(new Set(fresh).size).toBe(2);
    for (const id of fresh) {
      expect(ids(rows)).not.toContain(id);
    }
  });
});
