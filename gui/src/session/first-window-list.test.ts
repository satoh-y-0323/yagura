import { get } from 'svelte/store';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { CommandFailure } from '../ipc/session-boundary';
import { startupEnvFailureSentence } from '../notices/notice-model';
import { banners, workArea } from '../ui-messages';
import {
  createFirstWindowList,
  describeFirstWindowListFailure,
  RETRY_SHOWN_MS,
  SLOW_AFTER_MS,
} from './first-window-list';

const NOT_FOUND: CommandFailure = {
  kind: 'daemon_unavailable',
  reason: 'not_found',
  text: 'could not locate the daemon executable next to the GUI executable',
};
const NO_ANSWER: CommandFailure = { ...NOT_FOUND, reason: 'no_answer', text: 'timed out' };

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe('createFirstWindowList', () => {
  it('tells nothing of a read that ends quickly, at any moment', () => {
    const list = createFirstWindowList();
    const seen: unknown[] = [];
    list.subscribe((state) => seen.push(state));

    vi.advanceTimersByTime(SLOW_AFTER_MS - 1);
    list.read();
    vi.runAllTimers();

    expect(seen).toEqual([{ kind: 'waiting', isSlow: false }, { kind: 'read' }]);
  });

  it('tells that a read takes long', () => {
    const list = createFirstWindowList();
    vi.advanceTimersByTime(SLOW_AFTER_MS);
    expect(get(list)).toEqual({ kind: 'waiting', isSlow: true });
  });

  it('keeps a failure on screen while time goes by', () => {
    const list = createFirstWindowList();
    list.failed(NOT_FOUND);
    vi.runAllTimers();
    expect(get(list)).toEqual({ kind: 'failed', failure: NOT_FOUND, isRetrying: false });
  });

  it('shows a retry that fails at once for a while, then its own failure', () => {
    const list = createFirstWindowList();
    list.failed(NOT_FOUND);

    expect(list.retry()).toBe(true);
    list.failed(NO_ANSWER);
    vi.advanceTimersByTime(RETRY_SHOWN_MS - 1);
    expect(get(list)).toEqual({ kind: 'failed', failure: NOT_FOUND, isRetrying: true });

    vi.advanceTimersByTime(1);
    expect(get(list)).toEqual({ kind: 'failed', failure: NO_ANSWER, isRetrying: false });
    expect(list.retry()).toBe(true);
  });

  it('shows the failure of a slow retry when it comes', () => {
    const list = createFirstWindowList();
    list.failed(NOT_FOUND);
    list.retry();
    vi.advanceTimersByTime(RETRY_SHOWN_MS * 10);
    expect(get(list)).toEqual({ kind: 'failed', failure: NOT_FOUND, isRetrying: true });
    list.failed(NO_ANSWER);
    expect(get(list)).toEqual({ kind: 'failed', failure: NO_ANSWER, isRetrying: false });
  });

  it('drops the failure as soon as a retry reads the list', () => {
    const list = createFirstWindowList();
    list.failed(NOT_FOUND);
    list.retry();
    list.read();
    vi.runAllTimers();
    expect(get(list)).toEqual({ kind: 'read' });
  });

  it('begins no retry while waiting, while retrying or once a list was read', () => {
    const list = createFirstWindowList();
    expect(list.retry()).toBe(false);
    list.failed(NOT_FOUND);
    list.retry();
    expect(list.retry()).toBe(false);
    list.read();
    expect(list.retry()).toBe(false);
  });

  it('leaves a daemon lost after the first list to the recovery supervisor', () => {
    const list = createFirstWindowList();
    list.read();
    list.failed(NO_ANSWER);
    expect(get(list)).toEqual({ kind: 'read' });
  });
});

describe('describeFirstWindowListFailure', () => {
  it.each(['not_found', 'spawn_failed', 'no_answer'] as const)(
    'says why the daemon could not be started and what to do: %s',
    (reason) => {
      expect(describeFirstWindowListFailure({ ...NOT_FOUND, reason }, null)).toEqual({
        title: workArea.daemonStartFailedTitle,
        body: workArea.daemonStartFailures[reason],
        canRetry: true,
      });
    }
  );

  it("shows any other failure in the core's words", () => {
    const told = describeFirstWindowListFailure({ kind: 'local', text: 'no user id' }, null);
    expect(told.title).toBe(banners.noticeTitles.daemonUnreachable);
    expect(told.body).toContain('no user id');
    expect(told.canRetry).toBe(true);
  });

  it('offers no retry when start-up resolved no instance, which only a new start can mend', () => {
    expect(
      describeFirstWindowListFailure({ kind: 'local', text: 'not connected' }, 'unsupported_kernel')
    ).toEqual({
      title: banners.noticeTitles.startupEnvFailure,
      body: startupEnvFailureSentence('unsupported_kernel'),
      canRetry: false,
    });
  });
});
