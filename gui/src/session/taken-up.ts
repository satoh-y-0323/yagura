/**
 * Whether the user has taken yagura up since it came to the front. A press on a window's row can be
 * what brings yagura forward, and so can a clicked desktop notice: either goes on from the window
 * yagura was left at before anybody looked at it. So coming to the front is not enough; the user
 * has taken yagura up once they move the pointer over it, turn its wheel, press a key or press anew.
 */

export interface TakingUp {
  /** Forgets it, as yagura leaves the front. */
  leave: () => void;
  /** Stops following what the user does. */
  stop: () => void;
}

/**
 * Follows what the user does in `target`.
 *
 * @param isInFront whether yagura is in front; a pointer that crosses it behind another application counts for nothing.
 * @param onTakenUp called once each time, before the act that tells it has had any effect.
 */
export function followTakingUp(
  target: Pick<Window, 'addEventListener' | 'removeEventListener'>,
  isInFront: () => boolean,
  onTakenUp: () => void
): TakingUp {
  let isTakenUp = false;
  let hasPressed = false;
  let pointerAt: string | null = null;

  const takeUp = (): void => {
    if (!isTakenUp && isInFront()) {
      isTakenUp = true;
      onTakenUp();
    }
  };
  const onMove = ({ screenX, screenY, buttons }: PointerEvent): void => {
    if (!isInFront()) {
      return;
    }
    const at = `${screenX},${screenY}`;
    // A web view tells of a move by itself as yagura comes to the front or what is under a resting
    // pointer changes, so the first one only says where the pointer is. A hand that presses is
    // seldom quite still.
    const hasMoved = pointerAt !== null && at !== pointerAt && buttons === 0;
    pointerAt = at;
    if (hasMoved) {
      takeUp();
    }
  };
  const onDown = (): void => {
    if (hasPressed) {
      takeUp();
    }
    hasPressed = isInFront();
  };

  const options = { capture: true, passive: true };
  target.addEventListener('pointermove', onMove, options);
  target.addEventListener('pointerdown', onDown, options);
  target.addEventListener('wheel', takeUp, options);
  target.addEventListener('keydown', takeUp, options);
  return {
    leave: () => {
      isTakenUp = false;
      hasPressed = false;
      pointerAt = null;
    },
    stop: () => {
      target.removeEventListener('pointermove', onMove, options);
      target.removeEventListener('pointerdown', onDown, options);
      target.removeEventListener('wheel', takeUp, options);
      target.removeEventListener('keydown', takeUp, options);
    },
  };
}
