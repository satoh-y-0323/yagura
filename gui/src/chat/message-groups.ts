/**
 * Where a chat message stands among the others: which messages one sender wrote
 * in a row, whether one waits for the user's answer, and whether its sender's
 * name tells who it is. Pure.
 */

import type { ChatMessage, ChatParticipant } from '../ipc/session-boundary';

/** The longest pause between two messages of a group, in milliseconds. */
export const GROUP_PAUSE_MS = 5 * 60 * 1000;

/** How `ChatMessage.mentions` names the user. */
const USER_MENTION = 'user';

/** A message's place among the messages around it. */
export interface MessagePlace {
  /** Whether it is the first of a group, which says the sender's name. */
  readonly startsGroup: boolean;
  /** Whether it is the last of a group. */
  readonly endsGroup: boolean;
  /**
   * `asks` while it is addressed to the user, who has not written in the room
   * since; `asked` once the user has; `null` when it is not addressed to the user.
   */
  readonly toUser: 'asks' | 'asked' | null;
}

/**
 * Whether someone else addressed `message` to the user. The daemon decides whom a
 * message is for, so its text is not read.
 */
export function isToUser(message: Pick<ChatMessage, 'from_kind' | 'mentions'>): boolean {
  return message.from_kind !== 'user' && message.mentions.includes(USER_MENTION);
}

/** Whether `next`, the message right after `message`, goes on with its group. */
function goesOn(message: ChatMessage, next: ChatMessage): boolean {
  return (
    message.from_kind !== 'system' &&
    message.from_kind === next.from_kind &&
    message.from_window_id === next.from_window_id &&
    message.from_name === next.from_name &&
    message.broadcast === next.broadcast &&
    isToUser(message) === isToUser(next) &&
    Math.abs(next.at_ms - message.at_ms) <= GROUP_PAUSE_MS
  );
}

/** A message with its place; see {@link placeMessages}. */
export interface PlacedMessage {
  readonly message: ChatMessage;
  readonly place: MessagePlace;
  /** Whether it starts the latest group of the window that sent it. */
  readonly isLatestOfSender: boolean;
}

/**
 * Places every message of a room. Messages one sender wrote with no other between
 * them and no longer pause than {@link GROUP_PAUSE_MS} from one to the next are a
 * group, as long as they go to the same: to everyone, to the user, or to neither.
 * A notice of yagura itself stands alone.
 *
 * @param messages the messages, ascending by seq
 */
export function placeMessages(messages: readonly ChatMessage[]): readonly PlacedMessage[] {
  const answeredBy = messages.reduce(
    (latest, message) => (message.from_kind === 'user' ? Math.max(latest, message.seq) : latest),
    Number.NEGATIVE_INFINITY
  );
  const starts = messages.map((message, index) => {
    const before = messages[index - 1];
    return before === undefined || !goesOn(before, message);
  });
  const latestStart = new Map<string, number>();
  messages.forEach((message, index) => {
    if (starts[index] === true && message.from_window_id !== null) {
      latestStart.set(message.from_window_id, index);
    }
  });
  return messages.map((message, index) => ({
    message,
    place: {
      startsGroup: starts[index] === true,
      endsGroup: starts[index + 1] !== false,
      toUser: !isToUser(message) ? null : message.seq > answeredBy ? 'asks' : 'asked',
    },
    isLatestOfSender:
      message.from_window_id !== null && latestStart.get(message.from_window_id) === index,
  }));
}

/**
 * What two names a reader takes for the same have in common. Letter case, and `-`
 * for `_`, count for as little as they do where the daemon looks up a mention. The
 * empty braille pattern U+2800 looks like a space and counts as one.
 */
function nameKey(name: string): string {
  return name
    .normalize('NFKC')
    .replace(/[\s\u2800]+/gu, ' ')
    .trim()
    .toLowerCase()
    .replace(/-/g, '_');
}

/**
 * Tells whether a window's name is also that of another sender: another window
 * that wrote here or takes part, or a sender that is no window.
 *
 * @param messages the messages held
 * @param roster the room's participants
 * @param ownNames the names shown for the senders that are no window
 */
export function sharedNames(
  messages: readonly ChatMessage[],
  roster: readonly ChatParticipant[],
  ownNames: readonly string[]
): (name: string) => boolean {
  const own = new Set(ownNames.map(nameKey));
  const windowsOf = new Map<string, Set<string>>();
  const note = (name: string, windowId: string): void => {
    const key = nameKey(name);
    windowsOf.set(key, (windowsOf.get(key) ?? new Set()).add(windowId));
  };
  for (const message of messages) {
    if (message.from_window_id !== null) {
      note(message.displayFromName, message.from_window_id);
    }
  }
  for (const participant of roster) {
    note(participant.displayName, participant.window_id);
  }
  return (name) => own.has(nameKey(name)) || (windowsOf.get(nameKey(name))?.size ?? 0) > 1;
}
