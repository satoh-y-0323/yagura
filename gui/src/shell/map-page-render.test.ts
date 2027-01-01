/**
 * What the map says of every window, and that where a window stands on it depends on
 * nothing but the folder it runs in and when it was opened.
 */
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import { formatPathForDisplay, sanitizeForDisplay } from '../display/untrusted-text';
import type { DetectedStatusView } from '../ipc/session-boundary';
import { groupByRoom } from '../sidebar/room-groups';
import { windowSections } from '../sidebar/window-sections';
import type { WindowEntry } from '../stores/window-registry';
import { describeWindowRow, map, picker, sidebar, statusLabels } from '../ui-messages';
import MapPage from './MapPage.svelte';

const noop = (): void => undefined;
const MINUTE = 60_000;
const NOW = 100 * MINUTE;

function entryOf(
  name: string,
  cwd: string,
  detected: DetectedStatusView,
  overrides: Partial<WindowEntry> = {}
): WindowEntry {
  return {
    windowId: name,
    displayWindowId: sanitizeForDisplay(name),
    mark: { cells: 0b010_111_001_100_011, hue: 4 },
    name,
    displayName: sanitizeForDisplay(name),
    vendor: 'vendor',
    displayVendor: sanitizeForDisplay('vendor'),
    cwd,
    displayCwd: formatPathForDisplay(cwd),
    detected,
    statusRev: null,
    statusBoot: null,
    room: null,
    displayDetectionWarning: null,
    mcpConnected: null,
    statusReportsMissing: null,
    transcript: 'awaited',
    continues: null,
    display: {
      position: null,
      size: null,
      zOrder: 0,
      isMinimized: false,
      isMaximized: false,
      restoreBounds: null,
    },
    ...overrides,
  };
}

const NONE_SEEN: ReadonlySet<string> = new Set();

function drawn(entries: readonly WindowEntry[], props: Record<string, unknown> = {}): string {
  return render(MapPage, {
    props: {
      groups: groupByRoom(entries, new Set(), []),
      sections: windowSections(entries, [], NONE_SEEN),
      seen: NONE_SEEN,
      nowMs: NOW,
      currentWindowId: null,
      startWindowId: null,
      workMode: 'focus' as const,
      awaitingPermission: new Set<string>(),
      onOpenWindow: noop,
      onNewWindow: noop,
      onClose: noop,
      ...props,
    },
  }).body;
}

/** The text of `html` as a user reads it, without the markup. */
function words(html: string): string {
  return html
    .replace(/<!--.*?-->|<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

/** `html` without the unseen counts that only keep room for the ones shown. */
function withoutRoom(html: string): string {
  return html.replace(/<div[^>]* aria-hidden="true"[^>]*>[\s\S]*?<\/div>/g, '');
}

/** Each section's heading, then its tiles in order: their ids and what they say. */
function sectionsOf(html: string): { title: string; tiles: Record<string, string> }[] {
  return Array.from(
    html.matchAll(/<section class="map-page__section[^>]*>([\s\S]*?)<\/section>/g),
    ([, section = '']) => ({
      title: words(/<h2[^>]*>([\s\S]*?)<\/h2>/.exec(section)?.[1] ?? ''),
      tiles: Object.fromEntries(
        Array.from(
          section.matchAll(/<button[^>]*data-map-tile="([^"]*)"[^>]*>([\s\S]*?)<\/button>/g),
          ([, windowId = '', content = '']) => [windowId, words(content)]
        )
      ),
    })
  );
}

const asked = (text: string, at_ms: number): Partial<WindowEntry> => ({
  statusDetail: { seq: 1, kind: 'asks', text: sanitizeForDisplay(text), at_ms },
});

describe('MapPage', () => {
  const ENTRIES = [
    entryOf('one', '/web', { status: 'running' }, { statusAtMs: NOW - 12 * MINUTE }),
    entryOf('two', '/api', { status: 'idle' }),
    entryOf('three', '/web', { status: 'waiting_approval' }, asked('Run it?', NOW - 6 * MINUTE)),
  ];

  it('has a section for each folder, with the windows in the order they were opened', () => {
    expect(sectionsOf(drawn(ENTRIES))).toEqual([
      {
        title: '/web 2',
        tiles: {
          one: `one ${statusLabels.running} 12 min`,
          three: `three Run it? ${statusLabels.waiting_approval} 6 min`,
        },
      },
      // Nothing was told of it, so nothing but its state is said.
      { title: '/api 1', tiles: { two: `two ${statusLabels.idle}` } },
    ]);
  });

  it('words a wait as one for an answer only while the window waits and its CLI told so', () => {
    const question = { seq: 1, kind: 'none', wants_answer: true } as const;
    const tilesOf = (status: 'waiting_approval' | 'running'): unknown =>
      sectionsOf(drawn([entryOf('one', '/web', { status }, { statusDetail: question })]))[0]?.tiles;
    expect(tilesOf('waiting_approval')).toEqual({ one: `one ${statusLabels.waiting_answer}` });
    expect(tilesOf('running')).toEqual({ one: `one ${statusLabels.running}` });
  });

  it('lights no tile whose wait the user has seen, counts it apart and says that it is seen', () => {
    const entries = ['new', 'put-off'].map((name) =>
      entryOf(name, '/web', { status: 'waiting_input' }, { statusAtMs: NOW - 12 * MINUTE })
    );
    const seen = new Set(['put-off']);
    const html = drawn(entries, { seen, sections: windowSections(entries, [], seen) });

    const lit = Array.from(
      html.matchAll(/<button[^>]*data-map-tile="([^"]*)"[^>]*>/g),
      ([tag, windowId]) => [windowId, tag.includes('data-lamp')]
    );
    expect(lit).toEqual([
      ['new', true],
      ['put-off', false],
    ]);
    expect(words(withoutRoom(html))).toContain(`${sidebar.waitingForYou(1)} ${map.seen(1)}`);
    const nameOf = (entry: WindowEntry, isSeen: boolean): string =>
      describeWindowRow(entry.displayName, 'waiting_input', false, isSeen);
    const [fresh, putOff] = entries;
    expect(html).toContain(`>${fresh === undefined ? '' : nameOf(fresh, false)}<`);
    expect(html).toContain(`>${putOff === undefined ? '' : nameOf(putOff, true)}<`);
  });

  it('keeps every window in its place whatever its state', () => {
    const places = (entries: readonly WindowEntry[]): string[][] =>
      sectionsOf(drawn(entries)).map(({ tiles }) => Object.keys(tiles));
    const others: readonly DetectedStatusView[] = [
      { status: 'waiting_input' },
      { status: 'unknown', reason: null },
      { status: 'exited' },
    ];
    const changed = ENTRIES.map((entry, index) => ({
      ...entry,
      detected: others[index] ?? entry.detected,
    }));

    expect(places(changed)).toEqual(places(ENTRIES));
    expect(places(ENTRIES)).toEqual([['one', 'three'], ['two']]);
  });

  it('counts the windows and those of each state there is one of', () => {
    const header = /<header[\s\S]*?<\/header>/.exec(drawn(ENTRIES))?.[0] ?? '';

    expect(words(withoutRoom(header))).toBe(
      [
        picker.windowCount(3),
        sidebar.waitingForYou(1),
        map.working(1),
        map.idle(1),
        map.backToOne,
        map.backKey,
      ].join(' ')
    );
    expect(drawn(ENTRIES, { workMode: 'canvas' })).toContain(map.backToWindows);
  });

  it('has one Tab stop among the tiles: the one the map was opened from, else the first', () => {
    const stop = (startWindowId: string | null): string[] =>
      Array.from(
        drawn(ENTRIES, { startWindowId }).matchAll(/<button[^>]*data-map-tile="([^"]*)"[^>]*>/g)
      ).flatMap(([tag, windowId = '']) =>
        tag.includes('tabindex="0"') && tag.includes('data-focus-home') ? [windowId] : []
      );

    expect(stop('three')).toEqual(['three']);
    expect(stop(null)).toEqual(['one']);
    expect(stop('gone')).toEqual(['one']);
  });

  it('leaves the way back when the last window is gone', () => {
    const html = drawn([]);

    expect(words(withoutRoom(html))).toBe(
      `${picker.windowCount(0)} ${map.backToOne} ${map.backKey} ${sidebar.empty}`
    );
    expect(html).toContain('data-focus-home');
  });
});
