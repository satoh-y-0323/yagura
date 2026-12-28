/** How bright the lamp of a waiting window is. The longer the user is waited for, the brighter. */

/** The outline only, the weak lamp, and the strong lamp with its glow. */
export type LampLevel = 'outline' | 'weak' | 'strong';

const MINUTE_MS = 60_000;
const WEAK_FROM_MINUTES = 4;
const STRONG_FROM_MINUTES = 10;

/** One wait as a row shows it, or how long any status has lasted as a header does. */
export interface Wait {
  /** Whole minutes since the wait began, `null` when nothing told when that was. */
  minutes: number | null;
  lamp: LampLevel;
}

/**
 * @param beganAtMs when the wait began, `null` when nothing told.
 * @param nowMs the time now. The daemon's clock can be set back, so a wait that seems to begin
 * later than this has only just begun.
 */
export function waitAt(beganAtMs: number | null, nowMs: number): Wait {
  if (beganAtMs === null) {
    return { minutes: null, lamp: 'outline' };
  }
  const minutes = Math.max(0, Math.floor((nowMs - beganAtMs) / MINUTE_MS));
  return {
    minutes,
    lamp:
      minutes >= STRONG_FROM_MINUTES ? 'strong' : minutes >= WEAK_FROM_MINUTES ? 'weak' : 'outline',
  };
}
