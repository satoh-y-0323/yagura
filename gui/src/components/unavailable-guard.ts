/**
 * Controls that cannot act right now keep their focus: they carry
 * `aria-disabled="true"` (and a reason) instead of `disabled`. A press on one
 * is stopped here, in one place, rather than by each control.
 */

const UNAVAILABLE = '[aria-disabled="true"]';

/**
 * Whether a click on `target` lands on an unavailable control: the target is an
 * element with `aria-disabled="true"` or sits inside one. False for no target
 * and for a target that is not an element.
 */
export function isUnavailableTarget(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest(UNAVAILABLE) !== null;
}

/**
 * Stops every click on an unavailable control before any listener of the
 * control or its ancestors runs, and cancels its default action. Enter and
 * Space on a button and a form's implicit submission arrive as clicks too.
 *
 * Install it on the document: the capture phase there runs before every
 * listener below it. Returns the function that removes it.
 */
export function installUnavailableGuard(target: EventTarget): () => void {
  const stopUnavailable = (event: Event): void => {
    if (isUnavailableTarget(event.target)) {
      event.stopImmediatePropagation();
      event.preventDefault();
    }
  };
  const options = { capture: true };
  target.addEventListener('click', stopUnavailable, options);
  return () => {
    target.removeEventListener('click', stopUnavailable, options);
  };
}
