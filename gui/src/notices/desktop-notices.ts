/**
 * What the core is asked to show as the system's notifications: the pure
 * step from an arrival this side already decided to the notice it sends.
 * Whether the main window is in front, and whether this one was already shown
 * while yagura was away, is the core's to decide.
 */
import type { UiText } from '../display/ui-text';
import type { DisplayLine } from '../display/untrusted-text';
import type { ApprovalRequest, DesktopNoticeTarget, WindowStatus } from '../ipc/session-boundary';
import { shownStatusOf } from '../shown-status';
import { needsYou, type NeedsYouInput } from '../status-tone';
import type { WindowEntry } from '../stores/window-registry';
import { describeStatus, dialogs } from '../ui-messages';
import type { DesktopCategory, NotificationPreferences } from './notification-preferences';

/**
 * One notice to show. The class is not exported, so only this module makes
 * one, and what reaches the lock screen is a window's name or a fixed word,
 * the status word or none, and never anything from the terminal or the
 * request.
 */
class DesktopNotice {
  declare private readonly madeHere: true;

  constructor(
    readonly target: DesktopNoticeTarget,
    readonly title: DisplayLine | UiText,
    readonly body: UiText | null
  ) {}
}

/** One notice to show, made only by this module's functions. */
export type DesktopNoticeRequest = DesktopNotice;

/** What a notice reads of one window as the shell lists it. */
export type DesktopNoticeWindow = NeedsYouInput &
  Pick<WindowEntry, 'windowId' | 'displayName' | 'statusDetail'>;

/** The Desktop row of each status a window calls the user with. */
const CALL_ROWS: Partial<Record<WindowStatus, Exclude<DesktopCategory, 'permission-requests'>>> = {
  waiting_approval: 'needs-approval',
  waiting_input: 'needs-input',
};

/**
 * The notices for the windows that just started needing the user, in the
 * order they arrived. A window is sent only while it is still listed, still
 * needs the user, waits for approval or input, and its Desktop row is on.
 * @param arrived the windows `observeNeedsYouArrivals` named
 * @param windows the windows as the shell lists them now
 * @param prefs the user's notification preferences
 */
export function desktopNoticesForArrivals(
  arrived: readonly string[],
  windows: readonly DesktopNoticeWindow[],
  prefs: NotificationPreferences
): DesktopNoticeRequest[] {
  const byId = new Map(windows.map((window) => [window.windowId, window]));
  const notices: DesktopNoticeRequest[] = [];
  for (const windowId of arrived) {
    const window = byId.get(windowId);
    if (window === undefined || !needsYou(window)) {
      continue;
    }
    const row = CALL_ROWS[window.detected.status];
    if (row === undefined || !prefs.desktop[row]) {
      continue;
    }
    notices.push(
      new DesktopNotice(
        { kind: 'window', window_id: windowId },
        window.displayName,
        describeStatus(shownStatusOf(window))
      )
    );
  }
  return notices;
}

/**
 * The notice for a permission request that just arrived in the queue, `null`
 * when the Permission requests row is off. It names who asked and nothing of
 * the operation.
 * @param request the request that arrived
 * @param prefs the user's notification preferences
 */
export function desktopNoticeForPermission(
  request: ApprovalRequest,
  prefs: NotificationPreferences
): DesktopNoticeRequest | null {
  if (!prefs.desktop['permission-requests']) {
    return null;
  }
  const word = dialogs.approvalDesktopNotice;
  const { requester } = request;
  switch (requester.kind) {
    case 'window':
      return new DesktopNotice(
        { kind: 'permission', requester: requester.window_id },
        requester.name,
        word
      );
    case 'external':
      return new DesktopNotice(
        { kind: 'permission', requester: 'external' },
        dialogs.approvalRequesterExternal,
        word
      );
    case 'unknown':
      return new DesktopNotice({ kind: 'permission', requester: 'unknown' }, word, null);
  }
}
