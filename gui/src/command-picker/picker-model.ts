/**
 * The rows of the command picker: which windows and actions are listed, in
 * what order and under which heading, what part of each visible text is
 * marked, and where the selection goes. The caller hands in the texts as the
 * user sees them and whether each action can run, so nothing here reads the
 * locale, the IPC or the stores.
 */

import { displayGraphemes } from '../chat/middle-ellipsis';
import { createGraphemeSegmenter } from '../display/graphemes';
import {
  formatPathForDisplay,
  sanitizeForDisplay,
  type DisplayLine,
} from '../display/untrusted-text';
import type { ActionBlockReason, ActionVerdict } from '../keymap/action-availability';
import { ACTION_IDS, type ActionId } from '../keymap/key-binding';
import { needsYou, type NeedsYouInput } from '../status-tone';

/** Windows are looked up by name; commands are the actions, typed after a leading `>`. */
export type PickerMode = 'windows' | 'commands';

/** One window as its row shows it. Every text is the one drawn on screen. */
export interface PickerWindow extends NeedsYouInput {
  windowId: string;
  /** Whether the user has seen its wait and put it off. */
  isSeen: boolean;
  name: string;
  /** The room's name, or the folder's for a window in no room. */
  place: string;
  /** The folder's name, with as many of the folders above it as tell it from the others in use. */
  folder: string;
  /** The window's ID as shown, which no two windows share. */
  shownId: string;
  cwd: string;
  /** What the window's CLI is called, and the id of its vendor. */
  cli: string | null;
  vendor: string | null;
  statusWords: string;
  /** What the window says it asks or does; untrusted text of its CLI. */
  said: string | null;
  /** The titles of the plans the window owns; untrusted text of a window. */
  plans: readonly string[];
}

/** One action as its row shows it. */
export interface PickerAction {
  id: ActionId;
  name: string;
  /** Extra words, separated by spaces, that find the action but are not shown. */
  keywords: string;
  section: string;
  verdict: ActionVerdict;
}

/** What the rows are built from. */
export interface PickerSource<W extends PickerWindow, A extends PickerAction = PickerAction> {
  /** In sidebar order. */
  windows: readonly W[];
  /** Whether a window list was read since the app started; until then no window is known. */
  isWindowListRead: boolean;
  currentId: string | null;
  /** In any order: rows follow the action order. */
  actions: readonly A[];
}

/** A part of a shown text, in code points; `end` is excluded. */
export interface MarkSpan {
  start: number;
  end: number;
}

/** Which of the searched texts of a window it is. */
type SearchedRef =
  { field: 'said' | 'cwd' | 'cli' | 'vendor' | 'statusWords' } | { field: 'plan'; index: number };

/** Which text of a window it is; the folder's name and the ID only tell windows apart. */
type TextRef = SearchedRef | { field: 'folder' | 'shownId' };

/** One text of a window a row can show beside its name and place, and the marked parts of it. */
export type PickerText = TextRef & { marks: MarkSpan[] };

export interface PickerWindowRow<W extends PickerWindow> {
  kind: 'window';
  key: string;
  window: W;
  isCurrent: boolean;
  marks: { name: MarkSpan[]; place: MarkSpan[] };
  /** What the window does: what it said, else the title of its plan, else its status in words. */
  doing: PickerText;
  /** Where the typed words were found that nothing of the row above shows. */
  elsewhere: PickerText[];
  /** What tells the window from another listed one of the same name and place. */
  apart: PickerText[];
}

export interface PickerActionRow<A extends PickerAction = PickerAction> {
  kind: 'action';
  key: string;
  action: A;
  blocked: ActionBlockReason | null;
  /** The section name is shown beside the row, once the rows are no longer grouped. */
  showsSection: boolean;
  marks: { name: MarkSpan[] };
}

export type PickerRow<W extends PickerWindow, A extends PickerAction = PickerAction> =
  PickerWindowRow<W> | PickerActionRow<A>;

export type PickerHeading<A extends PickerAction = PickerAction> =
  | { kind: 'needs-you' }
  | { kind: 'other-windows' }
  | { kind: 'actions'; name: A['section'] }
  | null;

export interface PickerSection<W extends PickerWindow, A extends PickerAction = PickerAction> {
  heading: PickerHeading<A>;
  rows: PickerRow<W, A>[];
}

/** Why nothing, or only the New window offer, is listed. `query` is what was typed, prepared for display. */
export type PickerEmpty =
  | { kind: 'no-windows' }
  | { kind: 'windows-unread' }
  | { kind: 'no-window-match'; query: DisplayLine }
  | { kind: 'no-command-match'; query: DisplayLine }
  | null;

export interface PickerState<W extends PickerWindow, A extends PickerAction = PickerAction> {
  input: string;
  mode: PickerMode;
  sections: PickerSection<W, A>[];
  empty: PickerEmpty;
  /** The key of the selected row. */
  selected: string | null;
  /** The windows there were when the rows were last built or refreshed; any other is new. */
  knownWindowIds: ReadonlySet<string>;
}

const COMMAND_PREFIX = '>';

/** The input a mode opens with, and where the caret goes in it. */
export function openingInput(mode: PickerMode): { input: string; caret: number } {
  return mode === 'commands' ? { input: COMMAND_PREFIX, caret: 1 } : { input: '', caret: 0 };
}

/** The picker as it opens in `mode`, with the row Enter should run selected. */
export function openPicker<W extends PickerWindow, A extends PickerAction>(
  mode: PickerMode,
  source: PickerSource<W, A>
): PickerState<W, A> {
  return build(openingInput(mode).input, source);
}

/** Builds the rows again for `input`; the mode follows its leading `>`. */
export function typeInput<W extends PickerWindow, A extends PickerAction>(
  _state: PickerState<W, A>,
  input: string,
  source: PickerSource<W, A>
): PickerState<W, A> {
  return build(input, source);
}

/**
 * The open key of `mode` pressed while the picker is open: the other mode's key
 * opens the picker as that mode opens, and the key of the mode shown does nothing.
 * @returns the new state, or `null` when nothing changes
 */
export function pressOpenKey<W extends PickerWindow, A extends PickerAction>(
  state: PickerState<W, A>,
  mode: PickerMode,
  source: PickerSource<W, A>
): PickerState<W, A> | null {
  return state.mode === mode ? null : openPicker(mode, source);
}

/**
 * Brings the rows up to date without moving them: each row shows its window or
 * action as it is now, a window that is gone loses its row, and a new window is
 * added at the end of where it would go now (only when it matches what is
 * typed). The selection stays, unless its row is gone.
 */
export function refreshPicker<W extends PickerWindow, A extends PickerAction>(
  state: PickerState<W, A>,
  source: PickerSource<W, A>
): PickerState<W, A> {
  const sections =
    state.mode === 'commands'
      ? refreshActionSections(state, source)
      : refreshWindowSections(state, source);
  return finish(state.input, state.mode, sections, source, (rows) =>
    rows.some((row) => row.key === state.selected) ? state.selected : null
  );
}

/**
 * Moves the selection by `distance` rows, stopping at either end. With nothing
 * selected, down goes to the first row and up to the last.
 */
export function moveSelection<W extends PickerWindow, A extends PickerAction>(
  state: PickerState<W, A>,
  direction: 'down' | 'up',
  distance: number
): PickerState<W, A> {
  const rows = rowsOf(state);
  if (rows.length === 0) {
    return state;
  }
  const at = rows.findIndex((row) => row.key === state.selected);
  let next: number;
  if (at === -1) {
    next = direction === 'down' ? 0 : rows.length - 1;
  } else {
    const moved = direction === 'down' ? at + distance : at - distance;
    next = Math.min(rows.length - 1, Math.max(0, moved));
  }
  return { ...state, selected: rows[next]?.key ?? null };
}

/** Selects the row under the pointer. */
export function pointAt<W extends PickerWindow, A extends PickerAction>(
  state: PickerState<W, A>,
  key: string
): PickerState<W, A> {
  return rowsOf(state).some((row) => row.key === key) ? { ...state, selected: key } : state;
}

/** The row Enter runs: the selected row when it can run, else `null`. */
export function chosenRow<W extends PickerWindow, A extends PickerAction>(
  state: PickerState<W, A>
): PickerRow<W, A> | null {
  const row = rowsOf(state).find((candidate) => candidate.key === state.selected);
  if (row === undefined || (row.kind === 'action' && row.blocked !== null)) {
    return null;
  }
  return row;
}

function rowsOf<W extends PickerWindow, A extends PickerAction>(
  state: PickerState<W, A>
): PickerRow<W, A>[] {
  return state.sections.flatMap((section) => section.rows);
}

// --- Building the rows ---

function build<W extends PickerWindow, A extends PickerAction>(
  input: string,
  source: PickerSource<W, A>
): PickerState<W, A> {
  const mode: PickerMode = input.startsWith(COMMAND_PREFIX) ? 'commands' : 'windows';
  const query = prepareQuery(input);
  const sections =
    mode === 'commands' ? actionSections(query, source) : windowSections(query, source);
  // With nothing typed the window the user is at can be on top, and going there does nothing.
  const isFirstChoice = (row: PickerRow<W, A>): boolean =>
    query.words.length > 0 || row.kind !== 'window' || !row.isCurrent;
  return finish(
    input,
    mode,
    sections,
    source,
    (rows) => (rows.find(isFirstChoice) ?? rows[0])?.key ?? null
  );
}

function finish<W extends PickerWindow, A extends PickerAction>(
  input: string,
  mode: PickerMode,
  sections: PickerSection<W, A>[],
  source: PickerSource<W, A>,
  selectedIn: (rows: PickerRow<W, A>[]) => string | null
): PickerState<W, A> {
  const kept = toldApart(sections.filter((section) => section.rows.length > 0));
  const rows = kept.flatMap((section) => section.rows);
  return {
    input,
    mode,
    sections: kept,
    empty: emptyOf(mode, prepareQuery(input), source, rows.length),
    selected: selectedIn(rows),
    knownWindowIds: new Set(source.windows.map((w) => w.windowId)),
  };
}

/** Gives the rows that show the same name and place their folder, and their ID where that is one too. */
function toldApart<W extends PickerWindow, A extends PickerAction>(
  sections: PickerSection<W, A>[]
): PickerSection<W, A>[] {
  const alike = new Map<string, W[]>();
  const shownAs = ({ name, place }: W): string => JSON.stringify([name, place]);
  for (const row of sections.flatMap((section) => section.rows)) {
    if (row.kind === 'window') {
      const key = shownAs(row.window);
      alike.set(key, [...(alike.get(key) ?? []), row.window]);
    }
  }
  const apart = (window: W): PickerText[] => {
    const twins = (alike.get(shownAs(window)) ?? []).filter((other) => other !== window);
    const inOther = twins.filter((other) => other.folder !== window.folder);
    return [
      ...(inOther.length > 0 ? [{ field: 'folder' as const, marks: [] }] : []),
      ...(inOther.length < twins.length ? [{ field: 'shownId' as const, marks: [] }] : []),
    ];
  };
  return sections.map((section) => ({
    ...section,
    rows: section.rows.map((row) =>
      row.kind === 'window' ? { ...row, apart: apart(row.window) } : row
    ),
  }));
}

function emptyOf<W extends PickerWindow, A extends PickerAction>(
  mode: PickerMode,
  query: Query,
  source: PickerSource<W, A>,
  rowCount: number
): PickerEmpty {
  if (mode === 'windows' && query.words.length === 0 && source.windows.length === 0) {
    return { kind: source.isWindowListRead ? 'no-windows' : 'windows-unread' };
  }
  if (rowCount > 0) {
    return null;
  }
  // What was typed is quoted back, and an input method or a paste can carry hidden characters.
  const typed = sanitizeForDisplay(query.text);
  return mode === 'windows'
    ? { kind: 'no-window-match', query: typed }
    : { kind: 'no-command-match', query: typed };
}

function windowSections<W extends PickerWindow, A extends PickerAction>(
  query: Query,
  source: PickerSource<W, A>
): PickerSection<W, A>[] {
  if (query.words.length === 0) {
    if (source.windows.length === 0) {
      return [{ heading: null, rows: newWindowOffer(source) }];
    }
    const rowsWhere = (isListed: (w: W) => boolean): PickerRow<W, A>[] =>
      source.windows.filter(isListed).map((w) => windowRow(w, null, source));
    return [
      { heading: NEEDS_YOU, rows: rowsWhere(needsYou) },
      { heading: OTHER_WINDOWS, rows: rowsWhere((w) => !needsYou(w)) },
    ];
  }
  const matched = source.windows.flatMap((w) => {
    const match = matchWindow(w, query);
    return match === null ? [] : [{ w, match }];
  });
  // A window named in full is the one looked for, so it goes above even one that waits.
  // Array sort is stable, so the sidebar order decides among the rest.
  matched.sort(
    (a, b) =>
      Number(isWholeName(b.match)) - Number(isWholeName(a.match)) ||
      callRank(b.w) - callRank(a.w) ||
      compareRanks(a.match, b.match)
  );
  return [{ heading: null, rows: matched.map(({ w, match }) => windowRow(w, match, source)) }];
}

/** A window that waits goes above the others, one the user has seen below the ones still to be seen. */
function callRank(window: PickerWindow): number {
  return needsYou(window) ? (window.isSeen ? 1 : 2) : 0;
}

const NEEDS_YOU = { kind: 'needs-you' } as const;
const OTHER_WINDOWS = { kind: 'other-windows' } as const;

/** With nothing open, the windows mode offers to open one, so it is never a dead end. */
function newWindowOffer<W extends PickerWindow, A extends PickerAction>(
  source: PickerSource<W, A>
): PickerRow<W, A>[] {
  const action = source.actions.find((candidate) => candidate.id === 'open-window-form');
  return action === undefined ? [] : [actionRow(action, null, false)];
}

function windowRow<W extends PickerWindow, A extends PickerAction>(
  window: W,
  match: WindowMatch | null,
  source: PickerSource<W, A>
): PickerWindowRow<W> {
  return {
    kind: 'window',
    key: `window:${window.windowId}`,
    window,
    isCurrent: window.windowId === source.currentId,
    marks: match?.marks ?? { name: [], place: [] },
    doing: match?.doing ?? { ...doingOf(window), marks: [] },
    elsewhere: match?.elsewhere ?? [],
    apart: [],
  };
}

function actionSections<W extends PickerWindow, A extends PickerAction>(
  query: Query,
  source: PickerSource<W, A>
): PickerSection<W, A>[] {
  const listed = [...source.actions]
    .filter((action) => action.id !== 'open-command-palette')
    .sort((a, b) => ACTION_IDS.indexOf(a.id) - ACTION_IDS.indexOf(b.id));
  if (query.words.length === 0) {
    const bySection = new Map<A['section'], PickerRow<W, A>[]>();
    for (const action of listed) {
      const rows = bySection.get(action.section) ?? [];
      rows.push(actionRow(action, null, false));
      bySection.set(action.section, rows);
    }
    return Array.from(bySection, ([name, rows]): PickerSection<W, A> => ({
      heading: { kind: 'actions', name },
      rows,
    }));
  }
  const matched = listed.flatMap((action) => {
    const match = matchAction(action, query);
    return match === null ? [] : [{ action, match }];
  });
  // Array sort is stable, so the action order decides among the rest.
  matched.sort(
    (a, b) =>
      compareRanks(a.match, b.match) || Number(!a.action.verdict.ok) - Number(!b.action.verdict.ok)
  );
  return [
    {
      heading: null,
      rows: matched.map(({ action, match }) => actionRow(action, match.marks, true)),
    },
  ];
}

function actionRow<A extends PickerAction>(
  action: A,
  marks: { name: MarkSpan[] } | null,
  showsSection: boolean
): PickerActionRow<A> {
  return {
    kind: 'action',
    key: `action:${action.id}`,
    action,
    blocked: action.verdict.ok ? null : action.verdict.reason,
    showsSection,
    marks: marks ?? { name: [] },
  };
}

// --- Keeping the rows while the picker is open ---

function refreshWindowSections<W extends PickerWindow, A extends PickerAction>(
  state: PickerState<W, A>,
  source: PickerSource<W, A>
): PickerSection<W, A>[] {
  const query = prepareQuery(state.input);
  const byId = new Map(source.windows.map((w) => [w.windowId, w]));
  const matchOf = (w: W) => (query.words.length === 0 ? null : matchWindow(w, query));
  const sections: PickerSection<W, A>[] = state.sections.map((section) => ({
    heading: section.heading,
    rows: section.rows.flatMap((row): PickerRow<W, A>[] => {
      if (row.kind === 'action') {
        // The only action row here is the New window offer; the check below rebuilds it.
        return [];
      }
      const now = byId.get(row.window.windowId);
      return now === undefined ? [] : [windowRow(now, matchOf(now), source)];
    }),
  }));

  for (const w of source.windows) {
    if (state.knownWindowIds.has(w.windowId)) {
      continue;
    }
    if (query.words.length > 0) {
      const match = matchWindow(w, query);
      if (match !== null) {
        sectionFor(sections, null, sections.length).rows.push(windowRow(w, match, source));
      }
      continue;
    }
    const needing = needsYou(w);
    // The section order is fixed: Needs you above the other windows.
    const at = needing
      ? sections.findIndex((section) => section.heading?.kind === 'other-windows')
      : sections.length;
    sectionFor(
      sections,
      needing ? NEEDS_YOU : OTHER_WINDOWS,
      at === -1 ? sections.length : at
    ).rows.push(windowRow(w, null, source));
  }

  const hasRows = sections.some((section) => section.rows.length > 0);
  if (!hasRows && query.words.length === 0 && source.windows.length === 0) {
    return [{ heading: null, rows: newWindowOffer(source) }];
  }
  return sections;
}

/** The section with `heading`, inserted at `at` when there is none. */
function sectionFor<W extends PickerWindow, A extends PickerAction>(
  sections: PickerSection<W, A>[],
  heading: PickerHeading<A>,
  at: number
): PickerSection<W, A> {
  const found = sections.find((section) => section.heading?.kind === heading?.kind);
  if (found !== undefined) {
    return found;
  }
  const created: PickerSection<W, A> = { heading, rows: [] };
  sections.splice(at, 0, created);
  return created;
}

function refreshActionSections<W extends PickerWindow, A extends PickerAction>(
  state: PickerState<W, A>,
  source: PickerSource<W, A>
): PickerSection<W, A>[] {
  return state.sections.map((section) => ({
    heading: section.heading,
    rows: section.rows.flatMap((row) =>
      row.kind === 'action' ? refreshActionRow(row, source) : []
    ),
  }));
}

function refreshActionRow<W extends PickerWindow, A extends PickerAction>(
  row: PickerActionRow<A>,
  source: PickerSource<W, A>
): PickerRow<W, A>[] {
  const now = source.actions.find((action) => action.id === row.action.id);
  return now === undefined ? [] : [actionRow(now, row.marks, row.showsSection)];
}

// --- Matching ---

/**
 * How a typed word is prepared before it is folded, so it takes the form the
 * field it is matched against shows on screen.
 */
const WORD_FORMS = {
  line: sanitizeForDisplay,
  path: formatPathForDisplay,
  typed: (word: string): string => word,
} as const satisfies Record<string, (word: string) => string>;

type WordForm = keyof typeof WORD_FORMS;

/** The form each window field is shown in; the status words are UI text. */
const WINDOW_FIELD_FORMS = {
  name: 'line',
  place: 'path',
  said: 'line',
  plan: 'line',
  cwd: 'path',
  cli: 'line',
  vendor: 'line',
  statusWords: 'typed',
} as const satisfies Record<
  keyof PickerWindowRow<PickerWindow>['marks'] | SearchedRef['field'],
  WordForm
>;

/** An action's texts are all UI text. */
const ACTION_FIELD_FORM: WordForm = 'typed';

/** A typed text, prepared and folded in each form. */
type Forms = Readonly<Record<WordForm, string>>;

interface Query {
  /** What was typed after the `>`, trimmed: the text an empty result quotes back. */
  text: string;
  /** The words, each once. Empty when nothing is typed. */
  words: Forms[];
  /** The whole input, with its runs of spaces made one and its ends trimmed. */
  whole: Forms;
}

function prepareQuery(input: string): Query {
  const bare = input.startsWith(COMMAND_PREFIX) ? input.slice(COMMAND_PREFIX.length) : input;
  // Split before preparing: a field's maker would turn some spaces into written-out characters.
  const words = new Map<string, Forms>();
  for (const typed of bare.split(/\s+/u)) {
    if (typed !== '') {
      const word = formsOf(typed);
      words.set(JSON.stringify(word), word);
    }
  }
  const whole = formsOf(bare);
  return {
    text: bare.trim(),
    words: Array.from(words.values()),
    whole: eachForm((form) => collapseSpaces(whole[form])),
  };
}

function formsOf(text: string): Forms {
  return eachForm((form) => fold(WORD_FORMS[form](text)).folded);
}

/** The one place the forms are listed; `Forms` makes a missing form a type error. */
function eachForm(make: (form: WordForm) => string): Forms {
  return { line: make('line'), path: make('path'), typed: make('typed') };
}

/** A shown text folded, with the form a typed word takes to match it. */
interface Field {
  text: FoldedText;
  form: WordForm;
}

function fieldOf(text: string, form: WordForm): Field {
  return { text: fold(text), form };
}

function collapseSpaces(text: string): string {
  return text.replace(/\s+/gu, ' ').trim();
}

/** Where a row ranks: its stage first (lower comes first), then its words found outside the name. */
interface Rank {
  stage: number;
  /** The words found only in a field other than the name; fewer comes first. Only the other-field stage can hold any. */
  outsideNameWords: number;
}

/** An action's match: its rank and the marked parts of its name. */
interface ActionMatch extends Rank {
  marks: { name: MarkSpan[] };
}

function isWholeName(rank: Rank): boolean {
  return rank.stage === WHOLE_NAME_STAGE;
}

function compareRanks(a: Rank, b: Rank): number {
  return a.stage - b.stage || a.outsideNameWords - b.outsideNameWords;
}

/**
 * Stage 0 is the whole name; 1 its start; 2 a word start in it; 3 its middle.
 * A row takes the last stage when any of its words is found only in another field.
 */
const WHOLE_NAME_STAGE = 0;
const OTHER_FIELD_STAGE = 4;

interface WindowMatch extends Rank {
  marks: PickerWindowRow<PickerWindow>['marks'];
  doing: PickerText;
  elsewhere: PickerText[];
}

/** The text `ref` names, `null` when the window has none. */
function pickerText<W extends PickerWindow>(
  w: W,
  ref: TextRef
):
  | W['statusWords']
  | W['plans'][number]
  | NonNullable<W['said' | 'cwd' | 'cli' | 'vendor' | 'folder' | 'shownId']>
  | null {
  return ref.field === 'plan' ? (w.plans[ref.index] ?? null) : w[ref.field];
}

/** What a row says its window does. */
function doingOf(w: PickerWindow): SearchedRef {
  if (w.said !== null) {
    return { field: 'said' };
  }
  return w.plans.length > 0 ? { field: 'plan', index: 0 } : { field: 'statusWords' };
}

/** Every text of a window but its name and place, in the order a hit in them is told. */
function textRefsOf(w: PickerWindow): SearchedRef[] {
  return [
    { field: 'said' },
    ...w.plans.map((_, index): SearchedRef => ({ field: 'plan', index })),
    { field: 'cwd' },
    { field: 'cli' },
    { field: 'vendor' },
    { field: 'statusWords' },
  ];
}

function isSameText(a: TextRef, b: TextRef): boolean {
  return a.field === b.field && (a.field !== 'plan' || b.field !== 'plan' || a.index === b.index);
}

function matchWindow(w: PickerWindow, query: Query): WindowMatch | null {
  const name = fieldOf(w.name, WINDOW_FIELD_FORMS.name);
  const place = fieldOf(w.place, WINDOW_FIELD_FORMS.place);
  const texts = textRefsOf(w).flatMap((ref) => {
    const text = pickerText(w, ref);
    return text === null ? [] : [{ ref, field: fieldOf(text, WINDOW_FIELD_FORMS[ref.field]) }];
  });
  const rank = stageOf(name, [place, ...texts.map(({ field }) => field)], query);
  if (rank === null) {
    return null;
  }
  const doing = doingOf(w);
  const shown = texts.find(({ ref }) => isSameText(ref, doing));
  const drawn = [name, place, ...(shown === undefined ? [] : [shown.field])];
  // A word the row shows already is not told a second time, and one it does not show is told once.
  let untold = query.words.filter((word) => !drawn.some((field) => holds(field, word)));
  const elsewhere: PickerText[] = [];
  for (const { ref, field } of texts) {
    const told = untold.filter((word) => holds(field, word));
    if (told.length > 0) {
      elsewhere.push({ ...ref, marks: wordMarks(field, told) });
      untold = untold.filter((word) => !told.includes(word));
    }
  }
  return {
    ...rank,
    marks: {
      name: isWholeName(rank) ? [wholeSpan(name.text)] : wordMarks(name, query.words),
      place: wordMarks(place, query.words),
    },
    doing: { ...doing, marks: shown === undefined ? [] : wordMarks(shown.field, query.words) },
    elsewhere,
  };
}

function holds(field: Field, word: Forms): boolean {
  return field.text.folded.includes(word[field.form]);
}

function matchAction(action: PickerAction, query: Query): ActionMatch | null {
  const name = fieldOf(action.name, ACTION_FIELD_FORM);
  const others = [
    fieldOf(action.keywords, ACTION_FIELD_FORM),
    fieldOf(action.section, ACTION_FIELD_FORM),
  ];
  const rank = stageOf(name, others, query);
  if (rank === null) {
    return null;
  }
  return {
    ...rank,
    marks: { name: isWholeName(rank) ? [wholeSpan(name.text)] : wordMarks(name, query.words) },
  };
}

/**
 * The rank of a row, or `null` when some word is in none of its fields. A
 * whole-name match is stage 0 with no words outside the name; otherwise the
 * row takes the stage of its weakest word and counts the words only another field holds.
 */
function stageOf(name: Field, others: readonly Field[], query: Query): Rank | null {
  let worst = 0;
  let outsideNameWords = 0;
  for (const word of query.words) {
    const inName = nameStage(name.text.folded, word[name.form]);
    if (inName === null) {
      if (!others.some((field) => holds(field, word))) {
        return null;
      }
      outsideNameWords += 1;
    }
    worst = Math.max(worst, inName ?? OTHER_FIELD_STAGE);
  }
  return collapseSpaces(name.text.folded) === query.whole[name.form]
    ? { stage: WHOLE_NAME_STAGE, outsideNameWords: 0 }
    : { stage: worst, outsideNameWords };
}

function wordMarks(field: Field, words: readonly Forms[]): MarkSpan[] {
  return marksOf(
    field.text,
    words.map((word) => word[field.form])
  );
}

function nameStage(name: string, word: string): number | null {
  let best: number | null = null;
  for (let at = name.indexOf(word); at !== -1; at = name.indexOf(word, at + 1)) {
    if (at === 0) {
      return 1;
    }
    best = Math.min(best ?? 3, startsWord(name, at) ? 2 : 3);
  }
  return best;
}

// A mark joins the letter before it, so a word starts after anything but these.
const WORD_CHAR = /[\p{L}\p{N}\p{M}]/u;

function startsWord(text: string, at: number): boolean {
  const before = Array.from(text.slice(Math.max(0, at - 2), at)).pop();
  return before === undefined || !WORD_CHAR.test(before);
}

/** Where each word is first found in a text, joined where they overlap or touch. */
function marksOf(text: FoldedText, words: readonly string[]): MarkSpan[] {
  const spans = words.flatMap((word) => {
    const at = text.folded.indexOf(word);
    return at === -1 ? [] : [spanOf(text, at, at + word.length)];
  });
  spans.sort((a, b) => a.start - b.start);
  const joined: MarkSpan[] = [];
  for (const span of spans) {
    const last = joined[joined.length - 1];
    if (last !== undefined && span.start <= last.end) {
      last.end = Math.max(last.end, span.end);
    } else {
      joined.push({ ...span });
    }
  }
  return joined;
}

function wholeSpan(text: FoldedText): MarkSpan {
  return { start: 0, end: text.clusterStarts[text.clusterStarts.length - 1] ?? 0 };
}

// --- Folding ---

/**
 * A text folded cluster by cluster, with the way back: `clusterOfUnit[i]` is the
 * cluster the folded UTF-16 unit `i` came from, and `clusterStarts[c]` the code
 * point where cluster `c` starts in the shown text (one more entry for the end).
 */
interface FoldedText {
  folded: string;
  clusterOfUnit: number[];
  clusterStarts: number[];
}

// Older WebKit lacks Intl.Segmenter. There, a base character with its combining
// marks and half-width voiced marks is one cluster, so a decomposed or half-width
// ga still folds to the ga typed through an IME.
const segmenter = createGraphemeSegmenter();
const FALLBACK_CLUSTER = /\P{M}[\p{M}\u{FF9E}\u{FF9F}]*|\p{M}+/gu;

function segmentClusters(text: string): string[] {
  if (segmenter === null) {
    return text.match(FALLBACK_CLUSTER) ?? [];
  }
  return Array.from(segmenter.segment(text), (part) => part.segment);
}

/** A written-out character is one cluster, so a word found inside it marks all of it. */
function clustersOf(text: string): string[] {
  return displayGraphemes(text, segmentClusters);
}

function fold(text: string): FoldedText {
  let folded = '';
  const clusterOfUnit: number[] = [];
  const clusterStarts: number[] = [0];
  let codePoints = 0;
  clustersOf(text).forEach((cluster, index) => {
    const part = cluster.normalize('NFKC').toLowerCase();
    folded += part;
    for (let unit = 0; unit < part.length; unit += 1) {
      clusterOfUnit.push(index);
    }
    codePoints += Array.from(cluster).length;
    clusterStarts.push(codePoints);
  });
  return { folded, clusterOfUnit, clusterStarts };
}

/** The shown span of the folded units `[start, end)`, widened to whole clusters. */
function spanOf(text: FoldedText, start: number, end: number): MarkSpan {
  const first = text.clusterOfUnit[start] ?? 0;
  const last = text.clusterOfUnit[end - 1] ?? first;
  return { start: text.clusterStarts[first] ?? 0, end: text.clusterStarts[last + 1] ?? 0 };
}
