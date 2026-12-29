/**
 * What becomes of the keyboard and of the view once the daemon has answered a form that opens a
 * window. The answer can take a while, and the user need not wait for it at the form.
 */
import { hasFallen, type FocusFacts } from './focus-moves';

/** Where the user is when the answer comes. */
export interface FormPresence {
  focus: FocusFacts;
  /** Whether focus is somewhere in the form. */
  isFocusInForm: boolean;
  /** Whether a page or a dialog is in front of the form. */
  isCovered: boolean;
}

/**
 * Whether the user is still at the form, so that the answer may move the keyboard and the view.
 * Focus that is on nothing counts as there: the form takes it along when the window takes its place.
 */
export function isUserAtForm({ focus, isFocusInForm, isCovered }: FormPresence): boolean {
  return !isCovered && (isFocusInForm || hasFallen(focus));
}

/** What to do about a window that has just been opened. */
export type OpenedWindowStep =
  /** Go to it, with the keyboard. */
  | 'go'
  /** Leave the user where they are. */
  | 'stay'
  /** Say that it is open although it does not show. */
  | 'tell';

/**
 * @param isShown whether the window is among those yagura shows
 * @param isListRead whether the window list could be read after it was opened
 * @param isUserHere whether the user is still where they opened it from
 */
export function openedWindowStep({
  isShown,
  isListRead,
  isUserHere,
}: {
  isShown: boolean;
  isListRead: boolean;
  isUserHere: boolean;
}): OpenedWindowStep {
  if (isShown) {
    return isUserHere ? 'go' : 'stay';
  }
  // Read and not listed, it has ended already.
  return isListRead ? 'stay' : 'tell';
}
