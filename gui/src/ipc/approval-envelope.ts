/**
 * Reads what would be sent out of the text of an approval request: the one line of JSON a CLI is
 * handed (`compose_chat_envelope` and `compose_identified_envelope` in the daemon).
 *
 * The passages come from the very line that is sent, so they cannot tell anything else than it
 * does. A line that holds anything but what is known here is not read, and is shown as it is.
 */

/** What a passage is to the reader. */
export type ApprovalPassageKind =
  /** The windows a post is handed to, one per line; empty when it is handed to none. */
  | 'mentions'
  | 'message'
  | 'opens'
  | 'reference'
  /** The folder a relative reference starts from: the sender's, not that of what is opened. */
  | 'base'
  | 'note'
  | 'attachment';

export interface ApprovalPassage<Text> {
  kind: ApprovalPassageKind;
  text: Text;
}

const CHAT_PREFIX = '[yagura chat] ';
const HANDOFF_PREFIX = '[yagura handoff] ';

type Json = Readonly<Record<string, unknown>>;

/** Whether `value` is an object with no key but `keys`, of which it may lack some. */
function hasOnly(value: unknown, keys: readonly string[]): value is Json {
  return (
    typeof value === 'object' &&
    value !== null &&
    !Array.isArray(value) &&
    Object.keys(value).every((key) => keys.includes(key))
  );
}

/** Whether `value` is an object of texts with no key but `keys`. */
function hasOnlyTexts(
  value: unknown,
  keys: readonly string[]
): value is Readonly<Record<string, string>> {
  return hasOnly(value, keys) && Object.values(value).every((text) => typeof text === 'string');
}

/** The object of the envelope `line`; `null` if it has anything that none of `keys` names. */
function envelopeOf(line: string, prefix: string, keys: readonly string[]): Json | null {
  if (!line.startsWith(prefix)) {
    return null;
  }
  const json = line.slice(prefix.length);
  let read: unknown;
  try {
    read = JSON.parse(json);
  } catch {
    return null;
  }
  const isKnown =
    hasOnly(read, [...keys, 'id', 'from', 'reply']) &&
    (read.id === undefined || typeof read.id === 'string') &&
    (read.from === 'external' ||
      read.from === 'user' ||
      hasOnlyTexts(read.from, ['window_id', 'name', 'cwd'])) &&
    (read.reply === undefined || hasOnlyTexts(read.reply, ['tool', 'room_id', 'window_id'])) &&
    // A key that comes twice is read once: written again, the line is another one.
    JSON.stringify(read) === json;
  return isKnown ? (read as Json) : null;
}

/** Whether `value` is a list of names that can stand one per line. */
function isNames(value: unknown): value is readonly string[] {
  return (
    Array.isArray(value) &&
    value.every((name) => typeof name === 'string' && /^[^\r\n]+$/.test(name))
  );
}

function chatPassages(text: string, isToEveryone: boolean): ApprovalPassage<string>[] | null {
  const envelope = envelopeOf(text, CHAT_PREFIX, ['room_id', 'mentions', 'broadcast', 'body']);
  if (envelope === null) {
    return null;
  }
  const { room_id: room, mentions, broadcast, body } = envelope;
  if (
    typeof room !== 'string' ||
    typeof body !== 'string' ||
    broadcast !== isToEveryone ||
    !isNames(mentions) ||
    // The headline says that it goes to everyone.
    (isToEveryone && mentions.length > 0)
  ) {
    return null;
  }
  return [
    ...(isToEveryone ? [] : [{ kind: 'mentions' as const, text: mentions.join('\n') }]),
    { kind: 'message', text: body },
  ];
}

function handoffPassages(text: string): ApprovalPassage<string>[] | null {
  // The lines that name what would be started come first; the envelope is one line.
  const at = text.lastIndexOf('\n');
  const envelope = envelopeOf(text.slice(at + 1), HANDOFF_PREFIX, [
    'reference',
    'note',
    'attachment_id',
  ]);
  if (envelope === null) {
    return null;
  }
  const { from, reference, note, attachment_id: attachment } = envelope;
  const base = hasOnlyTexts(from, ['window_id', 'name', 'cwd']) ? from.cwd : undefined;
  if (
    typeof reference !== 'string' ||
    typeof note !== 'string' ||
    // The sender is one from outside or a window, which has a folder.
    (from !== 'external' && !base) ||
    (attachment !== undefined && typeof attachment !== 'string')
  ) {
    return null;
  }
  return [
    ...(at < 0 ? [] : [{ kind: 'opens' as const, text: text.slice(0, at) }]),
    { kind: 'reference', text: reference },
    ...(base === undefined ? [] : [{ kind: 'base' as const, text: base }]),
    { kind: 'note', text: note },
    ...(attachment === undefined ? [] : [{ kind: 'attachment' as const, text: attachment }]),
  ];
}

/**
 * The passages of `text`, the raw text of a request for `tool`; `null` when it is to be shown as
 * it is, which is so for the tools whose text is no envelope.
 */
export function readApprovalPassages(tool: string, text: string): ApprovalPassage<string>[] | null {
  switch (tool) {
    case 'send_chat':
      return chatPassages(text, false);
    case 'broadcast_chat':
      return chatPassages(text, true);
    case 'send_handoff':
      return handoffPassages(text);
    default:
      return null;
  }
}
