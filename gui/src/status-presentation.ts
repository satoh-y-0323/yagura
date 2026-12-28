import type { IconName } from './icons/icon-paths';
import type { WindowStatus } from './ipc/session-boundary';

/** How strongly a status that does not ask for the user is drawn; none of them has a colour. */
export type StatusLook = 'working' | 'held' | 'quiet';

export interface StatusPresentation {
  /** Attention rank: 0 is the most urgent. Ranks are distinct across the seven statuses. */
  rank: number;
  icon: IconName;
  /** How the mark is drawn while it does not ask for the user. */
  look: StatusLook;
  /** Whether the status asks for the user, which lights the mark. The one place that decides it. */
  needsYou: boolean;
}

/**
 * How every status looks. Written as a `Record`, so adding a status fails to
 * compile here instead of silently falling through. The status words live in
 * the i18n resources (`describeStatus`).
 */
export const STATUS_PRESENTATION: Record<WindowStatus, StatusPresentation> = {
  waiting_approval: { rank: 0, icon: 'shield-exclamation-point', look: 'held', needsYou: true },
  waiting_input: { rank: 1, icon: 'message-circle', look: 'held', needsYou: true },
  // Ranked above the quiet statuses because a wait may hide behind it, yet it
  // does not count as needing the user: an unconfirmed state must not call anyone.
  unknown: { rank: 2, icon: 'circle-dashed', look: 'held', needsYou: false },
  interrupted: { rank: 3, icon: 'circle-stop', look: 'held', needsYou: false },
  running: { rank: 4, icon: 'loader-circle', look: 'working', needsYou: false },
  idle: { rank: 5, icon: 'circle', look: 'quiet', needsYou: false },
  exited: { rank: 6, icon: 'circle-x', look: 'quiet', needsYou: false },
};
