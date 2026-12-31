/**
 * Which waiting windows the user has seen and put off: the one place that decides it. A window
 * that waits for input is seen once it was the current window while the user was at yagura and the user
 * then went on to another window or a page. Held in memory only, so a fresh shell has seen nothing.
 */
import { needsYou, type NeedsYouInput } from '../status-tone';
import type { WindowEntry } from '../stores/window-registry';

/** What the decision reads of one window. */
export type SeenInput = NeedsYouInput & Pick<WindowEntry, 'windowId' | 'statusBoot' | 'statusRev'>;

/** What the work area shows, as far as looking at a window goes. */
export interface LookedAt {
  /** The current window; `null` while none is on screen. */
  currentWindowId: string | null;
  /** Whether a page stands in place of the windows. */
  isPage: boolean;
}

/** One observation of the windows and of what the user looks at. */
export interface SeenObservation {
  windows: readonly SeenInput[];
  view: LookedAt;
  /** Whether the user is at yagura: it is in front and was taken up since it came there. */
  isUserHere: boolean;
}

/** One wait for input, carried from one observation to the next. */
interface WaitMemory extends Pick<SeenInput, 'statusBoot' | 'statusRev'> {
  readonly wasLookedAt: boolean;
  readonly isSeen: boolean;
}

/** What {@link observeSeenWindows} carries from one observation to the next. */
export interface SeenMemory {
  /** The windows that wait for the user and were seen in this wait, by id. */
  readonly seen: ReadonlySet<string>;
  readonly waits: ReadonlyMap<string, WaitMemory>;
}

/** The memory a shell starts with: every window that waits is still to be seen. */
export function emptySeenMemory(): SeenMemory {
  return { seen: new Set(), waits: new Map() };
}

/**
 * Whether no status was missed between two observations of a window, so that a wait before and a
 * wait now are one. The daemon counts every status it confirms, and a window that waits, works and
 * waits again has gone through two more of them. Across daemon boots nothing tells.
 */
function isUnbroken(before: WaitMemory, now: SeenInput): boolean {
  const { statusBoot: bootBefore, statusRev: revBefore } = before;
  const { statusBoot: bootNow, statusRev: revNow } = now;
  if (bootBefore?.origin !== bootNow?.origin || bootBefore?.seq !== bootNow?.seq) {
    return false;
  }
  return revBefore === null || revNow === null
    ? revBefore === revNow
    : revNow >= revBefore && revNow - revBefore <= 1;
}

/**
 * Applies one observation. A window whose status is `unknown` for a while is not told to have gone
 * on, so its wait is kept for when it is known again, but it is not among the seen ones meanwhile.
 *
 * @param memory the memory returned by the previous observation
 * @returns the memory to pass to the next one, whose `seen` holds as of now
 */
export function observeSeenWindows(
  memory: SeenMemory,
  { windows, view, isUserHere }: SeenObservation
): SeenMemory {
  const { currentWindowId, isPage } = view;
  const waits = new Map<string, WaitMemory>();
  const seen = new Set<string>();
  for (const entry of windows) {
    const { windowId, statusBoot, statusRev } = entry;
    const before = memory.waits.get(windowId);
    const held = before !== undefined && isUnbroken(before, entry) ? before : undefined;
    const { status } = entry.detected;
    if (status === 'unknown') {
      if (held !== undefined) {
        waits.set(windowId, { ...held, statusBoot, statusRev });
      }
      continue;
    }
    // A permission or a question holds the window up, so having seen it settles nothing.
    if (status !== 'waiting_input' || !needsYou(entry)) {
      continue;
    }
    const isCurrent = windowId === currentWindowId;
    const hasGoneOn = isPage || (currentWindowId !== null && !isCurrent);
    const wasLookedAt = held?.wasLookedAt === true || (isUserHere && isCurrent);
    const isSeen = held?.isSeen === true || (wasLookedAt && hasGoneOn);
    waits.set(windowId, { statusBoot, statusRev, wasLookedAt, isSeen });
    if (isSeen) {
      seen.add(windowId);
    }
  }
  return { seen, waits };
}
