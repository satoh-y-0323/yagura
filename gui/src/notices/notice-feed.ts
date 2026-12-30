/**
 * The one place that decides which notice goes where, which cards the lane
 * shows, and what is read out. The strip, the lane, the Notifications list and
 * the announcer only draw what this returns. Pure: it reads no clock and holds
 * no timer.
 */
import {
  banners,
  describeAnnouncement,
  describeNoticeAndMore,
  describeWindowCall,
  type TitleParts,
} from '../ui-messages';
import type { EventKey, EventLog } from './event-log';
import type { LaneCapacity } from './lane-capacity';
import {
  classifyNotice,
  type NoticeAction,
  type NoticeCategory,
  type NoticeClass,
  type NoticeDraft,
  type NoticeText,
  type StateNoticeKey,
} from './notice-model';
import type { UiText } from '../display/ui-text';
import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
import type { ApprovalFacts } from '../session/approval-types';
import type { NotificationPreferences } from './notification-preferences';
import type { WindowCallState, WindowCallStatus } from './window-calls';

type Tone = NoticeClass['tone'];

/** What every notice carries, wherever it is shown. */
interface NoticeBody extends Pick<NoticeClass, 'blocking' | 'tone' | 'dismissible'> {
  /** Unique and only growing, so the list's order and the unseen count need no clock. */
  seq: number;
  title: NoticeText;
  detail: NoticeText | null;
  action: NoticeAction | null;
  /** The request an expired-approval notice reports; `null` for every other notice. */
  approvalFacts: ApprovalFacts | null;
  /** When an event was recorded, `HH:mm`; `null` for a state notice. */
  at: UiText | null;
}

/** A numbered notice: a state the app is in, or something that happened. */
export type Notice = NoticeBody &
  ({ source: 'state'; key: StateNoticeKey } | { source: 'event'; key: EventKey });

/** What the feed remembers between runs about numbering. */
export interface NoticeMemory {
  /** The next number handed out, to state notices here and to events by `appendEvent`. */
  readonly nextSeq: number;
  /** The number of each state notice on show, by what it says; forgotten once it is gone. */
  readonly stateSeqs: ReadonlyMap<string, number>;
  /** Every notice numbered up to this has been put on the lane, read out, or passed over. */
  readonly handledThrough: number;
}

/** One item on the lane: notices of one kind folded together. */
export interface LaneEntry {
  readonly id: string;
  readonly seqs: readonly number[];
  readonly tone: Tone;
  /** Changes when an event is folded in, so a running timer starts over. */
  readonly restart: number;
}

/**
 * What the lane holds between runs; the shell hands it back as it was returned.
 * It records only what is on the lane and which calls were read, never what was left
 * out, so which cards show is derived afresh from the lane and the width.
 */
export interface LaneState {
  /** In the order the items came. */
  readonly lane: readonly LaneEntry[];
  /** The sentence revision read out for each calling window. */
  readonly readCalls: ReadonlyMap<string, number>;
  readonly nextMark: number;
}

/** One card on the lane as the parts draw it. */
export interface LaneItem {
  id: string;
  /** The whole sentence, with "and N more" when events are folded in: the name and the tooltip. */
  title: NoticeText;
  /** The latest sentence alone, without the folded count: what a card draws when it names no one. */
  sentence: NoticeText;
  /** The title split around the window's name so only the name is cut short; `null` when it names none. */
  parts: TitleParts | null;
  /** How many other events are folded into the card. */
  folded: number;
  tone: Tone;
  /** Whether it goes with time; otherwise it stays until closed. */
  timed: boolean;
  /** A new value tells the part to start the time over. */
  restart: number;
  action: NoticeAction | null;
  /** The seq of the notice the title, action and detail come from, the latest folded in. */
  titleSeq: number;
  detail: NoticeText | null;
}

/** What one run is decided from. */
export interface NoticeFeedInput {
  drafts: NoticeDraft[];
  log: EventLog;
  memory: NoticeMemory;
  /** The newest number the user has seen in the list, `-1` when none. */
  seenThrough: number;
  /** The windows waiting for the user, which are only read out: their rows and bands show them. */
  calls: WindowCallState;
  prefs: NotificationPreferences;
  openModalCount: number;
  lane: LaneState;
  /** How many cards fit on the lane, `null` until it has been measured. */
  capacity: LaneCapacity | null;
  /** Display names by window id, for the window calls' sentences. */
  windowNames: ReadonlyMap<string, DisplayLine>;
}

/** What the shell draws and keeps. */
export interface NoticeFeedOutput {
  memory: NoticeMemory;
  /** Blocking notices, in the order they were built. */
  strip: Notice[];
  /** The list: blocking notices first, then the rest newest first. */
  center: Notice[];
  /** Notices newer than `seenThrough`, blocking ones left out. */
  unseen: number;
  lane: {
    /** The cards that fit, in the order they came. */
    visible: LaneItem[];
    /** Notices on the lane that did not fit, whether or not they have been seen. */
    moreNotices: number;
    state: LaneState;
  };
  /** What this run newly reads out, `null` for nothing. */
  announce: { polite: UiText | null; assertive: UiText | null };
}

const CALL_CATEGORIES: Readonly<Record<WindowCallStatus, NoticeCategory>> = {
  waiting_approval: 'needs-approval',
  waiting_answer: 'needs-approval',
  waiting_input: 'needs-input',
};

/** How many of the windows that start waiting at once are read out by name; the rest are counted. */
const CALLS_READ_BY_NAME = 3;

const TONE_WEIGHT: Readonly<Record<Tone, number>> = { info: 0, warning: 1, error: 2 };

/** The memory a shell starts with. */
export function emptyNoticeMemory(): NoticeMemory {
  return { nextSeq: 0, stateSeqs: new Map(), handledThrough: -1 };
}

/** The lane a shell starts with: empty. */
export function emptyLaneState(): LaneState {
  return { lane: [], readCalls: new Map(), nextMark: 0 };
}

/**
 * Takes one notice card off the lane, closed, timed out or pressed; the list
 * keeps its notices.
 * @param state the lane the last run returned
 * @param id the card's id
 */
export function dismissLaneNotice(state: LaneState, id: string): LaneState {
  return { ...state, lane: state.lane.filter((entry) => entry.id !== id) };
}

interface Entry {
  notice: Notice;
  category: NoticeCategory | null;
  /** `false` when something else on screen already shows it. */
  poppable: boolean;
  parts: TitleParts | null;
}

function identity(draft: NoticeDraft): string {
  // The facts are part of it: two requests that expire alike in count are not the same notice.
  return JSON.stringify([draft.key, draft.title, draft.detail, draft.approvalFacts ?? null]);
}

function numberNotices(
  drafts: readonly NoticeDraft[],
  log: EventLog,
  memory: NoticeMemory
): { entries: Entry[]; memory: NoticeMemory } {
  let nextSeq = memory.nextSeq;
  const stateSeqs = new Map<string, number>();
  const entries: Entry[] = [];
  for (const draft of drafts) {
    const id = identity(draft);
    // The same fact built twice is one notice.
    if (stateSeqs.has(id)) {
      continue;
    }
    const seq = memory.stateSeqs.get(id) ?? nextSeq++;
    stateSeqs.set(id, seq);
    const { key, blocking, tone, dismissible, title, detail, action } = draft;
    const approvalFacts = draft.approvalFacts ?? null;
    entries.push({
      notice: {
        source: 'state',
        key,
        seq,
        blocking,
        tone,
        dismissible,
        title,
        detail,
        action,
        approvalFacts,
        at: null,
      },
      category: classifyNotice(key, {}).category,
      poppable: true,
      parts: null,
    });
  }
  for (const event of log) {
    const { blocking, dismissible, category } = classifyNotice(event.key, {});
    entries.push({
      notice: {
        source: 'event',
        key: event.key,
        seq: event.seq,
        blocking,
        tone: event.tone,
        dismissible,
        title: event.text,
        detail: null,
        action: null,
        approvalFacts: null,
        at: event.at,
      },
      category,
      poppable: event.toast,
      parts: event.parts,
    });
  }
  return { entries, memory: { ...memory, nextSeq, stateSeqs } };
}

function heavier(a: Tone, b: Tone): Tone {
  return TONE_WEIGHT[b] > TONE_WEIGHT[a] ? b : a;
}

/** How the strip and an event shown elsewhere are read: actions only when there are some. */
function spoken(notice: Pick<Notice, 'title' | 'action'>): readonly NoticeText[] {
  return notice.action === null ? [notice.title] : [notice.title, banners.actionsAvailable];
}

/** How a card on the lane, or a waiting window, is read: each can be acted on. */
function spokenAsCard(title: NoticeText): readonly NoticeText[] {
  return [title, banners.actionsAvailable];
}

// A call can arrive before the window list names its window; the id is then shown as a name is.
function nameOf(names: ReadonlyMap<string, DisplayLine>, windowId: string): DisplayLine {
  return names.get(windowId) ?? sanitizeForDisplay(windowId);
}

/** The lane items that show: all of them while they fit, else as many as fit beside the count, the first to come first. */
function pickShown(
  lane: readonly LaneEntry[],
  capacity: LaneCapacity | null
): readonly LaneEntry[] {
  if (capacity === null) {
    return [];
  }
  return lane.length <= capacity.all ? lane : lane.slice(0, capacity.withMore);
}

/**
 * Decides one run of the notices: what the strip, the list and the lane show,
 * the unseen count, and what is newly read out.
 * @param input the notices, the user's choices, and what the last run returned
 */
export function noticeFeed(input: NoticeFeedInput): NoticeFeedOutput {
  const numbered = numberNotices(input.drafts, input.log, input.memory);
  const entries = numbered.entries;
  const bySeq = new Map(entries.map((entry) => [entry.notice.seq, entry]));
  const blocking = entries.filter((entry) => entry.notice.blocking).map((entry) => entry.notice);
  const others = entries
    .filter((entry) => !entry.notice.blocking)
    .map((entry) => entry.notice)
    .sort((a, b) => b.seq - a.seq);
  const listed = (seq: number): boolean => bySeq.get(seq)?.notice.blocking === false;
  const switchedOn = (category: NoticeCategory | null): boolean =>
    category === null || input.prefs.inApp[category];

  // A modal makes everything behind it inert, so nothing new joins the lane or is read until it closes.
  const held = input.openModalCount > 0;
  const polite: NoticeText[] = [];
  const assertive: NoticeText[] = [];
  let nextMark = input.lane.nextMark;

  const lane: LaneEntry[] = input.lane.lane.flatMap((entry): LaneEntry[] => {
    const seqs = entry.seqs.filter(listed);
    const category = bySeq.get(seqs[0] ?? -1)?.category ?? null;
    return seqs.length > 0 && switchedOn(category) ? [{ ...entry, seqs }] : [];
  });

  /** The notices that joined the lane this run, with the lane item each went into. */
  const arrived: { notice: Notice; key: string }[] = [];
  /** Puts a notice on the lane, folding an event into its kind's item wherever that is. */
  const join = (notice: Notice): void => {
    const at =
      notice.source === 'event'
        ? lane.findIndex((entry) => {
            const first = bySeq.get(entry.seqs[0] ?? -1)?.notice;
            return first?.source === 'event' && first.key === notice.key;
          })
        : -1;
    const fold = lane[at];
    if (fold !== undefined) {
      lane[at] = {
        ...fold,
        seqs: [...fold.seqs, notice.seq],
        tone: heavier(fold.tone, notice.tone),
        restart: nextMark++,
      };
      arrived.push({ notice, key: fold.id });
      return;
    }
    const id = `notice-${notice.seq}`;
    lane.push({ id, seqs: [notice.seq], tone: notice.tone, restart: nextMark++ });
    arrived.push({ notice, key: id });
  };

  let handledThrough = input.memory.handledThrough;
  if (!held) {
    const arrivals = entries
      .filter((entry) => entry.notice.seq > handledThrough)
      .sort((a, b) => a.notice.seq - b.notice.seq);
    for (const entry of arrivals) {
      const { notice } = entry;
      if (notice.blocking) {
        (notice.tone === 'info' ? polite : assertive).push(...spoken(notice));
      } else if (!entry.poppable) {
        // Shown where it happened already, so it is read out whatever the settings say.
        polite.push(...spoken(notice));
      } else if (switchedOn(entry.category)) {
        join(notice);
      }
    }
    handledThrough = numbered.memory.nextSeq - 1;
  }

  const shown = pickShown(lane, input.capacity);
  const shownIds = new Set(shown.map((entry) => entry.id));
  // Before the lane is measured nothing shows, so what arrives is read as the card it will be.
  const readAsCard = (key: string): boolean => input.capacity === null || shownIds.has(key);

  // Read once on arrival, whether or not it shows; what does not show is only counted.
  let unreadNotices = 0;
  for (const { notice, key } of arrived) {
    if (readAsCard(key)) {
      polite.push(...spokenAsCard(notice.title));
    } else {
      unreadNotices++;
    }
  }
  const standing = new Set(input.calls.calls.map((call) => call.windowId));
  const readCalls = new Map([...input.lane.readCalls].filter(([id]) => standing.has(id)));
  if (!held) {
    const newCalls = input.calls.calls.filter(
      (call) =>
        switchedOn(CALL_CATEGORIES[call.status]) &&
        readCalls.get(call.windowId) !== call.sentenceRev
    );
    for (const [index, call] of newCalls.entries()) {
      readCalls.set(call.windowId, call.sentenceRev);
      if (index < CALLS_READ_BY_NAME) {
        const name = nameOf(input.windowNames, call.windowId);
        polite.push(...spokenAsCard(describeWindowCall(name, call.status)));
      }
    }
    if (newCalls.length > CALLS_READ_BY_NAME) {
      polite.push(banners.waitingForYouMoreAnnouncement(newCalls.length - CALLS_READ_BY_NAME));
    }
  }
  if (unreadNotices > 0) {
    polite.push(banners.notificationsMoreAnnouncement(unreadNotices));
  }

  const visible = shown.flatMap((entry): LaneItem[] => {
    const latest = bySeq.get(entry.seqs[entry.seqs.length - 1] ?? -1);
    if (latest === undefined) {
      return [];
    }
    const folded = entry.seqs.length - 1;
    return [
      {
        id: entry.id,
        action: latest.notice.action,
        titleSeq: latest.notice.seq,
        detail: latest.notice.detail,
        title:
          folded > 0 ? describeNoticeAndMore(latest.notice.title, folded) : latest.notice.title,
        sentence: latest.notice.title,
        parts: latest.parts,
        folded,
        tone: entry.tone,
        timed: entry.tone === 'info',
        restart: entry.restart,
      },
    ];
  });

  return {
    memory: { ...numbered.memory, handledThrough },
    strip: blocking,
    center: [...blocking, ...others],
    unseen: others.filter((notice) => notice.seq > input.seenThrough).length,
    lane: {
      visible,
      moreNotices: input.capacity === null ? 0 : lane.length - shown.length,
      state: { lane, readCalls, nextMark },
    },
    announce: {
      polite: polite.length > 0 ? describeAnnouncement(polite) : null,
      assertive: assertive.length > 0 ? describeAnnouncement(assertive) : null,
    },
  };
}
