/**
 * Which room the Chat drawer opens on when a room needs the user.
 */

import type { ChatMessages, ChatRoomInfo } from '../ipc/session-boundary';

/** How `ChatMessage.mentions` names the user. */
const USER_MENTION = 'user';

/**
 * The room holding the newest message addressed to the user, among the rooms
 * that need the user; `null` when none does.
 *
 * Only a choice between several rooms reads their pages. A room's `last_at_ms`
 * cannot settle it, since posts not addressed to the user move it too. A room
 * whose page fails to read or shows no such message comes after those that
 * show one, and equals keep the order of `rooms`.
 *
 * @param rooms the room list, in wire order
 * @param readNewestPage reads a room's most recent page
 */
export async function roomNeedingUser(
  rooms: Iterable<ChatRoomInfo>,
  readNewestPage: (roomId: string) => Promise<ChatMessages>
): Promise<string | null> {
  const needing = [...rooms].filter((room) => room.needs_user).map((room) => room.room_id);
  if (needing.length < 2) {
    return needing[0] ?? null;
  }
  const pages = await Promise.allSettled(needing.map((roomId) => readNewestPage(roomId)));
  const calledAt = pages.map((page) =>
    page.status === 'fulfilled' ? lastCallAtMs(page.value) : Number.NEGATIVE_INFINITY
  );
  return needing[calledAt.indexOf(Math.max(...calledAt))] ?? null;
}

/** When someone else last addressed the user on `page`, `-Infinity` when no one did. */
function lastCallAtMs(page: ChatMessages): number {
  return page.messages
    .filter((message) => message.from_kind !== 'user' && message.mentions.includes(USER_MENTION))
    .reduce((latest, message) => Math.max(latest, message.at_ms), Number.NEGATIVE_INFINITY);
}
