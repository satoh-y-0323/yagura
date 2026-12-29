/**
 * The sole place in the GUI that touches the system clipboard. It goes through
 * the native side rather than `navigator.clipboard`, whose read asks the user
 * for permission differently in each platform's web view.
 */
import { readText, writeText } from '@tauri-apps/plugin-clipboard-manager';

/**
 * How long a read may take. The text comes from the application that copied
 * it, which may hang, and what is typed after a paste waits for the read.
 */
export const CLIPBOARD_READ_LIMIT_MS = 5000;

/**
 * What the plugin rejects a read with when the clipboard is empty or holds no
 * text. It hands on nothing but the message of the `arboard` crate, which has
 * the same one for this on every platform.
 */
const NO_TEXT =
  'The clipboard contents were not available in the requested format or the clipboard is empty.';

/** How a read of the clipboard ended. */
export type ClipboardRead =
  /** What it holds; empty when it holds no text. */
  | { kind: 'text'; text: string }
  /** It could not be read, or did not answer within [`CLIPBOARD_READ_LIMIT_MS`]. */
  | { kind: 'unreadable' };

/** Reads the clipboard's text. Never rejects. */
export async function readClipboardText(): Promise<ClipboardRead> {
  let limit: ReturnType<typeof setTimeout> | undefined;
  const overdue = new Promise<ClipboardRead>((resolve) => {
    limit = setTimeout(() => {
      console.warn('the clipboard did not answer in time');
      resolve({ kind: 'unreadable' });
    }, CLIPBOARD_READ_LIMIT_MS);
  });
  try {
    const answered = readText().then((text): ClipboardRead => ({ kind: 'text', text }));
    return await Promise.race([answered, overdue]);
  } catch (error) {
    if (error === NO_TEXT) {
      return { kind: 'text', text: '' };
    }
    console.warn('failed to read text from the clipboard:', error);
    return { kind: 'unreadable' };
  } finally {
    clearTimeout(limit);
  }
}

/** Replaces the clipboard's contents with `text`. */
export async function writeClipboardText(text: string): Promise<void> {
  await writeText(text);
}
