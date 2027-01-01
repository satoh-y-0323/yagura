/**
 * The facts that travel only on the window list, whether a listed window's
 * child is connected to the daemon over MCP and whether its transcript's
 * place is known: the status push has no path that carries them, so the
 * status payload stays as it was.
 */
import { describe, it, expect } from 'vitest';

import {
  BoundaryError,
  narrowRestoreCandidateList,
  narrowStatusPayload,
  narrowWindowInfo,
} from './session-boundary';

const WINDOW_ID = 'w-mcp';

/** A well-formed `list_windows` entry that says nothing about MCP. */
function windowInfoWire(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    window_id: WINDOW_ID,
    name: 'main',
    vendor: null,
    cwd: '/x',
    status: 'running',
    exit_code: null,
    mark: { cells: 0b010_111_001_100_011, hue: 4 },
    ...overrides,
  };
}

/** A well-formed restore candidate row that names no launch profile. */
function candidateWire(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    position: 0,
    command: ['claude'],
    cwd: '/home/user/project',
    name: 'main',
    vendor: null,
    detection: null,
    ...overrides,
  };
}

describe('narrowWindowInfo: mcp_connected', () => {
  it('reads an absent mcp_connected as unknown rather than as disconnected', () => {
    const info = narrowWindowInfo(windowInfoWire());

    expect(info.mcp_connected ?? null).toBeNull();
  });

  it('carries true through', () => {
    const info = narrowWindowInfo(windowInfoWire({ mcp_connected: true }));

    expect(info.mcp_connected).toBe(true);
  });

  it('carries false through', () => {
    const info = narrowWindowInfo(windowInfoWire({ mcp_connected: false }));

    expect(info.mcp_connected).toBe(false);
  });

  it.each([
    { label: 'a string', value: 'true' },
    { label: 'a number', value: 1 },
    { label: 'an object', value: {} },
    { label: 'an array', value: [true] },
  ])('refuses $label in place of a boolean', ({ value }) => {
    expect(() => narrowWindowInfo(windowInfoWire({ mcp_connected: value }))).toThrow(BoundaryError);
  });
});

describe('narrowWindowInfo: transcript_known', () => {
  it('reads an absent transcript_known as not told', () => {
    expect(narrowWindowInfo(windowInfoWire())).not.toHaveProperty('transcript_known');
  });

  it.each([true, false])('carries %s through', (known) => {
    const info = narrowWindowInfo(windowInfoWire({ transcript_known: known }));

    expect(info.transcript_known).toBe(known);
  });

  it('refuses a place where only whether it is known belongs', () => {
    const wire = windowInfoWire({ transcript_known: '/home/someone/s.jsonl' });

    expect(() => narrowWindowInfo(wire)).toThrow(BoundaryError);
  });
});

describe('narrowWindowInfo: transcript_expected and continues', () => {
  const CONTINUES = { window_id: 'w0', name: 'alpha', started: false };

  it('reads each as not told when it is absent', () => {
    const info = narrowWindowInfo(windowInfoWire());

    expect(info).not.toHaveProperty('transcript_expected');
    expect(info).not.toHaveProperty('continues');
  });

  it('carries both through', () => {
    const wire = windowInfoWire({ transcript_expected: false, continues: CONTINUES });

    expect(narrowWindowInfo(wire)).toMatchObject({
      transcript_expected: false,
      continues: CONTINUES,
    });
  });

  it.each([
    { label: 'an expectation that is no boolean', fields: { transcript_expected: 'yes' } },
    { label: 'a continuation that is no record', fields: { continues: 'w0' } },
    {
      label: 'a receipt that is no boolean',
      fields: { continues: { ...CONTINUES, started: 1 } },
    },
    {
      label: 'a continuation without its window',
      fields: { continues: { name: 'alpha', started: true } },
    },
  ])('refuses $label', ({ fields }) => {
    expect(() => narrowWindowInfo(windowInfoWire(fields))).toThrow(BoundaryError);
  });
});

describe('narrowStatusPayload: mcp_connected is not part of the status push', () => {
  it('does not carry mcp_connected even when the payload holds one', () => {
    const payload = narrowStatusPayload({
      window_id: WINDOW_ID,
      status: 'running',
      mcp_connected: true,
    });

    expect(Object.prototype.hasOwnProperty.call(payload, 'mcp_connected')).toBe(false);
  });
});

describe('narrowRestoreCandidateList: the launch profile of a candidate', () => {
  it('carries profile, model and effort through', () => {
    const [entry] = narrowRestoreCandidateList([
      candidateWire({ profile: 'claude-code', model: 'opus', effort: 'high' }),
    ]);

    expect(entry?.profile).toBe('claude-code');
    expect(entry?.model).toBe('opus');
    expect(entry?.effort).toBe('high');
  });

  it('reads absent profile, model and effort as null', () => {
    const [entry] = narrowRestoreCandidateList([candidateWire()]);

    expect(entry?.profile).toBeNull();
    expect(entry?.model).toBeNull();
    expect(entry?.effort).toBeNull();
  });

  it('keeps the row and degrades a non-string profile, model or effort to null', () => {
    const entries = narrowRestoreCandidateList([
      candidateWire({ profile: 7, model: ['opus'], effort: {} }),
    ]);

    expect(entries).toHaveLength(1);
    expect(entries[0]?.profile).toBeNull();
    expect(entries[0]?.model).toBeNull();
    expect(entries[0]?.effort).toBeNull();
  });
});
