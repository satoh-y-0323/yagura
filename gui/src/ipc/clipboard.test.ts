/**
 * The clipboard bridge: text reads come back as text, a clipboard holding
 * something else reads as empty (and says why), and writes reach the plugin.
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

  it('returns empty text and logs the cause when the clipboard holds no text', async () => {
    const cause = new Error('not text');
    readTextMock.mockRejectedValue(cause);
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    await expect(readClipboardText()).resolves.toEqual({ kind: 'text', text: '' });
    expect(warn).toHaveBeenCalledWith('failed to read text from the clipboard:', cause);
  });

  it('gives up a read that is never answered, and tells it from one without text', async () => {
    vi.useFakeTimers();
    readTextMock.mockReturnValue(new Promise(() => undefined));
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const reading = readClipboardText();

    await vi.advanceTimersByTimeAsync(CLIPBOARD_READ_LIMIT_MS);

    await expect(reading).resolves.toEqual({ kind: 'overdue' });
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
