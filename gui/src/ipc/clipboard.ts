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

/** How a read of the clipboard ended. */
export type ClipboardRead =
  /** What it holds; empty when it holds no text. */
  | { kind: 'text'; text: string }
  /** It did not answer within [`CLIPBOARD_READ_LIMIT_MS`]. */
  | { kind: 'overdue' };

/** Reads the clipboard's text. Never rejects. */
export async function readClipboardText(): Promise<ClipboardRead> {
  let limit: ReturnType<typeof setTimeout> | undefined;
  const overdue = new Promise<ClipboardRead>((resolve) => {
    limit = setTimeout(() => {
      console.warn('the clipboard did not answer in time');
      resolve({ kind: 'overdue' });
    }, CLIPBOARD_READ_LIMIT_MS);
  });
  try {
    const answered = readText().then((text): ClipboardRead => ({ kind: 'text', text }));
    return await Promise.race([answered, overdue]);
  } catch (error) {
    // The plugin rejects when the clipboard holds something other than text.
    console.warn('failed to read text from the clipboard:', error);
    return { kind: 'text', text: '' };
  } finally {
    clearTimeout(limit);
  }
}

/** Replaces the clipboard's contents with `text`. */
export async function writeClipboardText(text: string): Promise<void> {
  await writeText(text);
}
