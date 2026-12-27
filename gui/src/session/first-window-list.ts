/**
 * How far reading the first window list has got. Until one was read, an empty
 * registry says nothing about which windows are open, so the work area shows
 * this instead of "no windows". Once one was read this never changes again:
 * a daemon lost later is the recovery supervisor's to tell of.
 */
import { writable, type Readable } from 'svelte/store';

import type { UiText } from '../display/ui-text';
import type { CommandFailure } from '../ipc/session-boundary';
import { startupEnvFailureSentence } from '../notices/notice-model';
import { banners, describeOperationFailure, workArea } from '../ui-messages';
import type { StartupEnvFailure } from './recovery-types';

export type FirstWindowListState =
  /** `isSlow` once it has taken long enough to be worth telling. */
  | { kind: 'waiting'; isSlow: boolean }
  | { kind: 'failed'; failure: CommandFailure; isRetrying: boolean }
  | { kind: 'read' };

/** How long the first read stays untold, so a quick connection shows nothing in passing. */
export const SLOW_AFTER_MS = 1000;

/** How long a retry shows at least, so one that fails at once is seen to have been made. */
export const RETRY_SHOWN_MS = 500;

export interface FirstWindowList extends Readable<FirstWindowListState> {
  /** A window list was applied, whoever asked for it. */
  read: () => void;
  /** A read of the window list failed; ignored once one was read. */
  failed: (failure: CommandFailure) => void;
  /** Marks a retry as begun; false when there is no failure to retry, or a retry is under way. */
  retry: () => boolean;
  /** Stops the timers. */
  dispose: () => void;
}

/** Starts out waiting for the read the app makes as it starts. */
export function createFirstWindowList(): FirstWindowList {
  let state: FirstWindowListState = { kind: 'waiting', isSlow: false };
  const { subscribe, set } = writable<FirstWindowListState>(state);
  let retryShown: ReturnType<typeof setTimeout> | null = null;
  // The failure of a retry that ended before it had been shown long enough.
  let heldFailure: CommandFailure | null = null;

  function moveTo(next: FirstWindowListState): void {
    state = next;
    set(next);
  }

  const slow = setTimeout(() => {
    if (state.kind === 'waiting') {
      moveTo({ kind: 'waiting', isSlow: true });
    }
  }, SLOW_AFTER_MS);

  function dispose(): void {
    clearTimeout(slow);
    if (retryShown !== null) {
      clearTimeout(retryShown);
      retryShown = null;
    }
  }

  function endRetryShown(): void {
    retryShown = null;
    if (heldFailure !== null) {
      moveTo({ kind: 'failed', failure: heldFailure, isRetrying: false });
      heldFailure = null;
    }
  }

  return {
    subscribe,
    read: () => {
      if (state.kind !== 'read') {
        dispose();
        moveTo({ kind: 'read' });
      }
    },
    failed: (failure) => {
      if (state.kind === 'read') {
        return;
      }
      if (retryShown !== null) {
        heldFailure = failure;
        return;
      }
      moveTo({ kind: 'failed', failure, isRetrying: false });
    },
    retry: () => {
      if (state.kind !== 'failed' || state.isRetrying) {
        return false;
      }
      moveTo({ ...state, isRetrying: true });
      retryShown = setTimeout(endRetryShown, RETRY_SHOWN_MS);
      return true;
    },
    dispose,
  };
}

/** What the work area says of a first window list that could not be read. */
export interface FirstWindowListFailure {
  title: UiText;
  body: UiText;
  /** Whether trying again could end otherwise. */
  canRetry: boolean;
}

/**
 * Describes why no window list could be read, and what to do about it.
 *
 * @param failure why the read failed
 * @param startupEnvFailure why start-up resolved no instance, `null` when it did; then no
 * daemon is ever started, and only starting yagura again helps
 */
export function describeFirstWindowListFailure(
  failure: CommandFailure,
  startupEnvFailure: StartupEnvFailure | null
): FirstWindowListFailure {
  if (startupEnvFailure !== null) {
    return {
      title: banners.noticeTitles.startupEnvFailure,
      body: startupEnvFailureSentence(startupEnvFailure),
      canRetry: false,
    };
  }
  if (failure.kind === 'daemon_unavailable') {
    return {
      title: workArea.daemonStartFailedTitle,
      body: workArea.daemonStartFailures[failure.reason],
      canRetry: true,
    };
  }
  return {
    title: banners.noticeTitles.daemonUnreachable,
    body: describeOperationFailure(workArea.windowListFailed, failure.text),
    canRetry: true,
  };
}
