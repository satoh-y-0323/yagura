/**
 * Whether the chat list follows new messages. The list follows while the user
 * is at its bottom, and stays put while they read back, counting what arrived
 * meanwhile. Pure: the drawer measures the list and scrolls it.
 */

/** Within this many CSS pixels of the bottom, the list counts as at the bottom. */
const BOTTOM_SLACK = 8;

/** A message as far as following is concerned. */
type Sequenced = { readonly seq: number };

/** What the list remembers between steps. */
export interface ChatFollow {
  /** Whether the user was at the bottom as of their last scroll. */
  readonly atBottom: boolean;
  /** The newest seq the user has seen; `-Infinity` before any. */
  readonly lastSeenSeq: number;
}

/** One step: what to remember, whether to show the latest message, and how many are unread. */
export interface FollowStep {
  readonly follow: ChatFollow;
  readonly scrollToLatest: boolean;
  readonly unread: number;
}

/** Whether the list's scroll position is at (or within a few pixels of) its bottom. */
export function isAtBottom(m: {
  scrollTop: number;
  clientHeight: number;
  scrollHeight: number;
}): boolean {
  return m.scrollHeight - m.clientHeight - m.scrollTop <= BOTTOM_SLACK;
}

function newestSeq(messages: readonly Sequenced[]): number {
  return messages.reduce((newest, message) => Math.max(newest, message.seq), -Infinity);
}

function seenAll(messages: readonly Sequenced[]): FollowStep {
  return {
    follow: { atBottom: true, lastSeenSeq: newestSeq(messages) },
    scrollToLatest: true,
    unread: 0,
  };
}

function unreadAfter(follow: ChatFollow, messages: readonly Sequenced[]): number {
  return messages.filter((message) => message.seq > follow.lastSeenSeq).length;
}

/** The list was opened, or switched to another room: it shows the latest with nothing unread. */
export function followShown(messages: readonly Sequenced[]): FollowStep {
  return seenAll(messages);
}

/**
 * `messages` (all the room holds now) arrived. Whether the user is at the
 * bottom is the one recorded at their last scroll: measured now, the new
 * messages would already have grown the list below them.
 */
export function followArrived(follow: ChatFollow, messages: readonly Sequenced[]): FollowStep {
  if (follow.atBottom) {
    return seenAll(messages);
  }
  return { follow, scrollToLatest: false, unread: unreadAfter(follow, messages) };
}

/** The user scrolled; at the bottom they have seen everything, above it the count stays. */
export function followScrolled(
  follow: ChatFollow,
  atBottom: boolean,
  messages: readonly Sequenced[]
): FollowStep {
  if (atBottom) {
    return { ...seenAll(messages), scrollToLatest: false };
  }
  const away: ChatFollow = { atBottom: false, lastSeenSeq: follow.lastSeenSeq };
  return { follow: away, scrollToLatest: false, unread: unreadAfter(away, messages) };
}
