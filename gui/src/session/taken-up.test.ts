/** What tells that the user has taken yagura up, and what does not. */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { followTakingUp, type TakingUp } from './taken-up';

let following: TakingUp | null = null;
afterEach(() => following?.stop());

function follow() {
  const state = { isInFront: true };
  const onTakenUp = vi.fn();
  const target = new EventTarget();
  following = followTakingUp(target, () => state.isInFront, onTakenUp);
  const move = (screenX: number, buttons = 0) =>
    target.dispatchEvent(Object.assign(new Event('pointermove'), { screenX, screenY: 0, buttons }));
  const press = () => target.dispatchEvent(new Event('pointerdown'));
  const front = (isInFront: boolean) => {
    state.isInFront = isInFront;
    if (!isInFront) {
      following?.leave();
    }
  };
  return { target, onTakenUp, move, press, front };
}

describe('yagura is taken up', () => {
  it.each(['keydown', 'wheel'])('by a %s, once until it leaves the front', (type) => {
    const { target, onTakenUp, front } = follow();
    target.dispatchEvent(new Event(type));
    target.dispatchEvent(new Event(type));
    expect(onTakenUp).toHaveBeenCalledTimes(1);
    front(false);
    front(true);
    target.dispatchEvent(new Event(type));
    expect(onTakenUp).toHaveBeenCalledTimes(2);
  });

  it('by a moved pointer', () => {
    const { onTakenUp, move } = follow();
    move(1);
    expect(onTakenUp).toHaveBeenCalledTimes(1);
  });

  it('by the second press, where no pointer moves in between, as on a touch screen', () => {
    const { onTakenUp, press } = follow();
    press();
    expect(onTakenUp).not.toHaveBeenCalled();
    press();
    expect(onTakenUp).toHaveBeenCalledTimes(1);
  });
});

describe('yagura is not taken up', () => {
  it('by the press that brings it to the front, though the pointer crossed it before and shakes', () => {
    const { onTakenUp, move, press, front } = follow();
    front(false);
    move(1);
    move(2);
    front(true);
    // The web view tells again of the pointer that rests.
    move(2);
    press();
    move(3, 1);
    expect(onTakenUp).not.toHaveBeenCalled();
    move(4);
    expect(onTakenUp).toHaveBeenCalledTimes(1);
  });
});
