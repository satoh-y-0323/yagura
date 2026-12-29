/**
 * Where keyboard focus goes when it crosses the sidebar boundary, when a panel
 * or a modal dialog closes, when a window comes to the front or goes away, when
 * a screen opens at a named place or an update drops it inside a screen, and
 * how a request waits for the open modal dialogs to finish. A held request says
 * what happened; where focus goes is decided only when it runs, from the facts
 * of that moment. Decisions only: the caller reads the DOM and performs the moves.
 */

import type { Page } from './current-window';
import type { Surface } from './shell-state';

/** A place keyboard focus can be sent to. */
export type FocusMove =
  | { kind: 'terminal'; windowId: string }
  | { kind: 'sidebar-row'; windowId: string }
  | { kind: 'sidebar-start' }
  /** The card Focus shows in place of a window that ended. */
  | { kind: 'exited-card' }
  /** The form the work area shows while no window is open: all of it, where no key opens anything. */
  | { kind: 'start-form' }
  /** Back to the current window only if focus has no input target; the shell turns it into a `return-if-lost` request. */
  | { kind: 'current-if-lost' }
  | { kind: 'none' };

/** A move that runs as it is, needing no facts of the moment it runs. */
export type ResolvedFocusMove = Exclude<FocusMove, { kind: 'current-if-lost' }>;

/** The home of what the work area shows, resolved only when the request runs. */
export interface SurfaceHomeRequest {
  kind: 'surface-home';
}

/**
 * The move for the sidebar round trip. It keeps no state: the answer depends
 * only on whether focus is inside the sidebar now, on the window the windows
 * show and on what the work area shows. It never changes what the work area
 * shows: over a page, the side away from the sidebar is the page's home.
 *
 * @param shown the window the windows show: the current one, or over a page
 * the one behind it, whose row the sidebar side goes to
 * @param isRowShown whether the sidebar renders a row for the given window id
 * (asked only about `shown`).
 */
export function sidebarToggleMove(
  focusInSidebar: boolean,
  shown: { windowId: string } | null,
  isRowShown: (windowId: string) => boolean,
  surface: Surface
): ResolvedFocusMove | SurfaceHomeRequest {
  if (focusInSidebar) {
    if (surface !== 'windows') {
      return { kind: 'surface-home' };
    }
    return shown === null ? { kind: 'none' } : { kind: 'terminal', windowId: shown.windowId };
  }
  if (shown !== null && isRowShown(shown.windowId)) {
    return { kind: 'sidebar-row', windowId: shown.windowId };
  }
  return { kind: 'sidebar-start' };
}

/** Where focus was when a panel opened. */
export type PanelOrigin<P, E> =
  /** An element inside another panel. */
  | { kind: 'panel'; panel: P; element: E }
  /** A window's terminal or a sidebar row: places yagura carries focus to itself. */
  | { kind: 'carried' }
  /** Anywhere else, such as a button of the sidebar or the body. */
  | { kind: 'other' };

/** Where focus goes once a held request is resolved. */
export type PanelReturn<P, E> =
  | { kind: 'element'; element: E }
  | { kind: 'panel'; panel: P }
  | { kind: 'move'; move: ResolvedFocusMove };

/** Where focus was when a modal dialog, a menu or a list opened, or when it moved to a permission request. */
export interface ModalOrigin<P, E> {
  /** The focused element or the button whose press opened it, or null when focus was on the body. */
  element: E | null;
  /** The panel holding focus then; the last focused one when focus was on the body. */
  panel: P | null;
  /** The current window then, or null. */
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
  /** A screen opened at a named place; see {@link ViewRequest}. */
  | ViewRequest<P>
  /** An update dropped the focus the keeper wrote down in `snapshot`. */
  | { kind: 'kept'; snapshot: KeptFocusSnapshot<E> }
  /** A modal dialog about `subject` closed. */
  | { kind: 'after-modal'; subject: string | null; origin: ModalOrigin<P, E> }
  /** A menu or the Notifications list closed; the focus may have moved on already. */
  | { kind: 'after-menu'; origin: ModalOrigin<P, E> }
  /**
   * What yagura asked permission for is no longer in view where the focus was: it is settled, or
   * `isStillAsked`: in the other place, behind the request there, or over with that still to read.
   */
  | { kind: 'after-approval'; origin: ModalOrigin<P, E>; isStillAsked: boolean }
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
  | { kind: 'after-window-gone' }
  /** Focus is only put back, leaving what the work area shows as it is. */
  | SurfaceHomeRequest;

/** What the work area shows, with the places its home is read from when it is a page. */
export type FocusSurface<E> =
  | { kind: 'windows' }
  | {
      kind: 'page';
      page: Page;
      /** The element inside the page that last held focus, or null. */
      lastFocused: E | null;
      /** Where focus rests on the page when nothing in it held focus, or null when none is drawn. */
      home: E | null;
    };

/** The facts read when a held request runs. */
export interface FocusNow<P, E> {
  focus: FocusFacts;
  current: { windowId: string } | null;
  /** Whether the window's terminal is drawn and can take focus now. */
  hasTerminal: (windowId: string) => boolean;
  /** Whether an element is still an input target ({@link isInputTarget}). */
  isUsable: (element: E) => boolean;
  /** Whether focus can go back to the button that opened something: {@link isInputTarget}, or a window control. */
  canGoBackTo: (element: E) => boolean;
  isOpen: (panel: P) => boolean;
  /**
   * The first button of what is asked in view, or null: Deny, or what leaves one that is over. Of
   * the request the focus belongs to while that is in view, else of the first one.
   */
  deny: E | null;
  /** The open panels, most recently focused first. */
  recentPanels: readonly P[];
  exitedCardShown: boolean;
  /** Whether the work area shows the form for the first window. */
  startFormShown: boolean;
  /** Reads the keyed places inside a screen's root. */
  tree: FocusTreeReader<E>;
  /** The root of `screen`, or null when it is not open. */
  rootOf: (screen: P) => E | null;
  surface: FocusSurface<E>;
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
 * Whether focus was dropped by the view: on the body, detached, not drawn or
 * inside an inert region. Unlike {@link isInputTarget}, a window control or a
 * disabled element still holds it, so a window vanishing never takes focus
 * from a button of another.
 */
export function hasFallen(focus: FocusFacts): boolean {
  return focusHold(focus) === 'fallen';
}

/**
 * What `request` comes to while the keyboard belongs to what yagura asks permission for, or to one
 * of those that is over. A window that went away then takes the focus nowhere else, whichever of
 * the two is heard first, nor does what was open over it once the button it came from is gone.
 *
 * @param asked where the focus goes from what is asked, or null when the keyboard is not there
 */
export function towardAsked<P, E>(
  request: FocusRequest<P, E>,
  asked: ModalOrigin<P, E> | null,
  focus: FocusFacts,
  isGone: (element: E) => boolean
): FocusRequest<P, E> {
  if (asked === null || !hasFallen(focus)) {
    return request;
  }
  const toAsked = { kind: 'after-approval', origin: asked, isStillAsked: true } as const;
  switch (request.kind) {
    case 'after-window-gone':
    case 'return-if-lost':
      return toAsked;
    case 'after-modal':
    case 'after-menu': {
      const { element } = request.origin;
      return element !== null && isGone(element) ? toAsked : request;
    }
    default:
      return request;
  }
}

/** Where a held request sends focus, decided from the facts of the moment it runs. */
export function resolveFocusRequest<P, E>(
  request: FocusRequest<P, E>,
  now: FocusNow<P, E>
): PanelReturn<P, E> {
  switch (request.kind) {
    case 'move':
      return { kind: 'move', move: request.move };
    case 'view':
      return resolveView(request, now);
    case 'kept': {
      if (!hasLostFocus(request.snapshot, now.focus)) {
        return moveTo({ kind: 'none' });
      }
      const element = keptFocusTarget(request.snapshot, now.tree);
      return element === null ? moveTo({ kind: 'none' }) : { kind: 'element', element };
    }
    case 'after-modal':
      return afterModal(request.subject, request.origin, now, now.canGoBackTo);
    case 'after-menu':
      return hasFallen(now.focus)
        ? afterModal(null, request.origin, now, now.canGoBackTo)
        : moveTo({ kind: 'none' });
    case 'after-approval':
      if (!hasFallen(now.focus)) {
        return moveTo({ kind: 'none' });
      }
      // The user was answering, so what they press next is not for a terminal.
      return request.isStillAsked && now.deny !== null
        ? { kind: 'element', element: now.deny }
        : afterModal(null, request.origin, now, now.canGoBackTo);
    case 'after-panel':
      return afterPanel(request.closing, request.origin, request.currentWindowId, now);
    case 'return-if-lost':
      return isInputTarget(now.focus)
        ? moveTo({ kind: 'none' })
        : windowsHome(terminalIfStillCurrent(request.currentWindowId, now), now);
    case 'after-window-gone':
      if (!hasFallen(now.focus)) {
        return moveTo({ kind: 'none' });
      }
      // The window was a tile there, and its neighbor is the map's home by now.
      if (now.surface.kind === 'page' && now.surface.page === 'map') {
        return surfaceHome(now);
      }
      return now.exitedCardShown ? moveTo({ kind: 'exited-card' }) : windowsHome(null, now);
    case 'surface-home':
      return surfaceHome(now);
  }
}

/**
 * The home of what the work area shows: over the windows, {@link windowsHome}
 * of the current window; on a page, the element last focused in it while it
 * can take focus, else the page's own home.
 */
function surfaceHome<P, E>(now: FocusNow<P, E>): PanelReturn<P, E> {
  const { surface } = now;
  if (surface.kind === 'windows') {
    return windowsHome(terminalIfStillCurrent(now.current?.windowId ?? null, now), now);
  }
  if (surface.lastFocused !== null && now.isUsable(surface.lastFocused)) {
    return { kind: 'element', element: surface.lastFocused };
  }
  // With no home drawn the terminal behind the page is still hidden, so focus stays.
  return surface.home === null
    ? moveTo({ kind: 'none' })
    : { kind: 'element', element: surface.home };
}

/**
 * After a modal dialog or a menu: back to where the user was, then the terminal of
 * the window it was about, the panel that held focus, the card of an ended
 * window, and last {@link windowsHome} of the window current when it opened.
 */
function afterModal<P, E>(
  subject: string | null,
  origin: ModalOrigin<P, E>,
  now: FocusNow<P, E>,
  isThere: (element: E) => boolean
): PanelReturn<P, E> {
  if (origin.element !== null && isThere(origin.element)) {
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
  return windowsHome(terminalIfStillCurrent(origin.currentWindowId, now), now);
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
  return windowsHome(terminalIfStillCurrent(openedWith, now), now);
}

type MoveReturn = Extract<PanelReturn<never, never>, { kind: 'move' }>;

function moveTo(move: ResolvedFocusMove): MoveReturn {
  return { kind: 'move', move };
}

/**
 * The home of the windows view, the one place it is decided: `terminal`, else
 * the form for the first window while none is open, else the start of the sidebar.
 */
function windowsHome(
  terminal: { kind: 'terminal'; windowId: string } | null,
  now: Pick<FocusNow<unknown, unknown>, 'startFormShown'>
): MoveReturn {
  if (terminal !== null) {
    return moveTo(terminal);
  }
  return moveTo(now.startFormShown ? { kind: 'start-form' } : { kind: 'sidebar-start' });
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
  /** Whether it sits inside an `inert` region, which takes no input and no focus. */
  inert: boolean;
  /** Whether it is one of a window's operation buttons, whose target can change under it. */
  onWindowControl: boolean;
}

/** The one reading of {@link FocusFacts}, so the predicates on it cannot disagree about a fact. */
function focusHold(focus: FocusFacts): 'fallen' | 'disabled' | 'window-control' | 'input' {
  if (focus.onBody || !focus.connected || !focus.rendered || focus.inert) {
    return 'fallen';
  }
  if (focus.disabled) {
    return 'disabled';
  }
  return focus.onWindowControl ? 'window-control' : 'input';
}

/**
 * Whether focus has somewhere to type into: a visible, enabled element that is
 * not a window control. A window control does not count because Space or Enter
 * on it would run the operation again, possibly on another window.
 */
export function isInputTarget(focus: FocusFacts): boolean {
  return focusHold(focus) === 'input';
}

/** Whether an element can take the focus back: {@link isInputTarget}, or a window control, whose window it names. */
export function canGoBackTo(focus: FocusFacts): boolean {
  const hold = focusHold(focus);
  return hold === 'input' || hold === 'window-control';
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

/**
 * Reads the keyed places of one screen as they are when a request runs. Every
 * lookup stays under the element it is given and never enters a nested scope.
 */
export interface FocusTreeReader<E> {
  /** The scope `value` under `parent` with no other scope between them, or null. */
  scope: (parent: E, value: string) => E | null;
  /** The element named `part` under `container`, outside any nested scope, or null. */
  part: (container: E, part: string) => E | null;
  /** The one place focus goes when it stays in `scope`, or null. */
  home: (scope: E) => E | null;
  /** The heading of a screen root or of a scope, or null. */
  heading: (container: E) => E | null;
  /** Whether `element` can take focus now ({@link isInputTarget}). */
  isUsable: (element: E) => boolean;
}

/** One step of the chain of scopes from a screen root in to the focused element. */
export interface KeptScopeStep {
  /** The scope's key, `<kind>:<id of the thing it shows>`. */
  value: string;
  /** The keys of the scopes under the same parent, in their order then, this one included. */
  siblings: readonly string[];
}

/** What the keeper writes down about the focused element right before an update. */
export interface KeptFocusSnapshot<E> {
  /** The screen root focus was in, or null when it was outside every root. */
  root: E | null;
  /** The chain of scopes from the root in to the element, outermost first. */
  scopes: readonly KeptScopeStep[];
  /** The element's part name in its innermost scope, or null. */
  part: string | null;
  /** Where a portalled menu holding focus returns it, or null when focus was not in one. */
  portalReturn: E | null;
}

/**
 * Whether an update dropped the focus written down in `snapshot`: focus was
 * inside a screen root then, and the active element now cannot take input (the
 * body, detached, not drawn, disabled or inert). Whether the element focus was
 * on is still usable does not matter, since a keyed reorder drops focus from an
 * element that stays usable. Focus on another usable element, a window control
 * included, was moved there by code on purpose, so it is not lost.
 */
export function hasLostFocus<E>(snapshot: KeptFocusSnapshot<E>, focus: FocusFacts): boolean {
  if (snapshot.root === null) {
    return false;
  }
  const hold = focusHold(focus);
  return hold === 'fallen' || hold === 'disabled';
}

/**
 * Where focus goes back to after an update dropped it, looking only inside the
 * snapshot's root: the place a portalled menu returns focus to; the element
 * with the same chain and part; then from the innermost scope out, the scope's
 * home while the scope is there, else the home of the first later sibling still
 * there, else of the nearest earlier one, siblings in their order before the
 * update; then the root's own home, as the root is the outermost scope; then
 * the root's heading; then `last`. Null when none can take focus.
 *
 * @param last where focus lands when nothing inside the root can take it, for
 * a caller whose root has no heading
 */
export function keptFocusTarget<E, L = never>(
  snapshot: KeptFocusSnapshot<E>,
  reader: FocusTreeReader<E>,
  last?: L
): E | L | null {
  if (snapshot.portalReturn !== null && reader.isUsable(snapshot.portalReturn)) {
    return snapshot.portalReturn;
  }
  const root = snapshot.root;
  if (root === null) {
    return last ?? null;
  }
  const values = snapshot.scopes.map((step) => step.value);
  if (snapshot.part !== null) {
    const container = walkScopes(reader, root, values);
    const same =
      container === null ? null : usableOrNull(reader, reader.part(container, snapshot.part));
    if (same !== null) {
      return same;
    }
  }
  for (let depth = snapshot.scopes.length - 1; depth >= 0; depth -= 1) {
    const step = snapshot.scopes[depth];
    const parent = walkScopes(reader, root, values.slice(0, depth));
    if (step === undefined || parent === null) {
      continue;
    }
    const home = homeNear(reader, parent, step);
    if (home !== null) {
      return home;
    }
  }
  return (
    usableOrNull(reader, reader.home(root)) ??
    usableOrNull(reader, reader.heading(root)) ??
    last ??
    null
  );
}

/**
 * The home for one step: the scope's own while it is there (it stays, so focus
 * stays in it or goes outward, never to a sibling), else the first sibling
 * still there, later ones first, then earlier ones nearest first.
 */
function homeNear<E>(reader: FocusTreeReader<E>, parent: E, step: KeptScopeStep): E | null {
  const own = reader.scope(parent, step.value);
  if (own !== null) {
    return usableOrNull(reader, reader.home(own));
  }
  const at = step.siblings.indexOf(step.value);
  const later = at < 0 ? [] : step.siblings.slice(at + 1);
  const earlier = at < 0 ? [] : step.siblings.slice(0, at).reverse();
  for (const value of [...later, ...earlier]) {
    const sibling = reader.scope(parent, value);
    const home = sibling === null ? null : usableOrNull(reader, reader.home(sibling));
    if (home !== null) {
      return home;
    }
  }
  return null;
}

/** A place inside a screen root, named by the chain of scopes to it. */
export type FocusPlace =
  /** The innermost scope's heading, or the screen's heading when `scopes` is empty. */
  | { kind: 'heading'; scopes: readonly string[] }
  /** The innermost scope's home, or the screen's home when `scopes` is empty. */
  | { kind: 'home'; scopes: readonly string[] }
  /** The element named `part` in the innermost scope. */
  | { kind: 'part'; scopes: readonly string[]; part: string };

/**
 * A screen opened at a named place. It goes to `target` when that is drawn and
 * usable, else to `landing`, a place surely drawn once the screen is. When the
 * target waits for a read (`awaitsRead`), the caller offers a
 * {@link ViewContinuationRequest} once the read finished. `generation` counts
 * the views of one screen, so a newer one ends an older one's continuation.
 */
export interface ViewRequest<P> {
  kind: 'view';
  screen: P;
  landing: FocusPlace;
  target: FocusPlace | null;
  awaitsRead: boolean;
  generation: number;
}

/** The element `place` names inside `root` as drawn now, whether or not it can take focus. */
export function findFocusPlace<E>(
  reader: FocusTreeReader<E>,
  root: E,
  place: FocusPlace
): E | null {
  const container = walkScopes(reader, root, place.scopes);
  if (container === null) {
    return null;
  }
  switch (place.kind) {
    case 'heading':
      return reader.heading(container);
    case 'home':
      return reader.home(container);
    case 'part':
      return reader.part(container, place.part);
  }
}

function resolveView<P, E>(request: ViewRequest<P>, now: FocusNow<P, E>): PanelReturn<P, E> {
  const root = now.rootOf(request.screen);
  if (root === null) {
    return moveTo({ kind: 'none' });
  }
  const target =
    request.target === null
      ? null
      : usableOrNull(now.tree, findFocusPlace(now.tree, root, request.target));
  const element = target ?? usableOrNull(now.tree, findFocusPlace(now.tree, root, request.landing));
  return element === null ? moveTo({ kind: 'none' }) : { kind: 'element', element };
}

/**
 * Whether a view moves on from its landing once its read finished: only while
 * focus is still on the landing (the user has not moved), no newer view of the
 * same screen came, and the target is there and usable. The target, or null
 * for nothing to do.
 */
export function viewContinuation<E>(input: {
  landedOn: E;
  focused: E | null;
  generation: number;
  latestGeneration: number;
  target: E | null;
  isUsable: (element: E) => boolean;
}): E | null {
  if (
    input.focused !== input.landedOn ||
    input.generation !== input.latestGeneration ||
    input.target === null ||
    !input.isUsable(input.target)
  ) {
    return null;
  }
  return input.target;
}

/** The second step of a {@link ViewRequest}, offered once the read its target waits for finished. */
export interface ViewContinuationRequest<P> {
  kind: 'view-continuation';
  screen: P;
  landing: FocusPlace;
  target: FocusPlace;
  generation: number;
}

/**
 * Where a view's continuation sends focus, from the facts when it runs; see
 * {@link viewContinuation}.
 *
 * @param facts.focused the element holding focus now, or null for the body
 * @param facts.latestGeneration the generation of the newest view of the same screen
 */
export function resolveViewContinuation<P, E>(
  request: ViewContinuationRequest<P>,
  now: FocusNow<P, E>,
  facts: { focused: E | null; latestGeneration: number }
): PanelReturn<P, E> {
  const root = now.rootOf(request.screen);
  const landedOn = root === null ? null : findFocusPlace(now.tree, root, request.landing);
  if (root === null || landedOn === null) {
    return moveTo({ kind: 'none' });
  }
  const next = viewContinuation({
    landedOn,
    focused: facts.focused,
    generation: request.generation,
    latestGeneration: facts.latestGeneration,
    target: findFocusPlace(now.tree, root, request.target),
    isUsable: (element) => now.tree.isUsable(element),
  });
  return next === null ? moveTo({ kind: 'none' }) : { kind: 'element', element: next };
}

function walkScopes<E>(reader: FocusTreeReader<E>, root: E, values: readonly string[]): E | null {
  let at: E | null = root;
  for (const value of values) {
    if (at === null) {
      return null;
    }
    at = reader.scope(at, value);
  }
  return at;
}

function usableOrNull<E>(reader: FocusTreeReader<E>, element: E | null): E | null {
  return element !== null && reader.isUsable(element) ? element : null;
}
