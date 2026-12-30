/**
 * How a window's status is told to the user. The seven statuses are the
 * daemon's; a wait for approval whose CLI told that it asks a question is worded
 * apart from one for a permission, and is the same status in everything else.
 */
import type { StatusDetail, WindowStatus } from './ipc/session-boundary';

/** What a status word is chosen by: a status, or the wait for the answer to a question. */
export type ShownStatus = WindowStatus | 'waiting_answer';

/**
 * How to show `status`.
 * @param status the window's status
 * @param wantsAnswer whether its CLI told that it waits for the answer to a question; anything
 * but `true` is worded as the status always was
 */
export function shownStatus(status: WindowStatus, wantsAnswer: boolean | undefined): ShownStatus {
  return status === 'waiting_approval' && wantsAnswer === true ? 'waiting_answer' : status;
}

/** How to show the status of a window as the list holds it. */
export function shownStatusOf(entry: {
  detected: { status: WindowStatus };
  statusDetail?: StatusDetail;
}): ShownStatus {
  return shownStatus(entry.detected.status, entry.statusDetail?.wants_answer);
}

/** How to show the status of each window of the list, by its id. */
export function shownStatuses(
  windows: readonly (Parameters<typeof shownStatusOf>[0] & { windowId: string })[]
): ReadonlyMap<string, ShownStatus> {
  return new Map(windows.map((entry) => [entry.windowId, shownStatusOf(entry)]));
}

/** The window's status behind what is shown. */
export function statusBehind(shown: ShownStatus): WindowStatus {
  return shown === 'waiting_answer' ? 'waiting_approval' : shown;
}
