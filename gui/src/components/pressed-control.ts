/**
 * The button whose press is being handled. A web view need not focus a button that is pressed
 * (WebKit on macOS does not), so where focus is does not tell what such a press opened.
 */

/** A menu gives focus back to its opener before an item acts, so its items are never the answer. */
const MENU = '[role="menu"]';

export interface PressedControl {
  /**
   * The button to go back to for what opens now, or null when focus itself tells it: no press is
   * being handled, the button took focus or keeps it from moving, or focus has moved since.
   */
  current: () => HTMLElement | null;
  /** Stops following the presses. */
  stop: () => void;
}

/**
 * Follows the presses on the buttons of `target`. A press counts from its click until the click
 * has been dispatched. That covers what its handlers render, which happens in the microtasks after
 * each of them; what opens later, by a key or by itself, is never taken for opened by the press.
 */
export function followPressedControl(
  target: EventTarget & Pick<Document, 'activeElement'>
): PressedControl {
  let press: { button: HTMLElement; down: Event; tookFocus: boolean } | null = null;
  let handled: { button: HTMLElement; click: Event; focused: Element | null } | null = null;

  const buttonAt = (event: Event): HTMLElement | null => {
    const button = event.target instanceof Element ? event.target.closest('button') : null;
    return button === null || button.closest(MENU) !== null ? null : button;
  };
  const onDown = (event: Event): void => {
    const button = buttonAt(event);
    press = button === null ? null : { button, down: event, tookFocus: false };
  };
  const onFocus = (event: Event): void => {
    if (press !== null && event.target === press.button) {
      press.tookFocus = true;
    }
  };
  const onClick = (event: Event): void => {
    const pressed = press;
    press = null;
    handled = null;
    // A click by the keyboard, also Enter in a form, has no press count.
    const isByPointer = event instanceof UIEvent && event.detail > 0;
    if (
      isByPointer &&
      pressed !== null &&
      pressed.button === buttonAt(event) &&
      !pressed.tookFocus &&
      !pressed.down.defaultPrevented
    ) {
      handled = { button: pressed.button, click: event, focused: target.activeElement };
    }
  };

  const options = { capture: true };
  target.addEventListener('mousedown', onDown, options);
  target.addEventListener('focusin', onFocus, options);
  target.addEventListener('click', onClick, options);
  return {
    current: () =>
      handled !== null &&
      handled.click.eventPhase !== Event.NONE &&
      handled.focused === target.activeElement
        ? handled.button
        : null,
    stop: () => {
      target.removeEventListener('mousedown', onDown, options);
      target.removeEventListener('focusin', onFocus, options);
      target.removeEventListener('click', onClick, options);
    },
  };
}
