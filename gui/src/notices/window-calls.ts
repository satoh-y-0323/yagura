/**
 * The windows that started waiting for the user and are not being looked at, for the one read-out
 * each gets. Pure state -> state.
 */
import { shownStatusOf, statusBehind, type ShownStatus } from '../shown-status';
import { needsYou } from '../status-tone';
import type { WindowEntry } from '../stores/window-registry';

/** The statuses a window calls the user with, as they are shown. */
export type WindowCallStatus = Extract<
  ShownStatus,
  'waiting_approval' | 'waiting_answer' | 'waiting_input'
>;

/** What a step reads of one window as the shell lists it. */
export interface WindowCallSource {
  windowId: string;
  status: ShownStatus;
  /** The window's `needsYou` decision (`status-tone.ts`), taken as given. */
  needsYou: boolean;
}

/** The windows of the list as a step reads them. */
export function windowCallSources(
  windows: readonly Pick<WindowEntry, 'windowId' | 'detected' | 'statusDetail' | 'taskReport'>[]
): WindowCallSource[] {
  return windows.map((entry) => ({
    windowId: entry.windowId,
    status: shownStatusOf(entry),
    needsYou: needsYou(entry),
  }));
}

/** One window's call for the user. */
export interface WindowCall {
  windowId: string;
  status: WindowCallStatus;
  /** Changes only when the window arrived with another status, so the sentence is read out again only then. */
  sentenceRev: number;
  /** The order the window first came in; a new status keeps it. */
  entered: number;
}

/** The calls that stand now. */
export interface WindowCallState {
  /** Approval waits before input waits, each in the order the windows came in. */
  readonly calls: readonly WindowCall[];
  /** The next value handed out for `sentenceRev` and `entered`; it only grows. */
  readonly nextMark: number;
}

/** What one step is decided from. */
export interface WindowCallInput {
  /** The windows `observeNeedsYouArrivals` named in this observation. */
  arrived: readonly string[];
  windows: readonly WindowCallSource[];
  /** The window being looked at, `null` when none is. */
  seenWindowId: string | null;
}

/** The state a shell starts with: no call. */
export function emptyWindowCallState(): WindowCallState {
  return { calls: [], nextMark: 0 };
}

function isCallStatus(status: ShownStatus): status is WindowCallStatus {
  return status === 'waiting_approval' || status === 'waiting_answer' || status === 'waiting_input';
}

function callOrder(status: WindowCallStatus): number {
  return status === 'waiting_input' ? 1 : 0;
}

/**
 * Applies one observation to the calls. A window calls only from its arrival.
 * A call goes when its window is being looked at, settles on a status that no
 * longer needs the user, or is gone from the list; an `unknown` status settles
 * nothing, so the call stays as it was, just as an arrival passes `unknown` over.
 * What the wait is for can be told after it began, so a call not read out yet
 * takes the word of now; one that was is not read out again for it.
 * @param state the state returned by the previous step
 * @param input this observation
 */
export function stepWindowCalls(state: WindowCallState, input: WindowCallInput): WindowCallState {
  const byId = new Map(input.windows.map((window) => [window.windowId, window]));
  let nextMark = state.nextMark;
  const calls = new Map(state.calls.map((call) => [call.windowId, call]));

  for (const windowId of input.arrived) {
    const window = byId.get(windowId);
    if (window === undefined || !window.needsYou || !isCallStatus(window.status)) {
      continue;
    }
    const before = calls.get(windowId);
    const { status } = window;
    if (before?.status === status) {
      continue;
    }
    const mark = nextMark++;
    calls.set(windowId, { windowId, status, sentenceRev: mark, entered: before?.entered ?? mark });
  }

  const kept: WindowCall[] = [];
  for (const call of calls.values()) {
    const window = byId.get(call.windowId);
    if (
      window === undefined ||
      !(window.needsYou || window.status === 'unknown') ||
      call.windowId === input.seenWindowId
    ) {
      continue;
    }
    const { status } = window;
    const isSameWait = statusBehind(status) === statusBehind(call.status);
    kept.push(isSameWait && isCallStatus(status) ? { ...call, status } : call);
  }
  kept.sort((a, b) => callOrder(a.status) - callOrder(b.status) || a.entered - b.entered);
  return { calls: kept, nextMark };
}
