/**
 * The place a modal dialog stands for: the dialog together with what it shows
 * now. A held key belongs to the place it started in, so a dialog that keeps
 * its element but shows something new must count as a new place.
 */

// Keyed by the element so an entry goes away with the dialog.
const places = new WeakMap<Element, object>();

/**
 * Starts a new place for `dialog`; called whenever the dialog starts showing
 * something (it opens, or its subject changes to a new one while open).
 */
export function renewModalPlace(dialog: Element): void {
  places.set(dialog, {});
}

/**
 * The value standing for what `dialog` shows now, compared with `===` only.
 * A dialog that never started a place stands for itself.
 */
export function modalPlaceOf(dialog: Element): object {
  return places.get(dialog) ?? dialog;
}
