/**
 * The port a modal dialog and a menu report their opening and closing through,
 * so the application can decide where focus goes once one has closed (the
 * `after-modal` and `after-menu` requests of `resolveFocusRequest` in
 * `focus-moves.ts`). Kept apart from `focus-moves.ts`, which stays free of Svelte.
 */
import { getContext, setContext } from 'svelte';

/** Identifies one opening of a modal dialog. */
export type ModalFocusToken = number;

/** What the application provides to every modal dialog and menu below it. */
export interface ModalFocusPort {
  /**
   * Called right before the dialog opens, while focus is still where the user was and the press
   * that opens it, if any, is still being handled.
   *
   * @param subject the window the dialog is about, or null
   */
  opened: (subject: string | null) => ModalFocusToken;
  /** Called once per opening, whether the dialog was closed or torn down while open. */
  closed: (token: ModalFocusToken) => void;
  /**
   * Called when a menu opens, while focus is still where the user was.
   *
   * @param opener the button that opened it, or null when focus itself tells where it was opened
   * @returns what to call once when it is gone; `isPressed` while the press that closed it goes on
   */
  menuOpened: (opener: HTMLElement | null) => (isPressed: boolean) => void;
}

const MODAL_FOCUS_PORT = Symbol('modal-focus-port');

/** Provides `port` to the modal dialogs and menus of the calling component's subtree. */
export function provideModalFocusPort(port: ModalFocusPort): void {
  setContext(MODAL_FOCUS_PORT, port);
}

/** The port provided above the calling component, if any. */
export function modalFocusPort(): ModalFocusPort | undefined {
  return getContext<ModalFocusPort | undefined>(MODAL_FOCUS_PORT);
}
