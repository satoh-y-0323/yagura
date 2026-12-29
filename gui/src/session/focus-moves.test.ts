/**
 * Where keyboard focus goes when it crosses the sidebar boundary, when a held
 * request is resolved against the facts of the moment it runs, and when a
 * requested move has to wait for the open modal dialogs to finish.
 */
import { describe, it, expect, vi } from 'vitest';

import type { Page } from './current-window';
import {
  createPendingFocus,
  hasLostFocus,
  keptFocusTarget,
  resolveFocusRequest,
  sidebarToggleMove,
  windowActivationMove,
  viewContinuation,
  towardAsked,
  windowGoneFocusRequest,
  type FocusFacts,
  type FocusMove,
  type FocusNow,
  type FocusRequest,
  type FocusTreeReader,
  type KeptFocusSnapshot,
  type ModalOrigin,
  type PanelOrigin,
  type PanelReturn,
} from './focus-moves';

const CURRENT: { windowId: string } = { windowId: 'w1-k3f9xa' };
const OTHER: { windowId: string } = { windowId: 'w2-p0d8qz' };

const allShown = (): boolean => true;
const noneShown = (): boolean => false;

/** Focus on a visible, enabled element that is not a window control. */
const KEPT: FocusFacts = {
  onBody: false,
  connected: true,
  rendered: true,
  disabled: false,
  inert: false,
  onWindowControl: false,
};

const TO_SIDEBAR_START = { kind: 'move', move: { kind: 'sidebar-start' } } as const;
const TO_EXITED_CARD = { kind: 'move', move: { kind: 'exited-card' } } as const;
const TO_START_FORM = { kind: 'move', move: { kind: 'start-form' } } as const;
const NO_MOVE = { kind: 'move', move: { kind: 'none' } } as const;

function toTerminalOf(window: { windowId: string }): PanelReturn<never, never> {
  return { kind: 'move', move: { kind: 'terminal', windowId: window.windowId } };
}

/** A tree with no screen root in it. */
function emptyTree<E>(): FocusTreeReader<E> {
  return {
    scope: () => null,
    part: () => null,
    home: () => null,
    heading: () => null,
    isUsable: () => false,
  };
}

/** The facts read when a held request runs; every terminal is there unless overridden. */
function focusNow<P, E>(overrides: Partial<FocusNow<P, E>> = {}): FocusNow<P, E> {
  return {
    focus: KEPT,
    current: CURRENT,
    hasTerminal: () => true,
    isUsable: () => false,
    canGoBackTo: () => false,
    isOpen: () => false,
    deny: null,
    recentPanels: [],
    exitedCardShown: false,
    startFormShown: false,
    tree: emptyTree<E>(),
    rootOf: () => null,
    surface: { kind: 'windows' },
    ...overrides,
  };
}

describe('sidebarToggleMove while the Settings page covers the windows', () => {
  it('goes between the sidebar and the page, never to a terminal', () => {
    expect(sidebarToggleMove(true, CURRENT, allShown, 'settings')).toEqual({
      kind: 'surface-home',
    });
    expect(sidebarToggleMove(true, null, allShown, 'settings')).toEqual({ kind: 'surface-home' });
    expect(sidebarToggleMove(false, CURRENT, allShown, 'settings')).toEqual({
      kind: 'sidebar-row',
      windowId: CURRENT.windowId,
    });
    expect(sidebarToggleMove(false, null, allShown, 'settings')).toEqual({ kind: 'sidebar-start' });
  });
});

describe('resolveFocusRequest: surface-home, the home of what the work area shows now', () => {
  const SURFACE_HOME = { kind: 'surface-home' } as const;
  const lastInPage = { id: 'last field' };
  const navItem = { id: 'selected section nav item' };

  it('goes to the current window terminal while the windows are shown', () => {
    expect(resolveFocusRequest(SURFACE_HOME, focusNow())).toEqual(toTerminalOf(CURRENT));
  });

  it('falls back to the start of the sidebar when the windows show no terminal to take it', () => {
    expect(resolveFocusRequest(SURFACE_HOME, focusNow({ current: null }))).toEqual(
      TO_SIDEBAR_START
    );
    expect(resolveFocusRequest(SURFACE_HOME, focusNow({ hasTerminal: () => false }))).toEqual(
      TO_SIDEBAR_START
    );
  });

  it('goes to the New window button while no window is open and the work area shows it', () => {
    expect(
      resolveFocusRequest(SURFACE_HOME, focusNow({ current: null, startFormShown: true }))
    ).toEqual(TO_START_FORM);
  });

  it('goes to the element last focused in the Settings page while it can take focus, not to a terminal', () => {
    const usable = (element: { id: string }): boolean => element === lastInPage;
    const now = focusNow<never, { id: string }>({
      isUsable: usable,
      tree: { ...emptyTree<{ id: string }>(), isUsable: usable },
      surface: { kind: 'page', page: 'settings', lastFocused: lastInPage, home: navItem },
    });

    expect(resolveFocusRequest(SURFACE_HOME, now)).toEqual({
      kind: 'element',
      element: lastInPage,
    });
  });

  it('falls back to the nav item of the selected section when the last element cannot take focus or there is none', () => {
    const unusable = focusNow<never, { id: string }>({
      isUsable: () => false,
      tree: { ...emptyTree<{ id: string }>(), isUsable: () => false },
      surface: { kind: 'page', page: 'settings', lastFocused: lastInPage, home: navItem },
    });
    const none = focusNow<never, { id: string }>({
      isUsable: () => true,
      tree: { ...emptyTree<{ id: string }>(), isUsable: () => true },
      surface: { kind: 'page', page: 'settings', lastFocused: null, home: navItem },
    });

    expect(resolveFocusRequest(SURFACE_HOME, unusable)).toEqual({
      kind: 'element',
      element: navItem,
    });
    expect(resolveFocusRequest(SURFACE_HOME, none)).toEqual({ kind: 'element', element: navItem });
  });
});

describe('sidebarToggleMove', () => {
  it('goes to the current window terminal when focus is inside the sidebar', () => {
    expect(sidebarToggleMove(true, CURRENT, allShown, 'windows')).toEqual({
      kind: 'terminal',
      windowId: CURRENT.windowId,
    });
    expect(sidebarToggleMove(true, OTHER, noneShown, 'windows')).toEqual({
      kind: 'terminal',
      windowId: OTHER.windowId,
    });
  });

  it('does nothing from inside the sidebar when there is no current window', () => {
    expect(sidebarToggleMove(true, null, allShown, 'windows')).toEqual({ kind: 'none' });
  });

  it('goes to the current window row when focus is outside the sidebar and the row is rendered', () => {
    const asked: string[] = [];
    const move = sidebarToggleMove(
      false,
      CURRENT,
      (windowId: string) => {
        asked.push(windowId);
        return true;
      },
      'windows'
    );

    expect(move).toEqual({ kind: 'sidebar-row', windowId: CURRENT.windowId });
    expect(asked).toEqual([CURRENT.windowId]);
  });

  it('falls back to the start of the sidebar when the current row is not rendered', () => {
    expect(sidebarToggleMove(false, CURRENT, noneShown, 'windows')).toEqual({
      kind: 'sidebar-start',
    });
  });

  it('goes to the start of the sidebar when there is no current window', () => {
    expect(sidebarToggleMove(false, null, allShown, 'windows')).toEqual({ kind: 'sidebar-start' });
  });

  it('follows a change of the current window instead of a remembered one', () => {
    expect(sidebarToggleMove(false, CURRENT, allShown, 'windows')).toEqual({
      kind: 'sidebar-row',
      windowId: CURRENT.windowId,
    });
    expect(sidebarToggleMove(false, OTHER, allShown, 'windows')).toEqual({
      kind: 'sidebar-row',
      windowId: OTHER.windowId,
    });
    expect(sidebarToggleMove(true, OTHER, allShown, 'windows')).toEqual({
      kind: 'terminal',
      windowId: OTHER.windowId,
    });
  });
});

/** A settle step the test releases by hand, so "after the view rendered" is observable. */
function manualSettle(): { settle: () => Promise<void>; release: () => void } {
  const resolvers: Array<() => void> = [];
  return {
    settle: () =>
      new Promise<void>((resolve) => {
        resolvers.push(resolve);
      }),
    release: () => {
      for (const resolve of resolvers.splice(0)) {
        resolve();
      }
    },
  };
}

/** Lets every continuation that is already runnable finish. */
function drain(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

/**
 * @param options.settle replaces the hand-released settle step
 * @param options.afterRun what `run` returns after recording the move
 */
function harness(
  initialModals = 0,
  options: { settle?: () => Promise<void>; afterRun?: () => Promise<void> } = {}
) {
  const state = { modals: initialModals };
  const ran: FocusMove[] = [];
  const gate = manualSettle();
  const pending = createPendingFocus({
    isModalOpen: (): boolean => state.modals > 0,
    settle: options.settle ?? gate.settle,
    resolve: (move: FocusMove): FocusMove => move,
    run: (move: FocusMove) => {
      ran.push(move);
      return options.afterRun?.();
    },
  });
  return { state, ran, gate, pending };
}

/** Records whether `settled()` has resolved, and what had run by then. */
function watchSettled(
  settled: Promise<void>,
  ran: readonly FocusMove[]
): { done: boolean; ranThen: FocusMove[] | null } {
  const watch: { done: boolean; ranThen: FocusMove[] | null } = { done: false, ranThen: null };
  void settled.then(() => {
    watch.done = true;
    watch.ranThen = [...ran];
  });
  return watch;
}

const TO_B: FocusMove = { kind: 'terminal', windowId: 'wB' };
const TO_C: FocusMove = { kind: 'terminal', windowId: 'wC' };
/** What a closing modal offers: the place its own rule sends focus back to. */
const BACK_TO_A: FocusMove = { kind: 'terminal', windowId: 'wA' };
const BACK_TO_SIDEBAR: FocusMove = { kind: 'sidebar-start' };

describe('createPendingFocus without an open modal', () => {
  it('runs the requested move once, and only after the view has settled', async () => {
    const { ran, gate, pending } = harness();

    pending.request(TO_B);
    const settled = watchSettled(pending.settled(), ran);
    await drain();
    expect(ran).toEqual([]);
    expect(settled.done).toBe(false);

    gate.release();
    await drain();
    expect(ran).toEqual([TO_B]);
    expect(settled.ranThen).toEqual([TO_B]);
  });

  it('does not run a move that already ran again when a modal closes later; only the new offer runs', async () => {
    const { ran, gate, pending } = harness();

    pending.request(TO_B);
    gate.release();
    await drain();
    pending.offer(BACK_TO_A);
    const settled = watchSettled(pending.settled(), ran);
    await drain();
    expect(settled.done).toBe(false);
    gate.release();
    await drain();

    expect(ran).toEqual([TO_B, BACK_TO_A]);
    expect(settled.ranThen).toEqual([TO_B, BACK_TO_A]);
  });

  it('does not settle until the promise the move returned has resolved', async () => {
    const finish = manualSettle();
    const { ran, gate, pending } = harness(0, { afterRun: finish.settle });

    pending.request(TO_B);
    const settled = watchSettled(pending.settled(), ran);
    gate.release();
    await drain();
    expect(ran).toEqual([TO_B]);
    expect(settled.done).toBe(false);

    finish.release();
    await drain();
    expect(settled.done).toBe(true);
  });

  it('settles instead of rejecting when the settle step of a started attempt rejects, and reports the failure once', async () => {
    const failure = new Error('render failed');
    const { ran, pending } = harness(0, {
      settle: () => Promise.reject(failure),
    });
    const reported = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      pending.request(TO_B);
      const settled = pending.settled();

      await expect(settled).resolves.toBeUndefined();
      expect(ran).toEqual([]);
      expect(reported).toHaveBeenCalledTimes(1);
      expect(reported.mock.calls[0]).toContain(failure);
    } finally {
      reported.mockRestore();
    }
  });
});

describe('createPendingFocus with a modal open', () => {
  it('holds the move while the modal stays open, however often a move is offered', async () => {
    const { state, ran, gate, pending } = harness(1);

    pending.request(TO_B);
    const settled = watchSettled(pending.settled(), ran);
    await drain();
    expect(settled.done).toBe(false);
    gate.release();
    await drain();
    expect(settled.done).toBe(true);
    pending.offer(BACK_TO_A);
    gate.release();
    await drain();

    expect(state.modals).toBe(1);
    expect(ran).toEqual([]);
  });

  it('runs the held move once when the last modal has closed, after the view has settled, and the offer does not replace it', async () => {
    const { state, ran, gate, pending } = harness(1);
    pending.request(TO_B);
    gate.release();
    await drain();

    state.modals = 0;
    pending.offer(BACK_TO_A);
    await drain();
    expect(ran).toEqual([]);

    gate.release();
    await drain();
    expect(ran).toEqual([TO_B]);
  });

  it('keeps holding until every open modal has closed, not just the first', async () => {
    const { state, ran, gate, pending } = harness(2);
    pending.request(TO_B);
    gate.release();
    await drain();

    state.modals = 1;
    pending.offer(BACK_TO_A);
    gate.release();
    await drain();
    expect(ran).toEqual([]);

    state.modals = 0;
    pending.offer(BACK_TO_SIDEBAR);
    gate.release();
    await drain();
    expect(ran).toEqual([TO_B]);
  });

  it('reads the modal state after the view has settled, so a dialog that opens meanwhile still holds it', async () => {
    const { state, ran, gate, pending } = harness(1);
    pending.request(TO_B);
    gate.release();
    await drain();

    state.modals = 0;
    pending.offer(BACK_TO_A);
    await drain();
    state.modals = 1;
    gate.release();
    await drain();
    expect(ran).toEqual([]);

    state.modals = 0;
    pending.offer(BACK_TO_SIDEBAR);
    gate.release();
    await drain();
    expect(ran).toEqual([TO_B]);
  });

  it('replaces a held move with the newest request instead of keeping the first or running both', async () => {
    const { state, ran, gate, pending } = harness(1);

    pending.request(TO_B);
    pending.request(TO_C);
    gate.release();
    await drain();
    expect(ran).toEqual([]);

    state.modals = 0;
    pending.offer(BACK_TO_A);
    gate.release();
    await drain();
    expect(ran).toEqual([TO_C]);
  });

  it('runs a request made after the modals closed at once, and never resurrects the older held move', async () => {
    const { state, ran, gate, pending } = harness(1);
    pending.request(TO_B);
    gate.release();
    await drain();

    state.modals = 0;
    pending.request(TO_C);
    gate.release();
    await drain();
    expect(ran).toEqual([TO_C]);

    pending.offer(BACK_TO_A);
    gate.release();
    await drain();
    expect(ran).toEqual([TO_C, BACK_TO_A]);
  });

  it('runs the offered move once the modal has closed and the view has settled when no move is held', async () => {
    const { state, ran, gate, pending } = harness(1);

    state.modals = 0;
    pending.offer(BACK_TO_A);
    await drain();
    expect(ran).toEqual([]);

    gate.release();
    await drain();
    expect(ran).toEqual([BACK_TO_A]);

    gate.release();
    await drain();
    expect(ran).toEqual([BACK_TO_A]);
  });

  it('keeps the offer of the modal that closed first when a second modal in the chain closes after it', async () => {
    const { state, ran, gate, pending } = harness(2);

    // The confirmation closes while the approval dialog that opened over it is still open.
    state.modals = 1;
    pending.offer(BACK_TO_A);
    gate.release();
    await drain();
    expect(ran).toEqual([]);

    // The approval dialog closes and offers its own place; the earlier offer still wins.
    state.modals = 0;
    pending.offer(BACK_TO_SIDEBAR);
    gate.release();
    await drain();
    expect(ran).toEqual([BACK_TO_A]);
  });

  it('resolves what is held once, right before running it, with the facts of that moment', async () => {
    const facts = { front: 'wA' };
    const log: string[] = [];
    const gate = manualSettle();
    const pending = createPendingFocus({
      isModalOpen: (): boolean => false,
      settle: gate.settle,
      resolve: (held: string): FocusMove => {
        log.push(`resolve:${held}`);
        return { kind: 'terminal', windowId: facts.front };
      },
      run: (move: FocusMove): void => {
        log.push(`run:${JSON.stringify(move)}`);
      },
    });

    pending.offer('window-gone');
    await drain();
    // The facts change after the offer and before the view has settled.
    facts.front = 'wB';
    expect(log).toEqual([]);

    gate.release();
    await drain();
    gate.release();
    await drain();
    expect(log).toEqual([
      'resolve:window-gone',
      `run:${JSON.stringify({ kind: 'terminal', windowId: 'wB' })}`,
    ]);
  });

  it('does not resolve while a modal is open, and resolves the held request with the facts after the last modal closed', async () => {
    const state = { modals: 1 };
    const facts = { front: 'wA' };
    const resolved: string[] = [];
    const ran: FocusMove[] = [];
    const gate = manualSettle();
    const pending = createPendingFocus({
      isModalOpen: (): boolean => state.modals > 0,
      settle: gate.settle,
      resolve: (held: string): FocusMove => {
        resolved.push(held);
        return { kind: 'terminal', windowId: facts.front };
      },
      run: (move: FocusMove): void => {
        ran.push(move);
      },
    });

    pending.request('closed-by-user');
    gate.release();
    await drain();
    pending.offer('modal-closed');
    gate.release();
    await drain();
    expect(resolved).toEqual([]);
    expect(ran).toEqual([]);

    facts.front = 'wB';
    state.modals = 0;
    pending.offer('modal-closed');
    gate.release();
    await drain();
    expect(resolved).toEqual(['closed-by-user']);
    expect(ran).toEqual([{ kind: 'terminal', windowId: 'wB' }]);
  });
});

describe('createPendingFocus against the browser restoring focus after a modal closes', () => {
  it('ends on the requested window when an approval dialog opens and closes right after the first modal', async () => {
    const modals = { open: 1 };
    let focused = 'wA';
    const restoreTarget = 'wA';
    const gate = manualSettle();
    const pending = createPendingFocus({
      isModalOpen: (): boolean => modals.open > 0,
      settle: gate.settle,
      resolve: (move: FocusMove): FocusMove => move,
      run: (move: FocusMove): void => {
        if (move.kind === 'terminal') {
          focused = move.windowId;
        }
      },
    });
    const closeModal = (): void => {
      modals.open -= 1;
      if (modals.open === 0) {
        focused = restoreTarget;
      }
    };

    // The add-window dialog is still open when the new window's move is requested.
    pending.request({ kind: 'terminal', windowId: 'wB' });
    gate.release();
    await drain();

    // It closes and the browser hands focus back to the window that had it.
    closeModal();
    pending.offer({ kind: 'terminal', windowId: restoreTarget });
    // The approval dialog opens before the view has settled.
    modals.open += 1;
    gate.release();
    await drain();
    expect(focused).toBe('wA');

    // The approval dialog closes; focus goes back to A again, then the held move runs.
    closeModal();
    pending.offer({ kind: 'terminal', windowId: restoreTarget });
    gate.release();
    await drain();

    expect(focused).toBe('wB');
  });
});

describe('resolveFocusRequest: after-panel, where focus goes when a panel closes', () => {
  type Panel = 'chat' | 'board' | 'settings';
  interface Element {
    id: string;
  }

  const insideBoard: Element = { id: 'board-row' };
  const insideChat: Element = { id: 'chat-input' };

  /**
   * The decision for closing `closing`, with the panels in `open` still open,
   * the elements in `usable` still usable, and `recentPanels` the open panels in
   * the order they last held focus (most recent first). `openedWith` is the
   * window current when the panel opened; it defaults to `current`.
   */
  function decide(options: {
    origin: PanelOrigin<Panel, Element>;
    closing: Panel;
    open: Panel[];
    usable?: Element[];
    recentPanels: Panel[];
    current?: { windowId: string } | null;
    openedWith?: string | null;
    hasTerminal?: (windowId: string) => boolean;
    startFormShown?: boolean;
  }): PanelReturn<Panel, Element> {
    const usable = options.usable ?? [insideBoard, insideChat];
    const current = options.current === undefined ? CURRENT : options.current;
    return resolveFocusRequest<Panel, Element>(
      {
        kind: 'after-panel',
        closing: options.closing,
        origin: options.origin,
        currentWindowId:
          options.openedWith === undefined ? (current?.windowId ?? null) : options.openedWith,
      },
      focusNow<Panel, Element>({
        current,
        isOpen: (panel: Panel) => options.open.includes(panel),
        isUsable: (element: Element) => usable.includes(element),
        recentPanels: options.recentPanels,
        hasTerminal: options.hasTerminal ?? ((): boolean => true),
        startFormShown: options.startFormShown ?? false,
      })
    );
  }

  describe('the panel was opened from inside another panel', () => {
    it('goes back to that element while its panel is still open and the element is in the DOM', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'board', element: insideBoard },
          closing: 'chat',
          open: ['board', 'chat'],
          recentPanels: ['chat', 'board'],
        })
      ).toEqual({ kind: 'element', element: insideBoard });
    });

    it('goes back to the element even when there is no current window', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'chat', element: insideChat },
          closing: 'board',
          open: ['chat'],
          recentPanels: [],
          current: null,
        })
      ).toEqual({ kind: 'element', element: insideChat });
    });

    it('does not go back to an element of a panel that has closed since; the most recent other open panel takes over', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'board', element: insideBoard },
          closing: 'chat',
          open: ['chat', 'settings'],
          recentPanels: ['chat', 'settings'],
        })
      ).toEqual({ kind: 'panel', panel: 'settings' });
    });

    it('does not go back to an element that has left the DOM', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'board', element: insideBoard },
          closing: 'chat',
          open: ['board', 'chat'],
          usable: [insideChat],
          recentPanels: ['chat'],
        })
      ).toEqual(toTerminalOf(CURRENT));
    });

    it('treats an origin inside the closing panel itself as not another panel', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'board', element: insideBoard },
          closing: 'board',
          open: ['board', 'chat'],
          recentPanels: ['board', 'chat'],
        })
      ).toEqual({ kind: 'panel', panel: 'chat' });
    });
  });

  describe('the panel was opened from a place yagura carries focus to (a terminal or a sidebar row)', () => {
    it.each<[string, { windowId: string } | null, PanelReturn<never, never>]>([
      ['to the terminal of the current window', CURRENT, toTerminalOf(CURRENT)],
      ['to the start of the sidebar without a current window', null, TO_SIDEBAR_START],
    ])('goes back %s, even when another panel is open', (_label, current, expected) => {
      expect(
        decide({
          origin: { kind: 'carried' },
          closing: 'board',
          open: ['board', 'chat'],
          recentPanels: ['board', 'chat'],
          current,
        })
      ).toEqual(expected);
    });
  });

  describe('the panel was opened from anywhere else (a button of the sidebar, the body)', () => {
    it('goes to the first panel of the focus order other than the closing one', () => {
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'board',
          open: ['board', 'chat'],
          recentPanels: ['board', 'chat'],
        })
      ).toEqual({ kind: 'panel', panel: 'chat' });
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'chat',
          open: ['chat', 'settings'],
          recentPanels: ['settings', 'chat'],
        })
      ).toEqual({ kind: 'panel', panel: 'settings' });
    });

    it.each<[string, Panel[]]>([
      ['the focus order is empty', []],
      ['the focus order holds only the closing panel', ['board']],
    ])(
      'falls back to the current window terminal, else the start of the sidebar, when %s',
      (_label, recentPanels) => {
        const open: Panel[] = ['board', 'chat'];
        expect(decide({ origin: { kind: 'other' }, closing: 'board', open, recentPanels })).toEqual(
          toTerminalOf(CURRENT)
        );
        expect(
          decide({ origin: { kind: 'other' }, closing: 'board', open, recentPanels, current: null })
        ).toEqual(TO_SIDEBAR_START);
      }
    );

    it('goes to the start of the sidebar, not a terminal, when the window current at opening is no longer current', () => {
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'board',
          open: ['board'],
          recentPanels: ['board'],
          current: OTHER,
          openedWith: CURRENT.windowId,
        })
      ).toEqual(TO_SIDEBAR_START);
    });

    it('goes to the start of the sidebar when the window current at opening is still current but its terminal is not there', () => {
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'board',
          open: ['board'],
          recentPanels: ['board'],
          hasTerminal: (windowId: string) => windowId !== CURRENT.windowId,
        })
      ).toEqual(TO_SIDEBAR_START);
    });

    it('goes to the New window button, not the sidebar, when Settings closes with no window open', () => {
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'settings',
          open: ['settings'],
          recentPanels: ['settings'],
          current: null,
          startFormShown: true,
        })
      ).toEqual(TO_START_FORM);
    });
  });
});

describe('resolveFocusRequest: after-approval, once what held the focus is no longer asked', () => {
  const field = { id: 'chat-input' };
  const origin: ModalOrigin<'chat', typeof field> = {
    element: field,
    panel: 'chat',
    currentWindowId: CURRENT.windowId,
  };
  const deny = { id: 'deny' };
  const decide = (
    focus: FocusFacts,
    isUsable: boolean,
    isStillAsked = false,
    isInView = true,
    isWindowControl = false
  ) =>
    resolveFocusRequest<'chat', typeof field>(
      { kind: 'after-approval', origin, isStillAsked },
      focusNow<'chat', typeof field>({
        deny: isInView ? deny : null,
        focus,
        current: CURRENT,
        isUsable: () => isUsable,
        canGoBackTo: () => isUsable || isWindowControl,
        hasTerminal: () => true,
      })
    );

  it('goes back to the button of a window it came from, which no other key would be meant for', () => {
    expect(decide({ ...KEPT, onBody: true }, false, false, true, true)).toEqual({
      kind: 'element',
      element: field,
    });
  });

  it('goes back to where it came from, else as after a modal dialog', () => {
    expect(decide({ ...KEPT, onBody: true }, true)).toEqual({ kind: 'element', element: field });
    expect(decide({ ...KEPT, onBody: true }, false)).toEqual(toTerminalOf(CURRENT));
  });

  it('goes to Deny of what is in view while it is only out of view', () => {
    const fallen = { ...KEPT, rendered: false };
    expect(decide(fallen, true, true)).toEqual({ kind: 'element', element: deny });
    expect(decide(fallen, true, true, false)).toEqual({ kind: 'element', element: field });
  });

  it('leaves the focus where the user has sent it meanwhile, a window control included', () => {
    for (const focus of [KEPT, { ...KEPT, onWindowControl: true }]) {
      expect(decide(focus, true)).toEqual({ kind: 'move', move: { kind: 'none' } });
      expect(decide(focus, true, true)).toEqual({ kind: 'move', move: { kind: 'none' } });
    }
  });
});

describe('towardAsked, while the keyboard belongs to what is asked', () => {
  const place = (id: string): ModalOrigin<'chat', { id: string }> => ({
    element: { id },
    panel: null,
    currentWindowId: CURRENT.windowId,
  });
  const asked = place('terminal');
  const FALLEN = { ...KEPT, onBody: true };
  const isGone = ({ id }: { id: string }) => id === 'deny';
  type Request = FocusRequest<'chat', { id: string }>;
  const TO_ASKED: Request = { kind: 'after-approval', origin: asked, isStillAsked: true };

  it.each<Request>([
    { kind: 'after-window-gone' },
    { kind: 'return-if-lost', currentWindowId: 'w2' },
    { kind: 'after-modal', subject: null, origin: place('deny') },
    { kind: 'after-menu', origin: place('deny') },
  ])('keeps it there for $kind', (request) => {
    expect(towardAsked(request, asked, FALLEN, isGone)).toEqual(TO_ASKED);
    // Nothing is asked where the keyboard was, or it is somewhere else by now.
    expect(towardAsked(request, null, FALLEN, isGone)).toBe(request);
    expect(towardAsked(request, asked, KEPT, isGone)).toBe(request);
  });

  it.each<Request>([
    { kind: 'after-modal', subject: null, origin: place('menu button') },
    { kind: 'move', move: { kind: 'terminal', windowId: 'w2' } },
    { kind: 'after-approval', origin: asked, isStillAsked: false },
  ])('leaves alone what the user chose: $kind', (request) => {
    expect(towardAsked(request, asked, FALLEN, isGone)).toBe(request);
  });
});

describe('resolveFocusRequest: after-modal, where focus goes when a modal dialog closes', () => {
  type Panel = 'chat' | 'plans';
  interface Element {
    id: string;
  }

  const windowButton: Element = { id: 'title-bar-interrupt' };
  const sidebarButton: Element = { id: 'sidebar-interrupt' };
  const terminalInput: Element = { id: 'terminal-input' };
  const chatInput: Element = { id: 'chat-input' };

  /**
   * The decision for a modal about `subject` that opened from `origin`, closing
   * while `current` is the current window, with the elements in `usable` still
   * usable and the panels in `open` still open.
   */
  function decide(options: {
    subject: string | null;
    origin: ModalOrigin<Panel, Element>;
    current: { windowId: string } | null;
    usable: Element[];
    open: Panel[];
    hasTerminal?: (windowId: string) => boolean;
    exitedCardShown?: boolean;
    /** What closed; a dialog when left out. */
    closed?: 'after-modal' | 'after-menu';
    focus?: FocusFacts;
    /** Drawn window controls, which focus goes back to though it cannot rest there. */
    controls?: Element[];
  }): PanelReturn<Panel, Element> {
    return resolveFocusRequest<Panel, Element>(
      options.closed === 'after-menu'
        ? { kind: 'after-menu', origin: options.origin }
        : { kind: 'after-modal', subject: options.subject, origin: options.origin },
      focusNow<Panel, Element>({
        focus: options.focus ?? KEPT,
        canGoBackTo: (element: Element) =>
          options.usable.includes(element) || options.controls?.includes(element) === true,
        current: options.current,
        isUsable: (element: Element) => options.usable.includes(element),
        isOpen: (panel: Panel) => options.open.includes(panel),
        hasTerminal: options.hasTerminal ?? ((): boolean => true),
        exitedCardShown: options.exitedCardShown ?? false,
      })
    );
  }

  it('goes back to the input target the user was on, even when the dialog was about the current window and its terminal is there', () => {
    expect(
      decide({
        subject: CURRENT.windowId,
        origin: { element: chatInput, panel: 'chat', currentWindowId: CURRENT.windowId },
        current: CURRENT,
        usable: [chatInput],
        open: ['chat'],
      })
    ).toEqual({ kind: 'element', element: chatInput });
  });

  it('goes back to the button of a window it was opened from', () => {
    expect(
      decide({
        subject: CURRENT.windowId,
        origin: { element: windowButton, panel: null, currentWindowId: CURRENT.windowId },
        current: CURRENT,
        usable: [],
        controls: [windowButton],
        open: [],
      })
    ).toEqual({ kind: 'element', element: windowButton });
  });

  it('after a menu: goes back to its button, else to the current window, unless the focus is somewhere already', () => {
    const closed = {
      subject: null,
      closed: 'after-menu',
      origin: { element: windowButton, panel: null, currentWindowId: CURRENT.windowId },
      current: CURRENT,
      usable: [],
      open: [],
    } as const;
    const fallen = { ...KEPT, onBody: true };
    expect(
      decide({ ...closed, usable: [], open: [], controls: [windowButton], focus: fallen })
    ).toEqual({ kind: 'element', element: windowButton });
    expect(decide({ ...closed, usable: [], open: [], focus: fallen })).toEqual(
      toTerminalOf(CURRENT)
    );
    expect(decide({ ...closed, usable: [], open: [], controls: [windowButton] })).toEqual({
      kind: 'move',
      move: { kind: 'none' },
    });
  });

  it('goes to the terminal of the window the dialog was about when the element it opened from is gone', () => {
    expect(
      decide({
        subject: CURRENT.windowId,
        origin: { element: windowButton, panel: 'chat', currentWindowId: CURRENT.windowId },
        current: CURRENT,
        usable: [],
        open: ['chat'],
      })
    ).toEqual(toTerminalOf(CURRENT));
  });

  it('goes back to where the user was when the window the dialog was about is not the front window', () => {
    expect(
      decide({
        subject: OTHER.windowId,
        origin: { element: sidebarButton, panel: 'chat', currentWindowId: CURRENT.windowId },
        current: CURRENT,
        usable: [sidebarButton],
        open: ['chat'],
      })
    ).toEqual({ kind: 'element', element: sidebarButton });
  });

  it.each<[string, { windowId: string } | null, string | null]>([
    ['while another window has come to the front', OTHER, CURRENT.windowId],
    ['when no window is left', null, null],
  ])(
    'goes to the start of the sidebar %s, once the window the dialog was about is gone and nothing else is usable',
    (_label, current, openedWith) => {
      expect(
        decide({
          subject: CURRENT.windowId,
          origin: { element: windowButton, panel: null, currentWindowId: openedWith },
          current,
          usable: [],
          open: [],
        })
      ).toEqual(TO_SIDEBAR_START);
    }
  );

  it('goes to the start of the sidebar, not the terminal of the window that came to the front, when the window current at opening is gone, even if the dialog was about that window', () => {
    // An approval opened while the user typed in A; A ended meanwhile and B came to the front.
    expect(
      decide({
        subject: null,
        origin: { element: terminalInput, panel: null, currentWindowId: CURRENT.windowId },
        current: OTHER,
        usable: [],
        open: [],
      })
    ).toEqual(TO_SIDEBAR_START);
    expect(
      decide({
        subject: OTHER.windowId,
        origin: { element: windowButton, panel: null, currentWindowId: CURRENT.windowId },
        current: OTHER,
        usable: [],
        open: [],
      })
    ).toEqual(TO_SIDEBAR_START);
  });

  it('skips the terminal of a window whose pane is there but not drawn', () => {
    const notDrawn = (windowId: string): boolean => windowId !== CURRENT.windowId;
    const fromOwnButton = {
      subject: CURRENT.windowId,
      origin: { element: windowButton, panel: null, currentWindowId: CURRENT.windowId },
      current: CURRENT,
      usable: [],
      open: [],
    };

    expect(decide({ ...fromOwnButton, hasTerminal: notDrawn })).toEqual(TO_SIDEBAR_START);
    expect(decide({ ...fromOwnButton, subject: null, hasTerminal: notDrawn })).toEqual(
      TO_SIDEBAR_START
    );
    expect(decide(fromOwnButton)).toEqual(toTerminalOf(CURRENT));
  });

  it('goes to the card of an ended window before the terminal of the current window, and to that terminal when the window is the one current at opening though the row focus was on has gone', () => {
    const fromGoneButton = {
      subject: null,
      origin: { element: sidebarButton, panel: null, currentWindowId: CURRENT.windowId },
      current: CURRENT,
      usable: [],
      open: [],
    };

    expect(decide({ ...fromGoneButton, exitedCardShown: true })).toEqual(TO_EXITED_CARD);
    expect(decide(fromGoneButton)).toEqual(toTerminalOf(CURRENT));
  });

  it('goes back to where the user was for a dialog about no window, such as an approval that opened while typing', () => {
    expect(
      decide({
        subject: null,
        origin: { element: terminalInput, panel: null, currentWindowId: CURRENT.windowId },
        current: CURRENT,
        usable: [terminalInput],
        open: [],
      })
    ).toEqual({ kind: 'element', element: terminalInput });
  });

  it('goes to the panel that held focus when the dialog opened, once the element there is no longer usable, even before the card of an ended window', () => {
    expect(
      decide({
        subject: null,
        origin: { element: sidebarButton, panel: 'chat', currentWindowId: CURRENT.windowId },
        current: CURRENT,
        usable: [],
        open: ['chat'],
      })
    ).toEqual({ kind: 'panel', panel: 'chat' });
    expect(
      decide({
        subject: null,
        origin: { element: null, panel: 'chat', currentWindowId: CURRENT.windowId },
        current: CURRENT,
        usable: [],
        open: ['chat'],
      })
    ).toEqual({ kind: 'panel', panel: 'chat' });
    expect(
      decide({
        subject: null,
        origin: { element: sidebarButton, panel: 'chat', currentWindowId: CURRENT.windowId },
        current: CURRENT,
        usable: [],
        open: ['chat'],
        exitedCardShown: true,
      })
    ).toEqual({ kind: 'panel', panel: 'chat' });
  });

  it.each<[string, { windowId: string } | null, PanelReturn<never, never>]>([
    ['to the terminal of the current window', CURRENT, toTerminalOf(CURRENT)],
    ['to the start of the sidebar without a current window', null, TO_SIDEBAR_START],
  ])('falls back %s when that panel has closed too', (_label, current, expected) => {
    expect(
      decide({
        subject: null,
        origin: {
          element: sidebarButton,
          panel: 'chat',
          currentWindowId: current?.windowId ?? null,
        },
        current,
        usable: [],
        open: ['plans'],
      })
    ).toEqual(expected);
  });
});

describe('windowActivationMove: where focus goes when a window is brought to the front', () => {
  it('goes to the terminal of the window the user chose', () => {
    expect(windowActivationMove({ byUser: true, target: 'wB', pressOnControl: false })).toEqual({
      kind: 'terminal',
      windowId: 'wB',
    });
  });

  it.each<[string, string | null]>([
    ['with a target window', 'wB'],
    ['without a target window', null],
  ])('leaves focus to a control the user pressed %s', (_label, target) => {
    expect(windowActivationMove({ byUser: true, target, pressOnControl: true })).toEqual({
      kind: 'none',
    });
  });

  it('does not move focus when the window came to the front without the user choosing it', () => {
    expect(windowActivationMove({ byUser: false, target: 'wB', pressOnControl: false })).toEqual({
      kind: 'none',
    });
  });

  it('returns focus only if it was lost when the user changed the front window without one target', () => {
    expect(windowActivationMove({ byUser: true, target: null, pressOnControl: false })).toEqual({
      kind: 'current-if-lost',
    });
  });
});

describe('resolveFocusRequest: return-if-lost, whether focus has to come back after the user changed the windows', () => {
  /** The decision for a request that held `heldWindowId`, run while `current` is the current window. */
  function decide(
    focus: FocusFacts,
    current: { windowId: string } | null,
    heldWindowId: string | null,
    hasTerminal: (windowId: string) => boolean = (): boolean => true
  ): PanelReturn<never, never> {
    return resolveFocusRequest<never, never>(
      { kind: 'return-if-lost', currentWindowId: heldWindowId },
      focusNow<never, never>({ focus, current, hasTerminal })
    );
  }

  it.each<[string, FocusFacts]>([
    ['focus is on the body', { ...KEPT, onBody: true }],
    ['the focused element has left the DOM', { ...KEPT, connected: false }],
    [
      'the focused element is no longer rendered, such as a minimized window terminal',
      { ...KEPT, rendered: false },
    ],
    [
      'the focused element is a window control, such as the tab bar minimize button',
      { ...KEPT, onWindowControl: true },
    ],
    ['the focused element is disabled', { ...KEPT, disabled: true }],
    [
      'the focused element is inside an inert region, such as the windows behind the Settings page',
      { ...KEPT, inert: true },
    ],
  ])(
    'returns to the terminal of the current window, else the start of the sidebar, when %s',
    (_label, focus) => {
      expect(decide(focus, CURRENT, CURRENT.windowId)).toEqual(toTerminalOf(CURRENT));
      expect(decide(focus, null, null)).toEqual(TO_SIDEBAR_START);
    }
  );

  it('leaves focus where it is on a visible, enabled element that is not a window control, such as a sidebar room button', () => {
    expect(decide(KEPT, CURRENT, CURRENT.windowId)).toEqual(NO_MOVE);
    expect(decide(KEPT, null, null)).toEqual(NO_MOVE);
  });

  it('goes to the start of the sidebar, not a terminal, when the current window changed since the request or its terminal is not there', () => {
    const lost: FocusFacts = { ...KEPT, onBody: true };

    expect(decide(lost, OTHER, CURRENT.windowId)).toEqual(TO_SIDEBAR_START);
    expect(decide(lost, CURRENT, CURRENT.windowId, () => false)).toEqual(TO_SIDEBAR_START);
  });
});

describe('resolveFocusRequest: after-window-gone, a window vanished without this GUI closing it', () => {
  function decide(
    focus: FocusFacts,
    exitedCardShown: boolean,
    startFormShown = false
  ): PanelReturn<never, never> {
    return resolveFocusRequest<never, never>(
      { kind: 'after-window-gone' },
      focusNow<never, never>({ focus, exitedCardShown, startFormShown })
    );
  }

  it.each<[string, FocusFacts]>([
    ['focus is on the body', { ...KEPT, onBody: true }],
    [
      'the focused element has left the DOM, such as a menu portalled out of the window',
      { ...KEPT, connected: false },
    ],
    ['the focused element is no longer rendered', { ...KEPT, rendered: false }],
    ['the focused element is inside an inert region', { ...KEPT, inert: true }],
  ])(
    'goes to the card of the ended window when %s and the card is shown, else to the New window button while no window is open, else to the start of the sidebar',
    (_label, focus) => {
      expect(decide(focus, true)).toEqual(TO_EXITED_CARD);
      expect(decide(focus, false)).toEqual(TO_SIDEBAR_START);
      expect(decide(focus, false, true)).toEqual(TO_START_FORM);
    }
  );

  it.each<[string, FocusFacts]>([
    ['an input target, such as the chat input', KEPT],
    ['an operation button of another window', { ...KEPT, onWindowControl: true }],
    ['a disabled element', { ...KEPT, disabled: true }],
  ])('leaves focus where it is on %s', (_label, focus) => {
    expect(decide(focus, true)).toEqual(NO_MOVE);
    expect(decide(focus, false)).toEqual(NO_MOVE);
  });

  const endedTile = { id: 'tile of the ended window' };
  const nextTile = { id: 'tile that took its place' };

  function decideOnPage(page: Page, focus: FocusFacts): PanelReturn<never, { id: string }> {
    return resolveFocusRequest<never, { id: string }>(
      { kind: 'after-window-gone' },
      focusNow<never, { id: string }>({
        focus,
        isUsable: (element) => element === nextTile,
        surface: { kind: 'page', page, lastFocused: endedTile, home: nextTile },
      })
    );
  }

  it('stays on the map when the tile that held focus went, on the tile that took its place', () => {
    expect(decideOnPage('map', { ...KEPT, connected: false })).toEqual({
      kind: 'element',
      element: nextTile,
    });
    expect(decideOnPage('map', KEPT)).toEqual(NO_MOVE);
  });

  it.each<Page>(['settings', 'board'])(
    'goes to the start of the sidebar beside the %s page, which shows no window',
    (page) => {
      expect(decideOnPage(page, { ...KEPT, connected: false })).toEqual(TO_SIDEBAR_START);
      expect(decideOnPage(page, KEPT)).toEqual(NO_MOVE);
    }
  );

  it('never sends focus to a terminal, whatever the facts', () => {
    const flags = [false, true];
    const terminals: PanelReturn<never, never>[] = [];
    for (const onBody of flags) {
      for (const connected of flags) {
        for (const rendered of flags) {
          for (const disabled of flags) {
            for (const inert of flags) {
              for (const onWindowControl of flags) {
                for (const exitedCardShown of flags) {
                  const answer = decide(
                    { onBody, connected, rendered, disabled, inert, onWindowControl },
                    exitedCardShown
                  );
                  if (answer.kind === 'move' && answer.move.kind === 'terminal') {
                    terminals.push(answer);
                  }
                }
              }
            }
          }
        }
      }
    }

    expect(terminals).toEqual([]);
  });
});

describe('windowGoneFocusRequest: what a vanished window asks of the focus', () => {
  it.each([false, true])(
    'asks, when this GUI closed it, to return focus only if it was lost, holding the window current after the close (a modal open: %s)',
    (modalOpen) => {
      expect(
        windowGoneFocusRequest({ goneByUser: true, currentWindowId: 'wD', modalOpen })
      ).toEqual({ via: 'request', request: { kind: 'return-if-lost', currentWindowId: 'wD' } });
    }
  );

  it('offers the after-window-gone return when it vanished on its own and no modal is open', () => {
    expect(
      windowGoneFocusRequest({ goneByUser: false, currentWindowId: 'wD', modalOpen: false })
    ).toEqual({ via: 'offer', request: { kind: 'after-window-gone' } });
  });

  it('asks nothing when it vanished on its own while a modal is open', () => {
    expect(
      windowGoneFocusRequest({ goneByUser: false, currentWindowId: 'wD', modalOpen: true })
    ).toBeNull();
  });
});

/** One element of a fake screen: a scope, a named part, a home, a heading, or plain. */
interface Node {
  id: string;
  scope?: string;
  part?: string;
  home?: boolean;
  heading?: boolean;
  /** False for an element that left the DOM, is disabled, or sits in an inert region. */
  usable?: boolean;
  children?: Node[];
}

function node(id: string, extra: Omit<Node, 'id'> = {}): Node {
  return { id, ...extra };
}

/** A scope with a home of its own, as a row, a card or a section draws it. */
function scope(value: string, children: Node[] = []): Node {
  return {
    id: value,
    scope: value,
    children: [node(`${value} home`, { home: true }), ...children],
  };
}

function isWithin(ancestor: Node, candidate: Node): boolean {
  return (
    ancestor === candidate || (ancestor.children ?? []).some((child) => isWithin(child, candidate))
  );
}

function homeOf(scopeNode: Node): Node {
  const found = scopeNode.children?.find((child) => child.home === true);
  if (found === undefined) {
    throw new Error(`${scopeNode.id} has no home`);
  }
  return found;
}

function screen(id: string, children: Node[], withHeading = true): Node {
  return {
    id,
    children: withHeading ? [node(`${id} heading`, { heading: true }), ...children] : children,
  };
}

/** The first match under `container`, never looking inside a nested scope. */
function nearest(container: Node, matches: (child: Node) => boolean): Node | null {
  for (const child of container.children ?? []) {
    if (matches(child)) {
      return child;
    }
    if (child.scope === undefined) {
      const inner = nearest(child, matches);
      if (inner !== null) {
        return inner;
      }
    }
  }
  return null;
}

const isUsableNode = (element: Node): boolean => element.usable !== false;

const TREE: FocusTreeReader<Node> = {
  scope: (parent, value) => nearest(parent, (child) => child.scope === value),
  part: (container, part) => nearest(container, (child) => child.part === part),
  home: (scopeNode) => nearest(scopeNode, (child) => child.home === true),
  heading: (container) => nearest(container, (child) => child.heading === true),
  isUsable: isUsableNode,
};

/**
 * What the keeper wrote down before the update: the root, the chain from the
 * outermost scope in with each step's siblings in their order then, and the part.
 */
function snapshotOf(
  root: Node | null,
  chain: Array<[string, string[]]>,
  part: string | null,
  portalReturn: Node | null = null
): KeptFocusSnapshot<Node> {
  return {
    root,
    scopes: chain.map(([value, siblings]) => ({ value, siblings })),
    part,
    portalReturn,
  };
}

const ROWS = ['role:r1', 'role:r2', 'role:r3', 'role:r4'];

function rolesScreen(rows: Node[]): Node {
  return screen('settings', [scope('section:roles', rows)]);
}

function focusOnRow(root: Node, row: string, part: string | null): KeptFocusSnapshot<Node> {
  return snapshotOf(
    root,
    [
      ['section:roles', ['section:roles']],
      [row, ROWS],
    ],
    part
  );
}

describe('keptFocusTarget: where focus goes back to after an update dropped it', () => {
  it('goes to the element with the same chain and part when a branch swapped it, such as Approve plan turning into its approved text or a select into a typed input', () => {
    const approvedText = node('approved text', { part: 'approve' });
    const plans = screen('board', [scope('plan:p1', [approvedText])]);
    expect(keptFocusTarget(snapshotOf(plans, [['plan:p1', ['plan:p1']]], 'approve'), TREE)).toBe(
      approvedText
    );

    const typedModel = node('typed model input', { part: 'model' });
    const roles = rolesScreen([scope('role:r1'), scope('role:r2', [typedModel])]);
    expect(keptFocusTarget(focusOnRow(roles, 'role:r2', 'model'), TREE)).toBe(typedModel);
  });

  it('goes to the home of the row when the row stays and only the part left it or can no longer take focus', () => {
    const row = scope('role:r2', [node('model', { part: 'model' })]);
    const roles = rolesScreen([scope('role:r1'), row, scope('role:r3')]);
    expect(keptFocusTarget(focusOnRow(roles, 'role:r2', 'remove'), TREE)).toBe(homeOf(row));

    const disabledRemove = node('remove', { part: 'remove', usable: false });
    const rowWithDisabled = scope('role:r2', [disabledRemove]);
    const again = rolesScreen([scope('role:r1'), rowWithDisabled, scope('role:r3')]);
    expect(keptFocusTarget(focusOnRow(again, 'role:r2', 'remove'), TREE)).toBe(
      homeOf(rowWithDisabled)
    );
  });

  it('goes to the next row that is still there, past every row that left in the same update, and only then to the nearest earlier one', () => {
    const r1 = scope('role:r1');
    const r4 = scope('role:r4');

    expect(keptFocusTarget(focusOnRow(rolesScreen([r1, r4]), 'role:r2', 'remove'), TREE)).toBe(
      homeOf(r4)
    );
    expect(keptFocusTarget(focusOnRow(rolesScreen([r1]), 'role:r2', 'remove'), TREE)).toBe(
      homeOf(r1)
    );
    const r2 = scope('role:r2');
    expect(keptFocusTarget(focusOnRow(rolesScreen([r1, r2]), 'role:r3', 'remove'), TREE)).toBe(
      homeOf(r2)
    );
  });

  it('takes the order of the rows from the snapshot, not from the rows drawn now', () => {
    const r1 = scope('role:r1');
    const r3 = scope('role:r3');
    const r4 = scope('role:r4');
    const reordered = rolesScreen([r4, r1, r3]);

    expect(keptFocusTarget(focusOnRow(reordered, 'role:r2', 'remove'), TREE)).toBe(homeOf(r3));
  });

  it('goes to the home of the enclosing scope when every row left, and to the screen heading when that scope left too', () => {
    const section = scope('section:roles');
    const empty = screen('settings', [section]);
    expect(keptFocusTarget(focusOnRow(empty, 'role:r2', 'remove'), TREE)).toBe(homeOf(section));

    const heading = node('settings heading', { heading: true });
    const bare: Node = { id: 'settings', children: [heading] };
    expect(keptFocusTarget(focusOnRow(bare, 'role:r2', 'remove'), TREE)).toBe(heading);
  });

  it('goes to the screen home before the screen heading when no scope is left, as the root is the outermost scope', () => {
    const heading = node('chat heading', { heading: true });
    const composer = node('chat composer', { home: true });
    const chat: Node = { id: 'chat', children: [heading, composer] };
    const onNotice = snapshotOf(chat, [['undelivered', ['undelivered']]], null);
    expect(keptFocusTarget(onNotice, TREE)).toBe(composer);

    const unusable: Node = {
      id: 'chat',
      children: [heading, node('chat composer', { home: true, usable: false })],
    };
    expect(keptFocusTarget({ ...onNotice, root: unusable }, TREE)).toBe(heading);
  });

  it('goes first to where a portalled menu returns focus, and follows the chain of that place when it is gone too', () => {
    const chain: Array<[string, string[]]> = [['room:general', ['room:general']]];
    // Without a part name only the return place itself can lead back to it.
    const unnamed = node('room switcher without a part name');
    const chat = screen('chat', [scope('room:general', [unnamed])]);
    expect(keptFocusTarget(snapshotOf(chat, chain, null, unnamed), TREE)).toBe(unnamed);

    const detached = node('room switcher (detached)', { part: 'switch-room', usable: false });
    const redrawn = node('room switcher (redrawn)', { part: 'switch-room' });
    const chatRedrawn = screen('chat', [scope('room:general', [redrawn])]);
    expect(keptFocusTarget(snapshotOf(chatRedrawn, chain, 'switch-room', detached), TREE)).toBe(
      redrawn
    );

    const room = scope('room:general');
    const chatWithoutSwitcher = screen('chat', [room]);
    expect(
      keptFocusTarget(snapshotOf(chatWithoutSwitcher, chain, 'switch-room', detached), TREE)
    ).toBe(homeOf(room));
  });

  it('gives the order the notice bar keeps when a card holding the keyboard leaves: the next card, the previous card, then the landing its caller passes', () => {
    const CARDS = ['notice:1', 'notice:2', 'notice:3'];
    const LAST_LANDING = 'the caller’s last landing';
    const closeOnSecond = (lane: Node): string | Node | null =>
      keptFocusTarget(snapshotOf(lane, [['notice:2', CARDS]], null), TREE, LAST_LANDING);
    const c1 = scope('notice:1');
    const c3 = scope('notice:3');

    expect(closeOnSecond(screen('lane', [c1, c3], false))).toBe(homeOf(c3));
    expect(closeOnSecond(screen('lane', [c1], false))).toBe(homeOf(c1));
    expect(closeOnSecond(screen('lane', [], false))).toBe(LAST_LANDING);
  });

  it('looks only inside the root of the snapshot, and gives nothing past its heading unless the caller passed a landing', () => {
    const kept = screen('settings', []);
    const queried: Node[] = [];
    const note = (container: Node): Node => {
      queried.push(container);
      return container;
    };
    const recording: FocusTreeReader<Node> = {
      scope: (parent, value) => TREE.scope(note(parent), value),
      part: (container, part) => TREE.part(note(container), part),
      home: (scopeNode) => TREE.home(note(scopeNode)),
      heading: (container) => TREE.heading(note(container)),
      isUsable: isUsableNode,
    };
    expect(keptFocusTarget(focusOnRow(kept, 'role:r2', 'remove'), recording)).toBe(
      kept.children?.[0]
    );
    expect(queried.filter((container) => !isWithin(kept, container))).toEqual([]);

    const headless = screen('settings', [], false);
    expect(keptFocusTarget(focusOnRow(headless, 'role:r2', 'remove'), TREE)).toBeNull();
    expect(keptFocusTarget(focusOnRow(headless, 'role:r2', 'remove'), TREE, 'landing')).toBe(
      'landing'
    );
  });
});

describe('hasLostFocus: whether an update dropped the focus the keeper wrote down', () => {
  const row = scope('role:r2', [node('remove', { part: 'remove' })]);
  const roles = rolesScreen([scope('role:r1'), row, scope('role:r3')]);
  const inRoot = focusOnRow(roles, 'role:r2', 'remove');

  it('counts focus on the body as lost even when the element it was on is still there and usable, as after a keyed reorder, and sends it back to that element', () => {
    const moved = node('moved name field', { part: 'name' });
    const reordered = rolesScreen([scope('role:r3'), scope('role:r2', [moved]), scope('role:r1')]);
    const snapshot = focusOnRow(reordered, 'role:r2', 'name');

    expect(hasLostFocus(snapshot, { ...KEPT, onBody: true })).toBe(true);
    expect(keptFocusTarget(snapshot, TREE)).toBe(moved);
  });

  it('does not count focus as lost when it is on another usable element, which some code moved it to on purpose', () => {
    expect(hasLostFocus(inRoot, KEPT)).toBe(false);
  });

  it.each<[string, FocusFacts]>([
    [
      'on the body, as when the element left or was disabled or made inert',
      { ...KEPT, onBody: true },
    ],
    ['on an element that left the DOM', { ...KEPT, connected: false }],
    [
      'still on the element that turned disabled, as Chromium leaves it',
      { ...KEPT, disabled: true },
    ],
    ['inside an inert region', { ...KEPT, inert: true }],
    ['on an element that is no longer drawn', { ...KEPT, rendered: false }],
  ])('counts focus as lost when the active element is %s', (_label, focus) => {
    expect(hasLostFocus(inRoot, focus)).toBe(true);
  });

  describe('with focus inside a portalled menu, written down as the place the menu returns focus to', () => {
    const switcher = node('room switcher');
    const chat = screen('chat', [scope('room:general', [switcher])]);
    const inMenu = snapshotOf(chat, [['room:general', ['room:general']]], null, switcher);

    it('counts focus as lost when the menu was taken away and focus is on the body, and sends it to that place', () => {
      expect(hasLostFocus(inMenu, { ...KEPT, onBody: true })).toBe(true);
      expect(keptFocusTarget(inMenu, TREE)).toBe(switcher);
    });

    it('does not count focus as lost while the menu is still open and one of its items has focus', () => {
      expect(hasLostFocus(inMenu, KEPT)).toBe(false);
    });
  });

  it('never counts focus as lost when it was outside every root when the snapshot was taken, whatever the facts now', () => {
    const outside = snapshotOf(null, [], null);
    const flags = [false, true];
    const lost: FocusFacts[] = [];
    for (const onBody of flags) {
      for (const connected of flags) {
        for (const rendered of flags) {
          for (const disabled of flags) {
            for (const inert of flags) {
              for (const onWindowControl of flags) {
                const focus = { onBody, connected, rendered, disabled, inert, onWindowControl };
                if (hasLostFocus(outside, focus)) {
                  lost.push(focus);
                }
              }
            }
          }
        }
      }
    }

    expect(lost).toEqual([]);
  });
});

type Screen = 'chat' | 'plans' | 'settings';

const SETTINGS_HEADING = node('settings heading', { heading: true });

function settingsWith(rows: Node[]): Node {
  return {
    id: 'settings',
    children: [SETTINGS_HEADING, scope('section:profiles', rows)],
  };
}

function nowWith(focus: FocusFacts, roots: Partial<Record<Screen, Node>>): FocusNow<Screen, Node> {
  return focusNow<Screen, Node>({
    focus,
    tree: TREE,
    rootOf: (screenId: Screen) => roots[screenId] ?? null,
    isUsable: isUsableNode,
  });
}

const HOW_TO_INSTALL: FocusRequest<Screen, Node> = {
  kind: 'view',
  screen: 'settings',
  landing: { kind: 'heading', scopes: [] },
  target: { kind: 'home', scopes: ['section:profiles', 'profile:codex'] },
  awaitsRead: true,
  generation: 1,
};

describe('resolveFocusRequest: kept, putting back focus an update dropped', () => {
  const field = node('name field', { part: 'name' });
  const roles = rolesScreen([scope('role:r1'), scope('role:r2', [field])]);
  const kept: FocusRequest<Screen, Node> = {
    kind: 'kept',
    snapshot: focusOnRow(roles, 'role:r2', 'name'),
  };

  it('does nothing when focus is no longer lost by the time it runs', () => {
    expect(resolveFocusRequest(kept, nowWith(KEPT, {}))).toEqual(NO_MOVE);
  });

  it('goes to where the keeper sends it when focus is still lost when it runs', () => {
    expect(resolveFocusRequest(kept, nowWith({ ...KEPT, onBody: true }, {}))).toEqual({
      kind: 'element',
      element: field,
    });
  });
});

describe('resolveFocusRequest: view, opening a screen at a named place', () => {
  it('goes to the target when it is drawn and usable now', () => {
    const codex = scope('profile:codex');
    const settings = settingsWith([scope('profile:claude'), codex]);

    expect(resolveFocusRequest(HOW_TO_INSTALL, nowWith(KEPT, { settings }))).toEqual({
      kind: 'element',
      element: homeOf(codex),
    });
  });

  it('lands on the landing place when there is no target, or it is not drawn yet, or it cannot take focus', () => {
    const toLanding = { kind: 'element', element: SETTINGS_HEADING };

    const notYet = settingsWith([]);
    expect(resolveFocusRequest(HOW_TO_INSTALL, nowWith(KEPT, { settings: notYet }))).toEqual(
      toLanding
    );

    const unusable: Node = {
      id: 'profile:codex',
      scope: 'profile:codex',
      children: [node('codex home', { home: true, usable: false })],
    };
    const drawnUnusable = settingsWith([unusable]);
    expect(resolveFocusRequest(HOW_TO_INSTALL, nowWith(KEPT, { settings: drawnUnusable }))).toEqual(
      toLanding
    );

    const noTarget: FocusRequest<Screen, Node> = { ...HOW_TO_INSTALL, target: null };
    const withCodex = settingsWith([scope('profile:codex')]);
    expect(resolveFocusRequest(noTarget, nowWith(KEPT, { settings: withCodex }))).toEqual(
      toLanding
    );
  });
});

interface ContinuationInput {
  landedOn: Node;
  focused: Node | null;
  generation: number;
  latestGeneration: number;
  target: Node | null;
  isUsable: (element: Node) => boolean;
}

describe('viewContinuation: whether a view moves on from its landing once the read has finished', () => {
  const landing = node('settings heading');
  const target = node('codex row home');
  const continuation = (overrides: Partial<ContinuationInput> = {}): Node | null =>
    viewContinuation<Node>({
      landedOn: landing,
      focused: landing,
      generation: 1,
      latestGeneration: 1,
      target,
      isUsable: isUsableNode,
      ...overrides,
    });

  it('moves to the target while focus is still on the landing, no newer view came, and the target is usable', () => {
    expect(continuation()).toBe(target);
  });

  it.each<[string, Partial<ContinuationInput>]>([
    ['the user moved focus away from the landing', { focused: node('a field') }],
    ['focus fell to the body', { focused: null }],
    ['a newer view of the same screen came', { latestGeneration: 2 }],
    ['the target is not there', { target: null }],
    ['the target cannot take focus', { target: node('disabled row', { usable: false }) }],
  ])('does nothing when %s', (_label, overrides) => {
    expect(continuation(overrides)).toBeNull();
  });
});

describe('createPendingFocus holding view and kept requests', () => {
  const field = node('name field', { part: 'name' });
  const roles = rolesScreen([scope('role:r1'), scope('role:r2', [field])]);
  const kept: FocusRequest<Screen, Node> = {
    kind: 'kept',
    snapshot: focusOnRow(roles, 'role:r2', 'name'),
  };

  /** A pending focus behind one open modal, resolving with the facts held in `facts`. */
  function viewHarness(initial: { focus: FocusFacts; settings: Node }) {
    const facts = { ...initial, modals: 1 };
    const ran: unknown[] = [];
    const gate = manualSettle();
    const pending = createPendingFocus({
      isModalOpen: (): boolean => facts.modals > 0,
      settle: gate.settle,
      resolve: (held: FocusRequest<Screen, Node>) =>
        resolveFocusRequest(held, nowWith(facts.focus, { settings: facts.settings })),
      run: (move: unknown): void => {
        ran.push(move);
      },
    });
    return { facts, ran, gate, pending };
  }

  it('lets a view win over a kept offered before it, keeps it against a kept offered after it, and resolves it with the facts after the modal closed', async () => {
    const { facts, ran, gate, pending } = viewHarness({
      focus: { ...KEPT, onBody: true },
      settings: settingsWith([]),
    });

    pending.offer(kept);
    pending.request(HOW_TO_INSTALL);
    pending.offer(kept);
    gate.release();
    await drain();
    expect(ran).toEqual([]);

    const codex = scope('profile:codex');
    facts.settings = settingsWith([codex]);
    facts.modals = 0;
    pending.offer(kept);
    gate.release();
    await drain();

    expect(ran).toEqual([{ kind: 'element', element: homeOf(codex) }]);
  });

  it('resolves a kept offered while a modal was open with the facts after it closed, doing nothing when focus came back to a usable element', async () => {
    const { facts, ran, gate, pending } = viewHarness({
      focus: { ...KEPT, onBody: true },
      settings: settingsWith([]),
    });

    pending.offer(kept);
    gate.release();
    await drain();
    expect(ran).toEqual([]);

    facts.focus = KEPT;
    facts.modals = 0;
    pending.offer(kept);
    gate.release();
    await drain();

    expect(ran).toEqual([NO_MOVE]);
  });
});
