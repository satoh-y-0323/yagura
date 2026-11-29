/**
 * Where keyboard focus goes when it crosses the sidebar boundary, when a held
 * request is resolved against the facts of the moment it runs, and when a
 * requested move has to wait for the open modal dialogs to finish.
 */
import { describe, it, expect, vi } from 'vitest';

import {
  createPendingFocus,
  resolveFocusRequest,
  sidebarToggleMove,
  windowActivationMove,
  windowGoneFocusRequest,
  type FocusFacts,
  type FocusMove,
  type FocusNow,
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
  onWindowControl: false,
};

const TO_SIDEBAR_START = { kind: 'move', move: { kind: 'sidebar-start' } } as const;
const TO_EXITED_CARD = { kind: 'move', move: { kind: 'exited-card' } } as const;
const NO_MOVE = { kind: 'move', move: { kind: 'none' } } as const;

function toTerminalOf(window: { windowId: string }): PanelReturn<never, never> {
  return { kind: 'move', move: { kind: 'terminal', windowId: window.windowId } };
}

/** The facts read when a held request runs; every terminal is there unless overridden. */
function focusNow<P, E>(overrides: Partial<FocusNow<P, E>> = {}): FocusNow<P, E> {
  return {
    focus: KEPT,
    current: CURRENT,
    hasTerminal: () => true,
    isUsable: () => false,
    isOpen: () => false,
    recentPanels: [],
    exitedCardShown: false,
    ...overrides,
  };
}

describe('sidebarToggleMove', () => {
  it('goes to the current window terminal when focus is inside the sidebar', () => {
    expect(sidebarToggleMove(true, CURRENT, allShown)).toEqual({
      kind: 'terminal',
      windowId: CURRENT.windowId,
    });
    expect(sidebarToggleMove(true, OTHER, noneShown)).toEqual({
      kind: 'terminal',
      windowId: OTHER.windowId,
    });
  });

  it('does nothing from inside the sidebar when there is no current window', () => {
    expect(sidebarToggleMove(true, null, allShown)).toEqual({ kind: 'none' });
  });

  it('goes to the current window row when focus is outside the sidebar and the row is rendered', () => {
    const asked: string[] = [];
    const move: FocusMove = sidebarToggleMove(false, CURRENT, (windowId: string) => {
      asked.push(windowId);
      return true;
    });

    expect(move).toEqual({ kind: 'sidebar-row', windowId: CURRENT.windowId });
    expect(asked).toEqual([CURRENT.windowId]);
  });

  it('falls back to the start of the sidebar when the current row is not rendered', () => {
    expect(sidebarToggleMove(false, CURRENT, noneShown)).toEqual({ kind: 'sidebar-start' });
  });

  it('goes to the start of the sidebar when there is no current window', () => {
    expect(sidebarToggleMove(false, null, allShown)).toEqual({ kind: 'sidebar-start' });
  });

  it('answers the same for the same input however the calls are interleaved', () => {
    const outward = (): FocusMove => sidebarToggleMove(false, CURRENT, allShown);
    const inward = (): FocusMove => sidebarToggleMove(true, CURRENT, allShown);

    const first = outward();
    const back = inward();
    const again = outward();
    const backAgain = inward();
    const third = outward();

    expect(first).toEqual({ kind: 'sidebar-row', windowId: CURRENT.windowId });
    expect(again).toEqual(first);
    expect(third).toEqual(first);
    expect(back).toEqual({ kind: 'terminal', windowId: CURRENT.windowId });
    expect(backAgain).toEqual(back);
  });

  it('follows a change of the current window instead of a remembered one', () => {
    expect(sidebarToggleMove(false, CURRENT, allShown)).toEqual({
      kind: 'sidebar-row',
      windowId: CURRENT.windowId,
    });
    expect(sidebarToggleMove(false, OTHER, allShown)).toEqual({
      kind: 'sidebar-row',
      windowId: OTHER.windowId,
    });
    expect(sidebarToggleMove(true, OTHER, allShown)).toEqual({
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
  type Panel = 'chat' | 'plans' | 'settings';
  interface Element {
    id: string;
  }

  const insidePlans: Element = { id: 'plans-row' };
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
  }): PanelReturn<Panel, Element> {
    const usable = options.usable ?? [insidePlans, insideChat];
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
      })
    );
  }

  describe('the panel was opened from inside another panel', () => {
    it('goes back to that element while its panel is still open and the element is in the DOM', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'plans', element: insidePlans },
          closing: 'settings',
          open: ['plans', 'settings', 'chat'],
          recentPanels: ['settings', 'chat', 'plans'],
        })
      ).toEqual({ kind: 'element', element: insidePlans });
    });

    it('goes back to the element even when there is no current window', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'chat', element: insideChat },
          closing: 'plans',
          open: ['chat'],
          recentPanels: [],
          current: null,
        })
      ).toEqual({ kind: 'element', element: insideChat });
    });

    it('does not go back to an element of a panel that has closed since; the most recent other open panel takes over', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'plans', element: insidePlans },
          closing: 'settings',
          open: ['settings', 'chat'],
          recentPanels: ['settings', 'chat'],
        })
      ).toEqual({ kind: 'panel', panel: 'chat' });
    });

    it('does not go back to an element that has left the DOM', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'plans', element: insidePlans },
          closing: 'settings',
          open: ['plans', 'settings'],
          usable: [insideChat],
          recentPanels: ['settings'],
        })
      ).toEqual(toTerminalOf(CURRENT));
    });

    it('treats an origin inside the closing panel itself as not another panel', () => {
      expect(
        decide({
          origin: { kind: 'panel', panel: 'plans', element: insidePlans },
          closing: 'plans',
          open: ['plans', 'chat'],
          recentPanels: ['plans', 'chat'],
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
          closing: 'plans',
          open: ['plans', 'chat'],
          recentPanels: ['plans', 'chat'],
          current,
        })
      ).toEqual(expected);
    });
  });

  describe('the panel was opened from anywhere else (a rail button, the body)', () => {
    it('goes to the first panel of the focus order other than the closing one', () => {
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'plans',
          open: ['plans', 'chat', 'settings'],
          recentPanels: ['plans', 'chat', 'settings'],
        })
      ).toEqual({ kind: 'panel', panel: 'chat' });
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'chat',
          open: ['chat', 'settings', 'plans'],
          recentPanels: ['settings', 'chat', 'plans'],
        })
      ).toEqual({ kind: 'panel', panel: 'settings' });
    });

    it('goes back to the lower panel when two panels were stacked from the rail and the upper one closes', () => {
      // Chat was opened from the rail and focused; the rail click that opened
      // Plans moved focus out of Chat, which leaves Chat in the focus order.
      // Plans then took focus, so it heads the order.
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'plans',
          open: ['chat', 'plans'],
          recentPanels: ['plans', 'chat'],
        })
      ).toEqual({ kind: 'panel', panel: 'chat' });
    });

    it.each<[string, Panel[]]>([
      ['the focus order is empty', []],
      ['the focus order holds only the closing panel', ['plans']],
    ])(
      'falls back to the current window terminal, else the start of the sidebar, when %s',
      (_label, recentPanels) => {
        const open: Panel[] = ['plans', 'chat'];
        expect(decide({ origin: { kind: 'other' }, closing: 'plans', open, recentPanels })).toEqual(
          toTerminalOf(CURRENT)
        );
        expect(
          decide({ origin: { kind: 'other' }, closing: 'plans', open, recentPanels, current: null })
        ).toEqual(TO_SIDEBAR_START);
      }
    );

    it('follows the current window of the moment instead of a remembered one', () => {
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'plans',
          open: ['plans'],
          recentPanels: ['plans'],
          current: OTHER,
        })
      ).toEqual(toTerminalOf(OTHER));
    });

    it('goes to the start of the sidebar, not a terminal, when the window current at opening is no longer current', () => {
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'plans',
          open: ['plans'],
          recentPanels: ['plans'],
          current: OTHER,
          openedWith: CURRENT.windowId,
        })
      ).toEqual(TO_SIDEBAR_START);
    });

    it('goes to the start of the sidebar when the window current at opening is still current but its terminal is not there', () => {
      expect(
        decide({
          origin: { kind: 'other' },
          closing: 'plans',
          open: ['plans'],
          recentPanels: ['plans'],
          hasTerminal: (windowId: string) => windowId !== CURRENT.windowId,
        })
      ).toEqual(TO_SIDEBAR_START);
    });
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
  const rowOfGoneWindow: Element = { id: 'sidebar-row-gone' };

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
  }): PanelReturn<Panel, Element> {
    return resolveFocusRequest<Panel, Element>(
      { kind: 'after-modal', subject: options.subject, origin: options.origin },
      focusNow<Panel, Element>({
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

  it('goes to the terminal of the window the dialog was about when the element it opened from is not usable, such as a button of that window', () => {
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

  it('goes to the start of the sidebar, not the terminal of the window that came to the front, when the window current at opening is gone', () => {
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
  });

  it('goes to the terminal of the current window when it is the one current at opening, though the row focus was on has gone', () => {
    expect(
      decide({
        subject: null,
        origin: { element: rowOfGoneWindow, panel: null, currentWindowId: OTHER.windowId },
        current: OTHER,
        usable: [],
        open: [],
      })
    ).toEqual(toTerminalOf(OTHER));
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

  it('goes to the card of an ended window before the terminal of the current window', () => {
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

  it('goes to the panel that held focus when the dialog opened, once the element there is no longer usable', () => {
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
  function decide(focus: FocusFacts, exitedCardShown: boolean): PanelReturn<never, never> {
    return resolveFocusRequest<never, never>(
      { kind: 'after-window-gone' },
      focusNow<never, never>({ focus, exitedCardShown })
    );
  }

  it.each<[string, FocusFacts]>([
    ['focus is on the body', { ...KEPT, onBody: true }],
    [
      'the focused element has left the DOM, such as a menu portalled out of the window',
      { ...KEPT, connected: false },
    ],
    ['the focused element is no longer rendered', { ...KEPT, rendered: false }],
  ])(
    'goes to the card of the ended window when %s and the card is shown, else to the start of the sidebar',
    (_label, focus) => {
      expect(decide(focus, true)).toEqual(TO_EXITED_CARD);
      expect(decide(focus, false)).toEqual(TO_SIDEBAR_START);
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

  it('never sends focus to a terminal, whatever the facts', () => {
    const flags = [false, true];
    const terminals: PanelReturn<never, never>[] = [];
    for (const onBody of flags) {
      for (const connected of flags) {
        for (const rendered of flags) {
          for (const disabled of flags) {
            for (const onWindowControl of flags) {
              for (const exitedCardShown of flags) {
                const answer = decide(
                  { onBody, connected, rendered, disabled, onWindowControl },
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
