/**
 * Reading a chat room up to its newest message, however many arrived since it
 * was last read.
 */

import type { ChatMessages } from '../ipc/session-boundary';
import type { ChatRead } from './chat-store';

/** The most messages the first read asks for: mostly there are only a few. */
export const FIRST_PAGE = 50;

/** The most messages each further read asks for; the daemon gives no more at once. */
export const NEXT_PAGE = 200;

/**
 * How many further pages are read one after the other. When more has arrived, the
 * newest page is read instead, so that neither the reading nor the drawing gets long.
 */
export const NEXT_PAGES_MAX = 3;

/** Reads one page after a sequence number; left out, the newest page. */
type ReadPage = (afterSeq: number | undefined, limit: number) => Promise<ChatMessages>;

/** Where to read on from. */
export interface ReadFrom {
  /** Messages after this one are read. */
  readonly afterSeq: number;
  /** The newest message held; `afterSeq` is before it to read messages held again. */
  readonly heldTo: number;
}

/**
 * Reads the messages after `from` until there are none left, or the newest page when
 * nothing is held or too many arrived. The pages come back together, to be folded in at once.
 *
 * @param readPage reads one page of the room
 * @param from where to read on from, `null` when nothing of the room is held
 * @param stands whether the read is still wanted; asked after every page
 * @returns what was read, with the failure that ended the read early if one did,
 * or `null` once it is not wanted any more
 */
export async function readToLatest(
  readPage: ReadPage,
  from: ReadFrom | null,
  stands: () => boolean
): Promise<(ChatRead & { readonly failure: { readonly error: unknown } | null }) | null> {
  const pages: ChatMessages[] = [];
  let newest: ChatMessages | null = null;
  let failure: { error: unknown } | null = null;
  try {
    let afterSeq = from?.afterSeq;
    while (afterSeq !== undefined && pages.length <= NEXT_PAGES_MAX) {
      const limit = pages.length === 0 ? FIRST_PAGE : NEXT_PAGE;
      const page = await readPage(afterSeq, limit);
      if (!stands()) {
        return null;
      }
      pages.push(page);
      const isLast =
        page.messages.length < limit ||
        page.next_after_seq <= afterSeq ||
        // The rest of it is held.
        page.next_after_seq < (from?.heldTo ?? 0);
      afterSeq = isLast ? undefined : page.next_after_seq;
    }
    if (from === null || afterSeq !== undefined) {
      newest = await readPage(undefined, from === null ? FIRST_PAGE : NEXT_PAGE);
    }
  } catch (error) {
    failure = { error };
  }
  return stands() ? { next: joinPages(pages), newest, failure } : null;
}

/** Pages read one after the other as one: every message, and the room as the last of them tells it. */
function joinPages(pages: readonly ChatMessages[]): ChatMessages | null {
  const last = pages[pages.length - 1];
  return last === undefined
    ? null
    : { ...last, messages: pages.flatMap(({ messages }) => messages) };
}
