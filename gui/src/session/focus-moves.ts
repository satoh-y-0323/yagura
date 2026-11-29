/**
 * Where keyboard focus goes when it crosses the sidebar boundary, when a panel
 * or a modal dialog closes, when a window comes to the front or goes away, and
 * how a request waits for the open modal dialogs to finish. A held request says
 * what happened; where focus goes is decided only when it runs, from the facts
 * of that moment. Decisions only: the caller reads the DOM and performs the moves.
 */

/** A place keyboard focus can be sent to. */
export type FocusMove =
  | { kind: 'terminal'; windowId: string }
  | { kind: 'sidebar-row'; windowId: string }
  | { kind: 'sidebar-start' }
  /** The card Focus shows in place of a window that ended. */
  | { kind: 'exited-card' }
  /** Back to the current window only if focus has no input target; the shell turns it into a `return-if-lost` request. */
  | { kind: 'current-if-lost' }
  | { kind: 'none' };

/** A move that runs as it is, needing no facts of the moment it runs. */
export type ResolvedFocusMove = Exclude<FocusMove, { kind: 'current-if-lost' }>;

/**
 * The move for the sidebar round trip. It keeps no state: the answer depends
 * only on whether focus is inside the sidebar now and on the current window.
 *
 * @param isRowShown whether the sidebar renders a row for the given window id
 * (asked only about the current window).
 */
export function sidebarToggleMove(
  focusInSidebar: boolean,
  current: { windowId: string } | null,
  isRowShown: (windowId: string) => boolean
): ResolvedFocusMove {
  if (focusInSidebar) {
    return current === null ? { kind: 'none' } : { kind: 'terminal', windowId: current.windowId };
  }
  if (current !== null && isRowShown(current.windowId)) {
    return { kind: 'sidebar-row', windowId: current.windowId };
  }
  return { kind: 'sidebar-start' };
}

/** Where focus was when a panel opened. */
export type PanelOrigin<P, E> =
  /** An element inside another panel. */
  | { kind: 'panel'; panel: P; element: E }
  /** A window's terminal or a sidebar row: places yagura carries focus to itself. */
  | { kind: 'carried' }
  /** Anywhere else, such as a rail button or the body. */
  | { kind: 'other' };

/** Where focus goes once a held request is resolved. */
export type PanelReturn<P, E> =
  | { kind: 'element'; element: E }
  | { kind: 'panel'; panel: P }
  | { kind: 'move'; move: ResolvedFocusMove };

/** Where focus was when a modal dialog opened. */
export interface ModalOrigin<P, E> {
  /** The focused element, or null when focus was on the body. */
  element: E | null;
  /** The panel holding focus then; the last focused one when focus was on the body. */
  panel: P | null;
  /** The current window when the dialog opened, or null. */
  currentWindowId: string | null;
}

/**
 * What happened, held until no modal is open and resolved only then. Every
 * request that can send focus to the current window's terminal holds the
 * window that was current when it was made, so a window that came to the front
 * meanwhile never receives the keys.
 */
export type FocusRequest<P, E> =
  | { kind: 'move'; move: ResolvedFocusMove }
  | { kind: 'panel'; panel: P }
  /** A modal dialog about `subject` closed. */
  | { kind: 'after-modal'; subject: string | null; origin: ModalOrigin<P, E> }
  /** The panel `closing` closed; `currentWindowId` was current when it opened. */
  | {
      kind: 'after-panel';
      closing: P;
      origin: PanelOrigin<P, E>;
      currentWindowId: string | null;
    }
  /** The user changed the windows; `currentWindowId` was current right after. */
  | { kind: 'return-if-lost'; currentWindowId: string | null }
  /** A window vanished without this GUI closing it. */
  | { kind: 'after-window-gone' };

/** The facts read when a held request runs. */
export interface FocusNow<P, E> {
  focus: FocusFacts;
  current: { windowId: string } | null;
  /** Whether the window's terminal is drawn and can take focus now. */
  hasTerminal: (windowId: string) => boolean;
  /** Whether an element is still an input target ({@link isInputTarget}). */
  isUsable: (element: E) => boolean;
  isOpen: (panel: P) => boolean;
  /** The open panels, most recently focused first. */
  recentPanels: readonly P[];
  exitedCardShown: boolean;
}

/**
 * The terminal of `windowId`, only while it is still the current window and
 * its terminal is there; the one way any request reaches a terminal it did not name.
 */
export function terminalIfStillCurrent(
  windowId: string | null,
  now: Pick<FocusNow<unknown, unknown>, 'current' | 'hasTerminal'>
): { kind: 'terminal'; windowId: string } | null {
  if (windowId === null || now.current?.windowId !== windowId || !now.hasTerminal(windowId)) {
    return null;
  }
  return { kind: 'terminal', windowId };
}

/**
 * Whether focus was dropped by the view: on the body, detached or not drawn.
 * Unlike {@link isInputTarget}, a window control or a disabled element still
 * holds it, so a window vanishing never takes focus from a button of another.
 */
export function hasFallen(focus: FocusFacts): boolean {
  return focus.onBody || !focus.connected || !focus.rendered;
}

/** Where a held request sends focus, decided from the facts of the moment it runs. */
export function resolveFocusRequest<P, E>(
  request: FocusRequest<P, E>,
  now: FocusNow<P, E>
): PanelReturn<P, E> {
  switch (request.kind) {
    case 'move':
      return { kind: 'move', move: request.move };
    case 'panel':
      return { kind: 'panel', panel: request.panel };
    case 'after-modal':
      return afterModal(request.subject, request.origin, now);
    case 'after-panel':
      return afterPanel(request.closing, request.origin, request.currentWindowId, now);
    case 'return-if-lost':
      return isInputTarget(now.focus)
        ? moveTo({ kind: 'none' })
        : terminalOrSidebarStart(terminalIfStillCurrent(request.currentWindowId, now));
    case 'after-window-gone':
      if (!hasFallen(now.focus)) {
        return moveTo({ kind: 'none' });
      }
      return moveTo(now.exitedCardShown ? { kind: 'exited-card' } : { kind: 'sidebar-start' });
  }
}

/**
 * After a modal dialog: back to where the user was, then the terminal of the
 * window the dialog was about, the panel that held focus, the card of an ended
 * window, the current window's terminal, and last the start of the sidebar.
 */
function afterModal<P, E>(
  subject: string | null,
  origin: ModalOrigin<P, E>,
  now: FocusNow<P, E>
): PanelReturn<P, E> {
  if (origin.element !== null && now.isUsable(origin.element)) {
    return { kind: 'element', element: origin.element };
  }
  const subjectTerminal =
    subject !== null && subject === origin.currentWindowId
      ? terminalIfStillCurrent(subject, now)
      : null;
  if (subjectTerminal !== null) {
    return moveTo(subjectTerminal);
  }
  if (origin.panel !== null && now.isOpen(origin.panel)) {
    return { kind: 'panel', panel: origin.panel };
  }
  if (now.exitedCardShown) {
    return moveTo({ kind: 'exited-card' });
  }
  return terminalOrSidebarStart(terminalIfStillCurrent(origin.currentWindowId, now));
}

/**
 * After a panel: the origin wins while it is still usable; otherwise the open
 * panel that most recently held focus, so closing the upper of two stacked
 * panels lands in the lower one.
 */
function afterPanel<P, E>(
  closing: P,
  origin: PanelOrigin<P, E>,
  openedWith: string | null,
  now: FocusNow<P, E>
): PanelReturn<P, E> {
  if (
    origin.kind === 'panel' &&
    origin.panel !== closing &&
    now.isOpen(origin.panel) &&
    now.isUsable(origin.element)
  ) {
    return { kind: 'element', element: origin.element };
  }
  if (origin.kind !== 'carried') {
    const lower = now.recentPanels.find((panel) => panel !== closing && now.isOpen(panel));
    if (lower !== undefined) {
      return { kind: 'panel', panel: lower };
    }
  }
  return terminalOrSidebarStart(terminalIfStillCurrent(openedWith, now));
}

type MoveReturn = Extract<PanelReturn<never, never>, { kind: 'move' }>;

function moveTo(move: ResolvedFocusMove): MoveReturn {
  return { kind: 'move', move };
}

function terminalOrSidebarStart(
  terminal: { kind: 'terminal'; windowId: string } | null
): MoveReturn {
  return moveTo(terminal ?? { kind: 'sidebar-start' });
}

/** What a vanished window asks of the focus, and whether it replaces what is held. */
export type WindowGoneFocus =
  | { via: 'request'; request: { kind: 'return-if-lost'; currentWindowId: string | null } }
  | { via: 'offer'; request: { kind: 'after-window-gone' } };

/**
 * What a vanished window asks of the focus. A window this GUI closed continues
 * the user's close, so it wins over a modal's return. One that vanished on its
 * own only offers, and asks nothing while a modal is open: that modal's return
 * resolves against the facts after it closes.
 *
 * @param input.currentWindowId the current window once the shell has taken the window out
 */
export function windowGoneFocusRequest(input: {
  goneByUser: boolean;
  currentWindowId: string | null;
  modalOpen: boolean;
}): WindowGoneFocus | null {
  if (input.goneByUser) {
    return {
      via: 'request',
      request: { kind: 'return-if-lost', currentWindowId: input.currentWindowId },
    };
  }
  return input.modalOpen ? null : { via: 'offer', request: { kind: 'after-window-gone' } };
}

/**
 * Where focus goes when a window comes to the front. Only a window the user
 * chose takes the keyboard: a push or a poll never moves it, so keys typed
 * meanwhile keep reaching the CLI they were meant for. A control that was
 * pressed owns its own focus.
 *
 * @param input.target the one window the user made the target, or null when
 * the operation has none (minimize, close, restore)
 */
export function windowActivationMove(input: {
  byUser: boolean;
  target: string | null;
  pressOnControl: boolean;
}): FocusMove {
  if (!input.byUser || input.pressOnControl) {
    return { kind: 'none' };
  }
  if (input.target !== null) {
    return { kind: 'terminal', windowId: input.target };
  }
  return { kind: 'current-if-lost' };
}

/** What the view reads about one focused element. */
export interface FocusFacts {
  onBody: boolean;
  connected: boolean;
  /** Whether it is drawn: false inside a `display: none` ancestor, such as a minimized window. */
  rendered: boolean;
  disabled: boolean;
  /** Whether it is one of a window's operation buttons, whose target can change under it. */
  onWindowControl: boolean;
}

/**
 * Whether focus has somewhere to type into: a visible, enabled element that is
 * not a window control. A window control does not count because Space or Enter
 * on it would run the operation again, possibly on another window.
 */
export function isInputTarget(focus: FocusFacts): boolean {
  return (
    !focus.onBody && focus.connected && focus.rendered && !focus.disabled && !focus.onWindowControl
  );
}

/** What {@link createPendingFocus} needs from its host. */
export interface PendingFocusDeps<M, R> {
  /** Whether any modal dialog is open right now. */
  isModalOpen: () => boolean;
  /** Resolves once the view has rendered what the move targets. */
  settle: () => Promise<void>;
  /** Decides the move for what is held, from the facts of the moment it runs. */
  resolve: (held: M) => R;
  /** Performs the move; a returned promise must settle, since {@link createPendingFocus} waits for it. */
  run: (move: R) => void | Promise<void>;
}

/**
 * Holds one request and runs it once no modal dialog is open. Modals open in a
 * chain, and the browser restores focus each time one closes, so a move run at
 * the first close would be undone by the next restore. What is held is resolved
 * only right before it runs, so a target that went away meanwhile is not used.
 */
export function createPendingFocus<M, R>(
  deps: PendingFocusDeps<M, R>
): {
  request: (move: M) => void;
  offer: (move: M) => void;
  settled: () => Promise<void>;
} {
  let held: M | null = null;
  // Each started attempt, wrapped so a rejection is logged here and never left
  // unhandled or passed on to `settled`.
  const started = new Set<Promise<void>>();

  const attempt = async (): Promise<void> => {
    await deps.settle();
    if (held === null || deps.isModalOpen()) {
      return;
    }
    const taken = held;
    held = null;
    await deps.run(deps.resolve(taken));
  };

  const start = (): void => {
    const done = attempt().then(noop, (error: unknown) => {
      console.error('Failed to run a pending focus move:', error);
    });
    started.add(done);
    void done.then(() => started.delete(done));
  };

  return {
    /** Replaces what is held with `move` and tries to run it. */
    request(move: M): void {
      held = move;
      start();
    },
    /**
     * Holds `move` only when nothing is held, then tries to run what is held. A
     * closing modal offers its own return, which loses to a request made while
     * it was open and to the offer of a modal that closed before it.
     */
    offer(move: M): void {
      held ??= move;
      start();
    },
    /**
     * Resolves once every attempt started before this call has finished,
     * including the promise its move returned; never rejects, since a failed
     * attempt is logged instead. A move still held behind an open modal does
     * not keep it waiting.
     */
    async settled(): Promise<void> {
      await Promise.all([...started]);
    },
  };
}

function noop(): void {}
