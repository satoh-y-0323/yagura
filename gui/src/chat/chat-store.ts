/**
 * The Chat drawer's read model: folding one `read_chat` page into what the
 * panel already holds, and deciding from a `chat_changed` push whether
 * another read is needed.
 *
 * Pure, so the merge order and the cursor arithmetic are settled in one place
 * rather than inside a component.
 */

import {
  formatPathForDisplay,
  sanitizeForDisplay,
  type DisplayLine,
} from '../display/untrusted-text';
import {
  MAIN_CHAT_ROOM_ID,
  type ChatChanged,
  type ChatDeliveryInfo,
  type ChatHalt,
  type ChatMessage,
  type ChatMessages,
  type ChatParticipant,
  type ChatRoomInfo,
} from '../ipc/session-boundary';
import type { ShownStatus } from '../shown-status';
import { chatBodyPreview, formatChatBlocks, type ChatBlock } from './message-format';
import { placeMessages, sharedNames, type MessagePlace } from './message-groups';

/** The most messages the panel holds for one room; older ones are dropped first. */
export const CHAT_HELD_MAX = 5_000;

/** What the panel holds about one room. */
export interface ChatRoomState {
  /** The room these messages belong to. */
  roomId: string;
  /** The messages held, ascending by `seq`. */
  messages: ChatMessage[];
  /** Whether messages right before the oldest held were left out, too many to read them all. */
  skipsEarlier: boolean;
  /** The cursor to pass as `after_seq` on the next read. */
  nextAfterSeq: number;
  /** The room's halt, `null` while it is not halted. */
  halted: ChatHalt | null;
  /** Whether the room needs the user's attention. */
  needsUser: boolean;
  /** The room's participants as of the last page read. */
  roster: ChatParticipant[];
}

/**
 * The state of a room nothing has been read from yet.
 *
 * @param roomId the room the panel is showing
 */
export function emptyChatRoom(roomId: string): ChatRoomState {
  return {
    roomId,
    messages: [],
    skipsEarlier: false,
    nextAfterSeq: 0,
    halted: null,
    needsUser: false,
    roster: [],
  };
}

/**
 * Folds one page into `state` and returns the result; `state` is left as it
 * was.
 *
 * A page for another room replaces what was held, so two rooms never mix. A
 * page for the same room is merged by `seq` with the page winning, since a
 * re-read is how a delivery state moves on, and the cursor only ever moves
 * forward. Within the held room, a re-read message equal in content to the
 * held one keeps the held object and a page that changes nothing keeps the
 * held array, so the rows drawn from them are not drawn again. Only the
 * newest `heldMax` messages are kept. Where messages were left out before the
 * oldest held, a page brings none from before them, so that what is held has
 * no gap.
 *
 * @param state what the panel holds now
 * @param page the page the daemon answered with
 * @param heldMax the most messages to keep, the oldest dropped first
 */
export function mergeChatMessages(
  state: ChatRoomState,
  page: ChatMessages,
  heldMax: number = CHAT_HELD_MAX
): ChatRoomState {
  const sameRoom = page.room_id === state.roomId;
  return {
    roomId: page.room_id,
    messages: sameRoom
      ? mergeIntoHeld(state.messages, withoutSkipped(state, page.messages), heldMax)
      : keepNewest(ascendingBySeq(collapseBySeq(new Map(), page.messages)), heldMax),
    skipsEarlier: sameRoom && state.skipsEarlier,
    nextAfterSeq: sameRoom
      ? Math.max(state.nextAfterSeq, page.next_after_seq)
      : page.next_after_seq,
    halted: page.halted,
    needsUser: page.needs_user,
    roster: page.roster,
  };
}

/** Those of `incoming` that join on to what is held; see {@link ChatRoomState.skipsEarlier}. */
function withoutSkipped(
  { skipsEarlier, messages }: ChatRoomState,
  incoming: readonly ChatMessage[]
): readonly ChatMessage[] {
  const oldest = messages[0]?.seq;
  return !skipsEarlier || oldest === undefined
    ? incoming
    : incoming.filter((message) => message.seq >= oldest);
}

/**
 * Folds the newest page of a room into `state`. A page that starts after a gap
 * takes the place of what is held, and the state says that messages were left out.
 */
function takeNewestPage(state: ChatRoomState, page: ChatMessages): ChatRoomState {
  const first = page.messages[0]?.seq;
  if (first === undefined || first <= state.nextAfterSeq + 1) {
    return mergeChatMessages(state, page);
  }
  return { ...mergeChatMessages({ ...state, messages: [] }, page), skipsEarlier: true };
}

/** Merges a page of the held room into `held`, returning `held` itself when nothing changes. */
function mergeIntoHeld(
  held: ChatMessage[],
  incoming: readonly ChatMessage[],
  heldMax: number
): ChatMessage[] {
  const heldLast = held[held.length - 1];
  const incomingFirst = incoming[0];
  if (
    heldLast !== undefined &&
    incomingFirst !== undefined &&
    incomingFirst.seq > heldLast.seq &&
    isStrictlyAscending(incoming)
  ) {
    return keepNewest([...held, ...incoming], heldMax);
  }
  if (incoming.length === 0) {
    return keepNewest(held, heldMax);
  }
  const heldBySeq = new Map(held.map((message) => [message.seq, message]));
  const merged = collapseBySeq(new Map(heldBySeq), incoming, heldBySeq);
  const unchanged =
    merged.size === held.length && held.every((message) => merged.get(message.seq) === message);
  return keepNewest(unchanged ? held : ascendingBySeq(merged), heldMax);
}

/**
 * Sets each of `incoming` into `bySeq` by seq, the last one winning; one
 * equal in content to the message `held` has for its seq gives way to it.
 */
function collapseBySeq(
  bySeq: Map<number, ChatMessage>,
  incoming: readonly ChatMessage[],
  held: ReadonlyMap<number, ChatMessage> = new Map()
): Map<number, ChatMessage> {
  for (const message of incoming) {
    const kept = held.get(message.seq);
    bySeq.set(message.seq, kept !== undefined && sameContent(kept, message) ? kept : message);
  }
  return bySeq;
}

function ascendingBySeq(bySeq: ReadonlyMap<number, ChatMessage>): ChatMessage[] {
  return [...bySeq.values()].sort((left, right) => left.seq - right.seq);
}

/** The newest `heldMax` of `ascending`; `ascending` itself while it is short enough. */
function keepNewest(ascending: ChatMessage[], heldMax: number): ChatMessage[] {
  return ascending.length > heldMax ? ascending.slice(ascending.length - heldMax) : ascending;
}

function isStrictlyAscending(messages: readonly ChatMessage[]): boolean {
  let previous = Number.NEGATIVE_INFINITY;
  for (const message of messages) {
    if (message.seq <= previous) {
      return false;
    }
    previous = message.seq;
  }
  return true;
}

/**
 * Whether two values are equal field by field over the fields of both. A
 * field one side leaves off reads as `undefined`, as an optional field does.
 */
function sameContent(left: unknown, right: unknown): boolean {
  if (Object.is(left, right)) {
    return true;
  }
  if (typeof left !== 'object' || typeof right !== 'object' || left === null || right === null) {
    return false;
  }
  if (Array.isArray(left) !== Array.isArray(right)) {
    return false;
  }
  if (Array.isArray(left) && Array.isArray(right) && left.length !== right.length) {
    return false;
  }
  const leftFields = left as Record<string, unknown>;
  const rightFields = right as Record<string, unknown>;
  const keys = new Set([...Object.keys(leftFields), ...Object.keys(rightFields)]);
  return [...keys].every((key) => sameContent(leftFields[key], rightFields[key]));
}

/**
 * Names windows as `state` knows them: by the roster's name, by the most
 * recent held message's while the roster no longer carries the window, and
 * by the id itself while neither names it.
 *
 * A delivery carries only a window id, so a destination that has since
 * closed has left the roster and can only be named from what it said while
 * it was there. The names are gathered once, so naming every delivery does
 * not walk the held messages again.
 *
 * @param state what the panel holds now
 */
export function chatDisplayNames(state: ChatRoomState): (windowId: string) => DisplayLine {
  const names = new Map<string, DisplayLine>();
  for (const message of state.messages) {
    if (message.from_window_id !== null) {
      names.set(message.from_window_id, message.displayFromName);
    }
  }
  for (const participant of state.roster) {
    names.set(participant.window_id, participant.displayName);
  }
  return (windowId) => names.get(windowId) ?? sanitizeForDisplay(windowId);
}

/** One delivery of a message, with the name of the window it was addressed to. */
export interface ChatDeliveryView {
  /** The delivery as the daemon reported it. */
  readonly delivery: ChatDeliveryInfo;
  /** The addressed window's name. */
  readonly target: DisplayLine;
  /** Its id where the name alone does not tell it from another sender. */
  readonly targetId: DisplayLine | null;
}

/** Everything one message row draws, so the row reads nothing else. */
export interface ChatRowView extends MessagePlace {
  /** The message the row draws. */
  readonly message: ChatMessage;
  /**
   * The sending window's status, only on the first row of that sender's latest
   * group, where its name is; `undefined` on every other row and for a sender
   * that is not a known window.
   */
  readonly status: ShownStatus | undefined;
  /** The sending window's id, `null` for a sender that is no window. */
  readonly senderId: DisplayLine | null;
  /** Whether the sending window's name alone does not tell it from another sender. */
  readonly isNameShared: boolean;
  /** The body in the parts it is drawn in. */
  readonly blocks: readonly ChatBlock[];
  /** The parts of its start, for a body too long to be shown whole at first; else `null`. */
  readonly preview: readonly ChatBlock[] | null;
  /** The message's deliveries, in order, each with its window's name. */
  readonly deliveries: readonly ChatDeliveryView[];
}

/**
 * Makes the row views of one message list. Each call returns a view per held
 * message, and for a row that draws what it drew the same view object as the
 * call before, so a keyed list draws again only the rows that changed.
 *
 * Only the views of the messages passed last are kept, and none across a
 * change of room.
 *
 * @param ownNames the names the drawer gives to senders that are no window; a
 * window called like one of them is told apart by its id
 */
export function createChatRowViews(
  ownNames: readonly string[] = []
): (state: ChatRoomState, statuses: ReadonlyMap<string, ShownStatus>) => readonly ChatRowView[] {
  let roomId: string | null = null;
  let bySeq = new Map<number, ChatRowView>();
  return (state, statuses) => {
    const previous = state.roomId === roomId ? bySeq : new Map<number, ChatRowView>();
    const nameOf = chatDisplayNames(state);
    const isShared = sharedNames(state.messages, state.roster, ownNames);
    const idIfShared = (name: DisplayLine, windowId: string): DisplayLine | null =>
      isShared(name) ? sanitizeForDisplay(windowId) : null;
    const targetOf = (windowId: string): DeliveryTarget => {
      const target = nameOf(windowId);
      return { target, targetId: idIfShared(target, windowId) };
    };
    const next = new Map<number, ChatRowView>();
    const views = placeMessages(state.messages).map(({ message, place, isLatestOfSender }) => {
      const windowId = message.from_window_id;
      // Only one row carries the sender's status, so one change renews one row.
      const status = isLatestOfSender && windowId !== null ? statuses.get(windowId) : undefined;
      const senderId = windowId === null ? null : sanitizeForDisplay(windowId);
      const isNameShared = windowId !== null && isShared(message.displayFromName);
      const view = rowView(
        { message, ...place, status, senderId, isNameShared },
        targetOf,
        previous.get(message.seq)
      );
      next.set(message.seq, view);
      return view;
    });
    roomId = state.roomId;
    bySeq = next;
    return views;
  };
}

/** The seqs a row chunk spans by default. */
export const CHAT_ROW_CHUNK = 100;

/** The rows whose seqs share one `floor(seq / size)`, drawn as one block. */
export interface ChatRowChunk {
  /** `floor(seq / size)` of every row in the chunk. */
  readonly key: number;
  /** The chunk's rows, ascending by seq. */
  readonly views: readonly ChatRowView[];
}

/**
 * Makes the row chunks of one message list. Each call groups the views it is
 * given, ascending by seq, by `floor(seq / size)`, and returns the chunk
 * object of the call before for a key whose views are the same objects in the
 * same order, so a keyed list draws again only the chunks that changed.
 *
 * Only the chunks of the views passed last are kept.
 *
 * @param size the seqs one chunk spans; a positive integer
 */
export function createChatRowChunks(
  size: number = CHAT_ROW_CHUNK
): (views: readonly ChatRowView[]) => readonly ChatRowChunk[] {
  let byKey = new Map<number, ChatRowChunk>();
  return (views) => {
    const groups: { key: number; views: ChatRowView[] }[] = [];
    for (const view of views) {
      const key = Math.floor(view.message.seq / size);
      const last = groups[groups.length - 1];
      if (last !== undefined && last.key === key) {
        last.views.push(view);
      } else {
        groups.push({ key, views: [view] });
      }
    }
    const next = new Map<number, ChatRowChunk>();
    const chunks = groups.map(({ key, views: grouped }) => {
      const chunk = rowChunk(key, grouped, byKey.get(key));
      next.set(key, chunk);
      return chunk;
    });
    byKey = next;
    return chunks;
  };
}

/** The chunk of `views`, `before` itself while it holds the same views. */
function rowChunk(
  key: number,
  views: readonly ChatRowView[],
  before: ChatRowChunk | undefined
): ChatRowChunk {
  if (
    before !== undefined &&
    before.views.length === views.length &&
    before.views.every((view, index) => view === views[index])
  ) {
    return before;
  }
  return { key, views };
}

type DeliveryTarget = Omit<ChatDeliveryView, 'delivery'>;

/** The view of `row`, `before` itself while nothing it draws has changed. */
function rowView(
  row: Omit<ChatRowView, 'blocks' | 'preview' | 'deliveries'>,
  targetOf: (windowId: string) => DeliveryTarget,
  before: ChatRowView | undefined
): ChatRowView {
  const { message } = row;
  const deliveries = message.deliveries.map((delivery) => ({
    delivery,
    ...targetOf(delivery.window_id),
  }));
  if (
    before !== undefined &&
    before.message === message &&
    before.status === row.status &&
    before.senderId === row.senderId &&
    before.isNameShared === row.isNameShared &&
    before.startsGroup === row.startsGroup &&
    before.endsGroup === row.endsGroup &&
    before.toUser === row.toUser &&
    before.deliveries.every(
      ({ target, targetId }, index) =>
        target === deliveries[index]?.target && targetId === deliveries[index].targetId
    )
  ) {
    return before;
  }
  // The body is a string, so an equal body is cut into equal parts.
  if (before !== undefined && before.message.body === message.body) {
    const { blocks, preview } = before;
    return { ...row, blocks, preview, deliveries };
  }
  const start = chatBodyPreview(message.body);
  return {
    ...row,
    blocks: formatChatBlocks(message.body),
    preview: start === null ? null : formatChatBlocks(start),
    deliveries,
  };
}

/**
 * The name to show for a room: its listed display name, or its id, written
 * out like a room name, while the list does not name it.
 *
 * @param room the room's row, `undefined` when the list does not carry it
 * @param roomId the room to name
 */
export function roomDisplayName(room: ChatRoomInfo | undefined, roomId: string): DisplayLine {
  return room?.displayName ?? formatPathForDisplay(roomId);
}

/** A room the list has named, which the room rail draws and its menu acts on. */
export type NamedChatRoom = ChatRoomInfo & {
  displayName: NonNullable<ChatRoomInfo['displayName']>;
};

/**
 * The rooms of `rooms` the list has named with something to draw, in order.
 * Narrowed by value rather than by a type predicate, so the name stays the one the boundary made.
 *
 * @param rooms the room rows, in wire order
 */
export function namedRooms(rooms: readonly ChatRoomInfo[]): readonly NamedChatRoom[] {
  return rooms.flatMap((room) => {
    const { displayName } = room;
    return displayName === null || displayName === '' ? [] : [{ ...room, displayName }];
  });
}

/**
 * Where to re-read from after a `chat_changed` push, or `null` when the
 * push needs no read.
 *
 * A push naming a seq past the cursor extends the held range from the
 * cursor. A push naming a seq the panel still holds (at or behind the
 * cursor, at or after the oldest held row) re-reads that one row, so
 * `mergeChatMessages` replaces it in place -- this is how a delivery state
 * settling on an already-read message reaches the panel. A push older than
 * everything held cannot be re-read as a single row (the row is gone), but
 * still moves the attention flag when that flag differs from what the panel
 * holds, by reading from the cursor onward.
 *
 * @param state what the panel holds now
 * @param changed the push the daemon sent
 */
export function chatReloadAfterSeq(state: ChatRoomState, changed: ChatChanged): number | null {
  if (state.roomId === '' || changed.room_id !== state.roomId) {
    return null;
  }
  if (changed.seq > state.nextAfterSeq) {
    return state.nextAfterSeq;
  }
  const oldestHeldSeq = state.messages[0]?.seq ?? Number.POSITIVE_INFINITY;
  if (changed.seq >= oldestHeldSeq) {
    return changed.seq - 1;
  }
  if (changed.needs_user !== state.needsUser) {
    return state.nextAfterSeq;
  }
  return null;
}

/**
 * Keys `list_chat_rooms`'s rows by `room_id`. The wire's order (`main`
 * first, then the rest by recency, decided by the daemon) is preserved as
 * the map's insertion order, so a caller that reads `[...map.values()]`
 * gets that order back without re-sorting.
 *
 * A fresh call fully replaces what an earlier one produced: the panel holds
 * the returned map itself, and this function does not merge into it.
 *
 * @param rooms the rows the daemon answered with
 */
export function applyRoomsList(rooms: ChatRoomInfo[]): Map<string, ChatRoomInfo> {
  const next = new Map<string, ChatRoomInfo>();
  for (const room of rooms) {
    next.set(room.room_id, room);
  }
  return next;
}

/**
 * Whether any room in `rooms` currently needs the user's attention -- the
 * value the sidebar's aggregate chat badge is driven from.
 *
 * @param rooms the room map held now
 */
export function anyNeedsUser(rooms: Map<string, ChatRoomInfo>): boolean {
  for (const room of rooms.values()) {
    if (room.needs_user) {
      return true;
    }
  }
  return false;
}

/**
 * Folds one `chat_changed` push into `rooms` while the panel is closed: a
 * badge-only update, since no page is read here.
 *
 * A room `rooms` already lists keeps every field but `needs_user`, which
 * takes the push's value. A room `rooms` has never listed gets a minimal
 * placeholder row -- no display name, so the room rail does not draw it until
 * a full `list_chat_rooms` read names it -- with no `halted` key at all, since
 * the push carries nothing to set it from.
 *
 * @param rooms the room map held now
 * @param changed the push the daemon sent
 */
export function applyChatChangedToRooms(
  rooms: Map<string, ChatRoomInfo>,
  changed: ChatChanged
): Map<string, ChatRoomInfo> {
  const next = new Map(rooms);
  const existing = next.get(changed.room_id);
  if (existing !== undefined) {
    next.set(changed.room_id, { ...existing, needs_user: changed.needs_user });
  } else {
    next.set(changed.room_id, {
      room_id: changed.room_id,
      name: '',
      displayName: null,
      participant_count: 0,
      needs_user: changed.needs_user,
      last_at_ms: null,
    });
  }
  return next;
}

/**
 * Everything the panel has read, room by room, with each room's generation.
 * A room moves to a new generation when its history is cleared, so a read
 * sent before that can be told apart from one sent after.
 */
export interface ChatHistory {
  /** What each room's page reads have merged in. */
  states: Map<string, ChatRoomState>;
  /** Each room's generation; a room missing here is at generation 0. */
  generations: Map<string, number>;
}

/**
 * The generation `roomId` is at now; pass it to {@link foldChatRead} with
 * what was read under it.
 *
 * @param generations the generations held now
 * @param roomId the room about to be read
 */
export function chatRoomGeneration(
  generations: ReadonlyMap<string, number>,
  roomId: string
): number {
  return generations.get(roomId) ?? 0;
}

/**
 * Drops what the panel holds for a room whose history was cleared or which
 * was deleted, and moves the room to a new generation. `history` is left as
 * it was.
 *
 * @param history what the panel holds now
 * @param roomId the room the daemon cleared
 */
export function applyChatHistoryCleared(history: ChatHistory, roomId: string): ChatHistory {
  const states = new Map(history.states);
  states.delete(roomId);
  const generations = new Map(history.generations);
  generations.set(roomId, chatRoomGeneration(history.generations, roomId) + 1);
  return { states, generations };
}

/** What one read of a room brought; see `readToLatest`. */
export interface ChatRead {
  /** The messages that follow those held, read page by page, as one page; `null` for none. */
  readonly next: ChatMessages | null;
  /** The room's newest page, read without a cursor; `null` where it was not needed. */
  readonly newest: ChatMessages | null;
}

/**
 * Folds what was read for `roomId` into the held rooms and returns them. A
 * read under an older generation predates a clear, so it would bring
 * cleared messages back; it is dropped and the rooms are returned unchanged.
 *
 * @param history what the panel holds now, not when the read was sent
 * @param roomId the room the read was sent for
 * @param issuedGeneration the room's generation when the read was sent
 * @param read what the read brought
 */
export function foldChatRead(
  history: ChatHistory,
  roomId: string,
  issuedGeneration: number,
  { next, newest }: ChatRead
): Map<string, ChatRoomState> {
  const states = new Map(history.states);
  if (issuedGeneration !== chatRoomGeneration(history.generations, roomId)) {
    return states;
  }
  let state = states.get(roomId);
  if (next !== null) {
    state = mergeChatMessages(state ?? emptyChatRoom(roomId), next);
  }
  if (newest !== null) {
    state =
      state === undefined
        ? mergeChatMessages(emptyChatRoom(roomId), newest)
        : takeNewestPage(state, newest);
  }
  if (state !== undefined) {
    states.set(roomId, state);
  }
  return states;
}

/**
 * The room to show once the room list was read again after a removal: the
 * shown room while it is still listed, `main` once it is not, and no room
 * while none was shown.
 *
 * @param currentRoomId the room shown now, `''` for none
 * @param rooms the room list just read
 */
export function roomAfterRemoval(
  currentRoomId: string,
  rooms: ReadonlyMap<string, ChatRoomInfo>
): string {
  if (currentRoomId === '' || rooms.has(currentRoomId)) {
    return currentRoomId;
  }
  return MAIN_CHAT_ROOM_ID;
}
