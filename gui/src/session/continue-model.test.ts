/**
 * What the user judges a transcript by before it is handed over, and when a
 * window opened from it counts as having received it.
 */
import { describe, expect, it } from 'vitest';

import { narrowWindowInfo, type WindowInfo } from '../ipc/session-boundary';
import { continuing } from '../ui-messages';
import {
  followContinued,
  newReceipt,
  placeLines,
  receiptOf,
  receiptText,
  requestRefusal,
  REQUEST_MAX_BYTES,
  withWindowList,
  type Continued,
  type Receipt,
} from './continue-model';

describe('placeLines', () => {
  it('shows the place alone when it is no link and is handed over as it is', () => {
    expect(placeLines({ path: '/home/someone/s.jsonl', usual: 'inside' })).toEqual([
      { key: 'path', label: continuing.placeLabel, value: '/home/someone/s.jsonl' },
    ]);
  });

  it('shows where a link leads, whose environment it is and what the other CLI is given', () => {
    const lines = placeLines({
      path: '/home/someone/s.jsonl',
      real_path: '/data/s.jsonl',
      handed_path: 'C:\\data\\s.jsonl',
      environment: 'Ubuntu',
      usual: 'outside',
    });

    expect(lines.map(({ label, value }) => [label, value])).toEqual([
      [continuing.placeLabel, '/home/someone/s.jsonl'],
      [continuing.realPlaceLabel, '/data/s.jsonl'],
      [continuing.environmentLabel, 'Ubuntu'],
      [continuing.handedPlaceLabel, 'C:\\data\\s.jsonl'],
    ]);
  });

  it.each([
    ['a no-break space', '\u00a0'],
    ['an ideographic space', '\u3000'],
    ['a thin space', '\u2009'],
    ['a zero width space', '\u200b'],
    ['a Braille blank', '\u2800'],
    ['a Hangul filler', '\u3164'],
    ['a right-to-left override', '\u202e'],
    ['a tab', '\t'],
  ])('writes out %s, which could pass for a space or for nothing', (_label, character) => {
    const [line] = placeLines({ path: `/a${character}b/s.jsonl`, usual: 'inside' });

    expect(line?.value).not.toContain(character);
    expect(line?.value).toMatch(/^\/a\\\S+b\/s\.jsonl$/);
  });

  it('cuts nothing off the longest path', () => {
    const path = `/${'a'.repeat(4_090)}/s.jsonl`;

    for (const { value } of placeLines({
      path,
      handed_path: `\\\\wsl.localhost\\Ubuntu${path}`,
      usual: 'inside',
    })) {
      expect(value.endsWith('a/s.jsonl')).toBe(true);
      expect(value.length).toBeGreaterThanOrEqual(path.length);
    }
  });
});

describe('requestRefusal', () => {
  it.each([
    ['nothing', '', continuing.writeRequest],
    ['only spaces and lines', ' \n\t', continuing.writeRequest],
    ['as much as fits', 'é'.repeat(REQUEST_MAX_BYTES / 2), null],
    ['one byte more', `${'é'.repeat(REQUEST_MAX_BYTES / 2)}a`, continuing.requestTooLong],
    ['line ends that count once', '\r\n'.repeat(REQUEST_MAX_BYTES - 1) + 'a', null],
  ])('judges %s', (_label, request, refusal) => {
    expect(requestRefusal(request)).toBe(refusal);
  });
});

function listed(overrides: Record<string, unknown> = {}): WindowInfo {
  return narrowWindowInfo({
    window_id: 'w2',
    name: 'builder',
    vendor: null,
    cwd: '/work',
    status: 'running',
    exit_code: null,
    mark: { cells: 1, hue: 0 },
    continues: { window_id: 'w1', name: 'alpha', started: false },
    ...overrides,
  });
}

const STARTED = { continues: { window_id: 'w1', name: 'alpha', started: true } };
const ENDED = { status: 'exited', exit_code: 3 };

/** The outcome after each of `lists`, one window list after another. */
function outcomes(...lists: WindowInfo[][]): string[] {
  let receipt: Receipt = newReceipt('w2');
  return lists.map((windows) => {
    receipt = withWindowList(receipt, windows);
    return receipt.outcome.kind;
  });
}

describe('withWindowList', () => {
  it('confirms nothing until the CLI reports that it started, whatever the status is', () => {
    expect(
      outcomes([listed()], [listed({ status: 'waiting_approval' })], [listed(STARTED)])
    ).toEqual(['unconfirmed', 'unconfirmed', 'received']);
  });

  it('does not take a window that no list has held yet for one that went', () => {
    expect(outcomes([], [listed()], [])).toEqual(['unconfirmed', 'unconfirmed', 'gone']);
  });

  it('tells a window that ended first, with its code', () => {
    const receipt = withWindowList(newReceipt('w2'), [listed(ENDED)]);

    expect(receipt.outcome).toEqual({ kind: 'ended', exitCode: 3 });
    expect(receiptText(receipt)).toEqual({
      heading: continuing.failedHeading,
      text: continuing.ended(3),
    });
  });

  it('keeps a receipt once it is received, also when the window then ends or goes', () => {
    expect(outcomes([listed(STARTED)], [listed({ ...STARTED, ...ENDED })], [])).toEqual([
      'received',
      'received',
      'received',
    ]);
    expect(outcomes([listed({ ...STARTED, ...ENDED })])).toEqual(['received']);
  });

  it('reads nothing off another window', () => {
    expect(outcomes([listed({ ...STARTED, window_id: 'w3' })])).toEqual(['unconfirmed']);
  });
});

describe('followContinued', () => {
  const both: Continued<string>[] = [
    { opening: 'first', receipt: newReceipt('w2') },
    { opening: 'second', receipt: newReceipt('w3') },
  ];
  const second = listed({ window_id: 'w3' });

  it('tells the end of a window while the one continued after it is still waited for', () => {
    const dialog = { opening: 'second', isOpen: true };

    const { continued, ended } = followContinued(both, [listed(ENDED), second], dialog);

    expect(ended.map(({ windowId, outcome }) => [windowId, outcome])).toEqual([
      ['w2', { kind: 'ended', exitCode: 3 }],
    ]);
    // What is settled is told once and then followed no more.
    expect(continued.map(({ opening }) => opening)).toEqual(['second']);
    expect(followContinued(continued, [listed(ENDED), second], dialog).ended).toEqual([]);
  });

  it('leaves the end to the dialog of that window while it is open', () => {
    const list = [listed(ENDED), second];
    const told = followContinued(both, list, { opening: 'first', isOpen: true });
    const closed = followContinued(both, list, { opening: 'first', isOpen: false });

    expect(told.ended).toEqual([]);
    expect(receiptOf(told.continued, 'first')?.outcome.kind).toBe('ended');
    expect(closed.ended).toHaveLength(1);
  });

  it('shows a dialog only what was opened from it, in whichever order the windows opened', () => {
    const answeredLate = [...both].reverse();

    expect(receiptOf(answeredLate, 'second')?.windowId).toBe('w3');
    expect(receiptOf(answeredLate, 'first')?.windowId).toBe('w2');
    expect(receiptOf(answeredLate, 'third')).toBeNull();
  });
});

describe('receiptText', () => {
  it('names the new window and sends the user there while nothing is confirmed', () => {
    const { heading, text } = receiptText(withWindowList(newReceipt('w2'), [listed()]));

    expect(heading).toBe(continuing.unconfirmedHeading);
    expect(text).toContain('builder');
    expect(text).toMatch(/trust the folder/);
    expect(text).toMatch(/Look at the new window/);
  });
});
