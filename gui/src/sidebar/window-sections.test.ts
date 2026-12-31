/** The parts of the window list: which window is in which, in what order, and what a filter leaves. */
import { describe, expect, it } from 'vitest';

import type { StatusDetail, TaskReportMark, WindowStatus } from '../ipc/session-boundary';
import {
  cardCount,
  listedWindows,
  listLines,
  shownSections,
  windowSections,
  type ListedWindow,
  type WindowSections,
} from './window-sections';

function win(
  windowId: string,
  status: WindowStatus,
  facts: { at?: number; asked?: number; report?: TaskReportMark['state'] } = {}
): ListedWindow {
  const detail: StatusDetail | undefined =
    facts.asked === undefined ? undefined : { seq: 1, kind: 'none', at_ms: facts.asked };
  return {
    windowId,
    detected: status === 'unknown' ? { status, reason: null } : { status },
    ...(facts.at === undefined ? {} : { statusAtMs: facts.at }),
    ...(detail === undefined ? {} : { statusDetail: detail }),
    ...(facts.report === undefined ? {} : { taskReport: { seq: 1, state: facts.report } }),
  };
}

const NONE_SEEN: ReadonlySet<string> = new Set();

const idsOf = (sections: WindowSections<ListedWindow>) => ({
  waiting: sections.waiting.map(({ windowId }) => windowId),
  seen: sections.seen.map(({ windowId }) => windowId),
  working: sections.working.map(({ windowId }) => windowId),
  unknown: sections.unknown.map(({ windowId }) => windowId),
  idle: sections.idle.map(({ windowId }) => windowId),
});

describe('windowSections', () => {
  it('puts the longest wait on top, whatever it waits for and wherever its tab is', () => {
    const entries = [
      win('new', 'waiting_approval', { at: 300 }),
      win('old', 'waiting_input', { at: 100 }),
      win('middle', 'waiting_approval', { at: 200 }),
    ];

    expect(idsOf(windowSections(entries, ['new', 'middle', 'old'], NONE_SEEN)).waiting).toEqual([
      'old',
      'middle',
      'new',
    ]);
  });

  it('counts a wait from the question now shown, not from the status it followed another in', () => {
    const entries = [
      win('asked-again', 'waiting_input', { at: 100, asked: 300 }),
      win('asked-once', 'waiting_input', { at: 200 }),
    ];

    expect(idsOf(windowSections(entries, [], NONE_SEEN)).waiting).toEqual([
      'asked-once',
      'asked-again',
    ]);
  });

  it('puts waits nobody told the start of below the others, in the user’s order', () => {
    const entries = [
      win('a', 'waiting_input'),
      win('b', 'waiting_input'),
      win('told', 'waiting_input', { at: 900 }),
    ];

    expect(idsOf(windowSections(entries, ['b', 'a', 'told'], NONE_SEEN)).waiting).toEqual([
      'told',
      'b',
      'a',
    ]);
  });

  it('keeps the user’s order below the waiting ones, with windows that have no place in it last', () => {
    const entries = [
      win('w1', 'running'),
      win('unplaced', 'running'),
      win('w2', 'running'),
      win('i1', 'idle'),
      win('i2', 'interrupted'),
      win('i3', 'exited'),
      win('u', 'unknown'),
    ];

    const sections = windowSections(entries, ['i3', 'w2', 'i2', 'u', 'i1', 'w1'], NONE_SEEN);

    expect(idsOf(sections)).toEqual({
      waiting: [],
      seen: [],
      working: ['w2', 'w1', 'unplaced'],
      unknown: ['u'],
      idle: ['i3', 'i2', 'i1'],
    });
    expect(listedWindows(sections).map(({ windowId }) => windowId)).toEqual([
      'w2',
      'w1',
      'unplaced',
      'u',
      'i3',
      'i2',
      'i1',
    ]);
  });

  it('puts the waits the user has seen below the others, the longest on top, above the ones at work', () => {
    const entries = [
      win('works', 'running'),
      win('seen-later', 'waiting_input', { at: 200 }),
      win('new', 'waiting_input', { at: 300 }),
      win('seen-first', 'waiting_input', { at: 100 }),
    ];

    const sections = windowSections(entries, [], new Set(['seen-later', 'seen-first']));

    expect(idsOf(sections)).toMatchObject({
      waiting: ['new'],
      seen: ['seen-first', 'seen-later'],
      working: ['works'],
    });
    expect(listLines(sections).map(({ key }) => key)).toEqual([
      'heading:waiting',
      'window:new',
      'heading:seen',
      'window:seen-first',
      'window:seen-later',
      'heading:working',
      'window:works',
    ]);
  });

  it('does not count a window that waits for the window it reports to', () => {
    const entries = [
      win('reported', 'waiting_input', { at: 1, report: 'standing' }),
      win('left', 'waiting_input', { at: 2, report: 'no_reader' }),
    ];

    const sections = idsOf(windowSections(entries, [], NONE_SEEN));

    expect(sections.waiting).toEqual(['left']);
    expect(sections.idle).toEqual(['reported']);
  });
});

describe('shownSections', () => {
  const sections = windowSections(
    [
      win('waits', 'waiting_input'),
      win('works', 'running'),
      win('unknown', 'unknown'),
      win('idles', 'idle'),
      win('put-off', 'waiting_input'),
      win('other', 'idle'),
    ],
    [],
    new Set(['put-off'])
  );

  it('hides only the working and idle windows of a hidden room', () => {
    const hidden = new Set(['waits', 'put-off', 'works', 'unknown', 'idles']);

    expect(idsOf(shownSections(sections, { onlyNeedsYou: false, hidden }))).toEqual({
      waiting: ['waits'],
      seen: ['put-off'],
      working: [],
      unknown: ['unknown'],
      idle: ['other'],
    });
  });

  it('leaves the windows that wait, or may wait, while the Needs you filter is on', () => {
    expect(idsOf(shownSections(sections, { onlyNeedsYou: true, hidden: new Set() }))).toEqual({
      waiting: ['waits'],
      seen: ['put-off'],
      working: [],
      unknown: ['unknown'],
      idle: [],
    });
  });
});

describe('listLines', () => {
  it('heads each part that has a window, and keeps the key of a window that goes to another', () => {
    const linesOf = (status: WindowStatus) =>
      listLines(
        windowSections([win('a', status), win('b', 'idle'), win('c', 'idle')], [], NONE_SEEN)
      );
    const drawn = linesOf('waiting_input').map((line) =>
      line.kind === 'row'
        ? [line.part, line.entry.windowId, line.index]
        : [line.part, 'heading', line.count]
    );

    expect(drawn).toEqual([
      ['waiting', 'heading', 1],
      ['waiting', 'a', 0],
      ['idle', 'heading', 2],
      ['idle', 'b', 0],
      ['idle', 'c', 1],
    ]);
    const keyOfA = (status: WindowStatus) =>
      linesOf(status).find((line) => line.kind === 'row' && line.entry.windowId === 'a')?.key;
    expect(keyOfA('waiting_input')).toBeDefined();
    expect(keyOfA('running')).toBe(keyOfA('waiting_input'));
  });
});

describe('cardCount', () => {
  it('makes every one of up to five waiting windows a card, and three of six or more', () => {
    expect([0, 1, 5, 6, 7, 21].map(cardCount)).toEqual([0, 1, 5, 3, 3, 3]);
  });
});
