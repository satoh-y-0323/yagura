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
 * The clipboard's text, or an empty string when it holds no text or does not
 * answer within [`CLIPBOARD_READ_LIMIT_MS`].
 */
export async function readClipboardText(): Promise<string> {
  let limit: ReturnType<typeof setTimeout> | undefined;
  const overdue = new Promise<never>((_resolve, reject) => {
    limit = setTimeout(() => {
      reject(new Error('the clipboard did not answer in time'));
    }, CLIPBOARD_READ_LIMIT_MS);
  });
  try {
    return await Promise.race([readText(), overdue]);
  } catch (error) {
    // The plugin rejects when the clipboard holds something other than text.
    console.warn('failed to read text from the clipboard:', error);
    return '';
  } finally {
    clearTimeout(limit);
  }
}

/** Replaces the clipboard's contents with `text`. */
export async function writeClipboardText(text: string): Promise<void> {
  await writeText(text);
}
