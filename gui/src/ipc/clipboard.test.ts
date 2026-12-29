/**
 * The clipboard bridge: text reads come back as text, a clipboard without text
 * reads as empty, one that cannot be read says so, and writes reach the plugin.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const { readTextMock, writeTextMock } = vi.hoisted(() => ({
  readTextMock: vi.fn(),
  writeTextMock: vi.fn(),
}));

vi.mock('@tauri-apps/plugin-clipboard-manager', () => ({
  readText: readTextMock,
  writeText: writeTextMock,
}));

import cargoLock from '../../../Cargo.lock?raw';
import { CLIPBOARD_READ_LIMIT_MS, readClipboardText, writeClipboardText } from './clipboard';

beforeEach(() => {
  readTextMock.mockReset();
  writeTextMock.mockReset();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('readClipboardText', () => {
  it('returns the text the plugin read', async () => {
    readTextMock.mockResolvedValue('hello');
    await expect(readClipboardText()).resolves.toEqual({ kind: 'text', text: 'hello' });
  });

  it('returns empty text when the clipboard is empty or holds no text', async () => {
    readTextMock.mockRejectedValue(
      'The clipboard contents were not available in the requested format or the clipboard is empty.'
    );
    await expect(readClipboardText()).resolves.toEqual({ kind: 'text', text: '' });
  });

  it('knows a clipboard without text by the message of the versions in use', () => {
    // On an update, compare the message of `Error::ContentNotAvailable` in arboard's
    // `src/common.rs`, and what the plugin's `src/error.rs` makes of it, with the test above.
    const versionOf = (crate: string): string | undefined =>
      new RegExp(`name = "${crate}"\\r?\\nversion = "([^"]+)"`).exec(cargoLock)?.[1];

    expect(versionOf('arboard')).toBe('3.6.1');
    expect(versionOf('tauri-plugin-clipboard-manager')).toBe('2.3.2');
  });

  it('tells a clipboard that could not be read from one without text, and logs the cause', async () => {
    const cause = 'The native clipboard is not accessible due to being held by another party.';
    readTextMock.mockRejectedValue(cause);
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    await expect(readClipboardText()).resolves.toEqual({ kind: 'unreadable' });
    expect(warn).toHaveBeenCalledWith('failed to read text from the clipboard:', cause);
  });

  it('gives up a read that is never answered', async () => {
    vi.useFakeTimers();
    readTextMock.mockReturnValue(new Promise(() => undefined));
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const reading = readClipboardText();

    await vi.advanceTimersByTimeAsync(CLIPBOARD_READ_LIMIT_MS);

    await expect(reading).resolves.toEqual({ kind: 'unreadable' });
    expect(warn).toHaveBeenCalledTimes(1);
  });
});

describe('writeClipboardText', () => {
  it('hands the text to the plugin', async () => {
    writeTextMock.mockResolvedValue(undefined);
    await writeClipboardText('copied');
    expect(writeTextMock).toHaveBeenCalledWith('copied');
  });

  it('rejects when the plugin cannot write', async () => {
    writeTextMock.mockRejectedValue(new Error('denied'));
    await expect(writeClipboardText('x')).rejects.toThrow('denied');
  });
});
