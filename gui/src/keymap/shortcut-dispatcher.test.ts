/**
 * The single keydown entry point for shortcuts: what it stops, what it lets
 * through to the terminal and the inputs, and how it records a new chord.
 */
import { describe, expect, it } from 'vitest';

import { defaultKeysFor } from './default-keymap';
import type { ActionId, KeyMap } from './key-binding';
import type { KeyEventLike } from './key-chord';
import type { KeyboardPlatform } from './keyboard-platform';
import { bindingsOf, effectiveKeys } from './keymap-model';
import {
  createShortcutDispatcher,
  isActionPress,
  type KeydownLike,
  type KeyupLike,
  type TargetFacts,
} from './shortcut-dispatcher';

/** A key event whose preventDefault / stopPropagation calls are counted. */
interface Counted {
  prevented: () => number;
  stopped: () => number;
}

/** A keydown whose preventDefault / stopPropagation calls are counted. */
interface CountedKeydown extends Counted {
  event: KeydownLike;
}

/** The element every keydown targets unless a test names another. */
const DEFAULT_TARGET = { name: 'default target' };

interface KeydownInit {
  target?: object;
  key: string;
  code: string;
  ctrlKey?: boolean;
  altKey?: boolean;
  shiftKey?: boolean;
  metaKey?: boolean;
  isComposing?: boolean;
  keyCode?: number;
  repeat?: boolean;
}

function keydown(init: KeydownInit): CountedKeydown {
  let prevented = 0;
  let stopped = 0;
  const event: KeydownLike = {
    target: init.target ?? DEFAULT_TARGET,
    key: init.key,
    code: init.code,
    ctrlKey: init.ctrlKey ?? false,
    altKey: init.altKey ?? false,
    shiftKey: init.shiftKey ?? false,
    metaKey: init.metaKey ?? false,
    isComposing: init.isComposing ?? false,
    keyCode: init.keyCode ?? 0,
    repeat: init.repeat ?? false,
    preventDefault: (): void => {
      prevented += 1;
    },
    stopPropagation: (): void => {
      stopped += 1;
    },
  };
  return { event, prevented: () => prevented, stopped: () => stopped };
}

const WINDOWS_BINDINGS: KeyMap = bindingsOf(
  effectiveKeys(defaultKeysFor('windows'), {}, 'windows').keys
);
const MAC_BINDINGS: KeyMap = bindingsOf(effectiveKeys(defaultKeysFor('mac'), {}, 'mac').keys);

const CTRL_SHIFT_W: KeydownInit = {
  key: 'W',
  code: 'KeyW',
  ctrlKey: true,
  shiftKey: true,
  keyCode: 87,
};

interface KeyupInit {
  key: string;
  code: string;
  target?: object;
}

function keyup(init: KeyupInit): { event: KeyupLike; counted: Counted } {
  let prevented = 0;
  let stopped = 0;
  const event: KeyupLike = {
    key: init.key,
    code: init.code,
    target: init.target ?? DEFAULT_TARGET,
    preventDefault: (): void => {
      prevented += 1;
    },
    stopPropagation: (): void => {
      stopped += 1;
    },
  };
  return { event, counted: { prevented: () => prevented, stopped: () => stopped } };
}

interface Harness {
  handle: (init: KeydownInit) => CountedKeydown;
  release: (init: KeyupInit) => Counted;
  blur: () => void;
  runs: ActionId[];
  dispatcher: ReturnType<typeof createShortcutDispatcher>;
  setBindings: (next: KeyMap) => void;
  setModal: (open: boolean) => void;
  /** Where each target sits; a target missing here is on the page (null). */
  places: Map<object, object>;
  terminalInputs: Set<object>;
  /** What each target is; a target missing here is an element no key acts on. */
  facts: Map<object, TargetFacts>;
}

/** The facts of an element on which neither Enter nor Space acts. */
const INERT_FACTS: TargetFacts = {
  tagName: 'div',
  role: null,
  type: null,
  inForm: false,
  hasHref: false,
  enterActs: false,
  isTerminalInput: false,
  isContentEditable: false,
};

function harness(
  initial: KeyMap = WINDOWS_BINDINGS,
  platform: KeyboardPlatform = 'windows'
): Harness {
  let bindings = initial;
  let modal = false;
  const runs: ActionId[] = [];
  const places = new Map<object, object>();
  const terminalInputs = new Set<object>();
  const facts = new Map<object, TargetFacts>();
  const dispatcher = createShortcutDispatcher({
    bindings: (): KeyMap => bindings,
    isModalOpen: (): boolean => modal,
    run: (action: ActionId): void => {
      runs.push(action);
    },
    platform,
    isTerminalInput: (target: unknown): boolean =>
      typeof target === 'object' && target !== null && terminalInputs.has(target),
    placeOf: (target: unknown): unknown =>
      typeof target === 'object' && target !== null ? (places.get(target) ?? null) : null,
    targetFactsOf: (target: unknown): TargetFacts =>
      typeof target === 'object' && target !== null
        ? (facts.get(target) ?? INERT_FACTS)
        : INERT_FACTS,
  });
  return {
    handle: (init: KeydownInit): CountedKeydown => {
      const counted = keydown(init);
      dispatcher.handleKeydown(counted.event);
      return counted;
    },
    release: (init: KeyupInit): Counted => {
      const { event, counted } = keyup(init);
      dispatcher.handleKeyup(event);
      return counted;
    },
    blur: (): void => {
      dispatcher.handleBlur();
    },
    runs,
    dispatcher,
    setBindings: (next: KeyMap): void => {
      bindings = next;
    },
    setModal: (open: boolean): void => {
      modal = open;
    },
    places,
    terminalInputs,
    facts,
  };
}

function expectUntouched(counted: Counted, label?: string): void {
  expect(counted.prevented(), label).toBe(0);
  expect(counted.stopped(), label).toBe(0);
}

function expectDropped(counted: Counted, label?: string): void {
  expect(counted.prevented(), label).toBe(1);
  expect(counted.stopped(), label).toBe(1);
}

describe('a matching keydown', () => {
  it('is stopped once in both ways and runs its action once', () => {
    const h = harness();
    const counted = h.handle(CTRL_SHIFT_W);
    expect(counted.prevented()).toBe(1);
    expect(counted.stopped()).toBe(1);
    const expected: ActionId[] = ['close-window'];
    expect(h.runs).toEqual(expected);
  });

  it('runs the action the binding names, not a fixed one', () => {
    const h = harness();
    h.handle({ key: 'F', code: 'KeyF', ctrlKey: true, shiftKey: true, keyCode: 70 });
    h.handle({ key: 'B', code: 'KeyB', ctrlKey: true, shiftKey: true, keyCode: 66 });
    h.handle({ key: 'S', code: 'KeyS', ctrlKey: true, shiftKey: true, keyCode: 83 });
    const expected: ActionId[] = ['focus-next-window', 'focus-previous-window', 'toggle-settings'];
    expect(h.runs).toEqual(expected);
  });

  it('matches the letter whether or not the layout reports it upper-cased', () => {
    const h = harness();
    h.handle({ ...CTRL_SHIFT_W, key: 'w' });
    const expected: ActionId[] = ['close-window'];
    expect(h.runs).toEqual(expected);
  });
});

describe('a keydown that matches nothing', () => {
  it.each<[string, KeydownInit]>([
    ['a plain letter', { key: 'a', code: 'KeyA', keyCode: 65 }],
    ['Escape inside a window', { key: 'Escape', code: 'Escape', keyCode: 27 }],
    [
      'Shift+Enter (converted for the terminal, not a shortcut)',
      { key: 'Enter', code: 'Enter', shiftKey: true, keyCode: 13 },
    ],
    [
      'Ctrl+V (pasted by the terminal, not a shortcut)',
      { key: 'v', code: 'KeyV', ctrlKey: true, keyCode: 86 },
    ],
    ['a bound chord with an extra modifier', { ...CTRL_SHIFT_W, altKey: true }],
    ['a modifier key alone', { key: 'Control', code: 'ControlLeft', ctrlKey: true, keyCode: 17 }],
  ])('flows on untouched: %s', (_name, init) => {
    const h = harness();
    expectUntouched(h.handle(init));
    expect(h.runs).toEqual([]);
  });
});

describe('input method composition', () => {
  it('leaves a keydown that is part of a composition alone, even a bound chord with Ctrl', () => {
    const h = harness();
    expectUntouched(h.handle({ ...CTRL_SHIFT_W, isComposing: true }));
    expect(h.runs).toEqual([]);

    const control = h.handle(CTRL_SHIFT_W);
    expect(control.prevented()).toBe(1);
  });

  it('keeps the menu of macOS from a bound chord with Cmd meanwhile, and runs nothing', () => {
    const h = harness(MAC_BINDINGS, 'mac');
    const pressed = h.handle({
      key: 'h',
      code: 'KeyH',
      metaKey: true,
      shiftKey: true,
      isComposing: true,
    });
    expect(pressed.prevented()).toBe(1);
    expect(pressed.stopped()).toBe(0);
    expect(h.runs).toEqual([]);
  });

  it('treats keyCode 229 without Ctrl or Meta as composing, even when the key would match', () => {
    const shiftTab: KeyMap = new Map<string, ActionId>([['Shift+Tab', 'focus-previous-window']]);
    const h = harness(shiftTab);
    expectUntouched(h.handle({ key: 'Process', code: 'Tab', shiftKey: true, keyCode: 229 }));
    expect(h.runs).toEqual([]);

    const control = h.handle({ key: 'Tab', code: 'Tab', shiftKey: true, keyCode: 9 });
    expect(control.prevented()).toBe(1);
    const expected: ActionId[] = ['focus-previous-window'];
    expect(h.runs).toEqual(expected);
  });

  it('matches keyCode 229 with Ctrl by the physical key, so the default Ctrl+Shift+J works with the input method on', () => {
    const h = harness();
    const counted = h.handle({
      key: 'Process',
      code: 'KeyJ',
      ctrlKey: true,
      shiftKey: true,
      keyCode: 229,
    });
    expect(counted.prevented()).toBe(1);
    expect(counted.stopped()).toBe(1);
    const expected: ActionId[] = ['focus-next-attention'];
    expect(h.runs).toEqual(expected);
  });

  it('matches keyCode 229 with Meta by the physical key', () => {
    const h = harness(MAC_BINDINGS, 'mac');
    const counted = h.handle({
      key: 'Process',
      code: 'KeyA',
      shiftKey: true,
      metaKey: true,
      keyCode: 229,
    });
    expect(counted.prevented()).toBe(1);
    const expected: ActionId[] = ['focus-next-attention'];
    expect(h.runs).toEqual(expected);
  });
});

describe('keys the input method owns (measured on Windows and macOS, 2026-09-29)', () => {
  const ESCAPE_AND_ENTER: KeyMap = new Map<string, ActionId>([
    ['Escape', 'close-window'],
    ['Enter', 'toggle-settings'],
  ]);

  it.each<[string, KeydownInit]>([
    ['Process 229 true', { key: 'Process', code: 'Escape', keyCode: 229, isComposing: true }],
    ['Escape 229 true', { key: 'Escape', code: 'Escape', keyCode: 229, isComposing: true }],
    ['Escape 229 false', { key: 'Escape', code: 'Escape', keyCode: 229 }],
    ['Enter 229 false', { key: 'Enter', code: 'Enter', keyCode: 229 }],
  ])('leaves %s alone even when the chord is bound', (_label, init) => {
    const h = harness(ESCAPE_AND_ENTER);
    expectUntouched(h.handle(init));
    expect(h.runs).toEqual([]);
  });

  it('still runs the same bound keys when the user presses them (Escape 27 false, Enter 13 false)', () => {
    const h = harness(ESCAPE_AND_ENTER);
    h.handle({ key: 'Escape', code: 'Escape', keyCode: 27 });
    h.handle({ key: 'Enter', code: 'Enter', keyCode: 13 });
    const expected: ActionId[] = ['close-window', 'toggle-settings'];
    expect(h.runs).toEqual(expected);
  });

  it('cancels a reload key even when it is an IME key, and still lets it reach the CLI', () => {
    const h = harness();
    const composing = h.handle({ key: 'r', code: 'KeyR', ctrlKey: true, isComposing: true });
    expect(composing.prevented()).toBe(1);
    expect(composing.stopped()).toBe(0);
    const f5 = h.handle({ key: 'F5', code: 'F5', keyCode: 229, isComposing: true });
    expect(f5.prevented()).toBe(1);
    expect(f5.stopped()).toBe(0);
    const mac = harness(MAC_BINDINGS, 'mac');
    const macReload = mac.handle({ key: 'r', code: 'KeyR', metaKey: true, isComposing: true });
    expect(macReload.prevented()).toBe(1);
    expect(macReload.stopped()).toBe(0);
  });
});

describe('a key the engine gave no name (Linux WebKitGTK)', () => {
  it('runs focus-previous-window for Ctrl+Shift+Tab reported as Unidentified with code Tab', () => {
    const bound: KeyMap = new Map<string, ActionId>([['Ctrl+Shift+Tab', 'focus-previous-window']]);
    const h = harness(bound, 'linux');
    const counted = h.handle({
      key: 'Unidentified',
      code: 'Tab',
      ctrlKey: true,
      shiftKey: true,
      keyCode: 9,
    });
    expect(counted.prevented()).toBe(1);
    expect(counted.stopped()).toBe(1);
    const expected: ActionId[] = ['focus-previous-window'];
    expect(h.runs).toEqual(expected);
  });

  it('records Ctrl+Shift+Tab reported as Unidentified', () => {
    const h = harness(WINDOWS_BINDINGS, 'linux');
    const results: Array<string | null> = [];
    h.dispatcher.beginRecording((chord) => {
      results.push(chord);
    });
    h.handle({ key: 'Unidentified', code: 'Tab', ctrlKey: true, shiftKey: true, keyCode: 9 });
    expect(results).toEqual(['Ctrl+Shift+Tab']);
  });
});

describe('a key held down', () => {
  it('stops the repeated keydown of a bound chord without running the action again', () => {
    const h = harness();
    const first = h.handle(CTRL_SHIFT_W);
    const repeated = h.handle({ ...CTRL_SHIFT_W, repeat: true });
    expect(first.prevented()).toBe(1);
    expect(repeated.prevented()).toBe(1);
    expect(repeated.stopped()).toBe(1);
    const expected: ActionId[] = ['close-window'];
    expect(h.runs).toEqual(expected);
  });
});

describe('a press belongs to where it started', () => {
  const A = { name: 'A' };
  const B = { name: 'B' };
  const C = { name: 'C' };
  const TERMINAL = { name: 'terminal input' };
  const D = { name: 'place D' };
  const D1 = { name: 'place D1' };
  const D2 = { name: 'place D2' };
  const P1 = { name: 'place P1' };
  const P2 = { name: 'place P2' };

  const ENTER: KeydownInit = { key: 'Enter', code: 'Enter', keyCode: 13 };
  const ENTER_UP: KeyupInit = { key: 'Enter', code: 'Enter' };
  const TAB: KeydownInit = { key: 'Tab', code: 'Tab', keyCode: 9 };
  const ARROW_DOWN: KeydownInit = { key: 'ArrowDown', code: 'ArrowDown', keyCode: 40 };

  it('reaches the element it started on, and so does its keyup', () => {
    const h = harness();
    expectUntouched(h.handle({ ...ENTER, target: A }), 'start');
    expectUntouched(h.handle({ ...ENTER, target: A, repeat: true }), 'repeat on A');
    expectUntouched(h.release({ ...ENTER_UP, target: A }), 'keyup on A');
    expect(h.runs).toEqual([]);
  });

  it.each<[string, boolean, KeyMap]>([
    ['with no dialog and Enter unbound', false, WINDOWS_BINDINGS],
    ['with a modal dialog open', true, WINDOWS_BINDINGS],
    [
      'with Enter bound to an action',
      false,
      new Map<string, ActionId>([['Enter', 'toggle-settings']]),
    ],
  ])(
    'drops the repeat that moved to another element %s, and every repeat after it',
    (_label, modal, bindings) => {
      const h = harness(bindings);
      if (modal) h.places.set(B, D);
      h.setModal(modal);
      h.handle({ ...ENTER, target: A });
      const runsAfterStart = [...h.runs];
      expectDropped(h.handle({ ...ENTER, target: B, repeat: true }), 'repeat on B');
      expectDropped(h.handle({ ...ENTER, target: B, repeat: true }), 'next repeat on B');
      expect(h.runs).toEqual(runsAfterStart);
    }
  );

  it('keeps dropping when the repeat comes back, drops its keyup, and then takes a repeat as a new press', () => {
    const h = harness();
    h.handle({ ...ENTER, target: A });
    expectDropped(h.handle({ ...ENTER, target: B, repeat: true }), 'repeat on B');
    expectDropped(h.handle({ ...ENTER, target: A, repeat: true }), 'repeat back on A');
    // Only the key's own keyup, a blur, or a new press of it ends the press.
    expectUntouched(h.release({ key: 'Meta', code: 'MetaLeft', target: A }), 'Meta keyup');
    expectDropped(h.handle({ ...ENTER, target: A, repeat: true }), 'repeat after a Meta keyup');
    expectDropped(h.release({ ...ENTER_UP, target: A }), 'keyup of the dropped press');
    expectUntouched(
      h.handle({ ...ENTER, target: B, repeat: true }),
      'repeat with no press recorded'
    );
    expect(h.runs).toEqual([]);
  });

  it('starts a new press on a keydown that is not a repeat, even without a keyup in between', () => {
    const h = harness();
    h.handle({ ...ENTER, target: A });
    expectUntouched(h.handle({ ...ENTER, target: B }), 'new press on B');
    expectUntouched(h.handle({ ...ENTER, target: B, repeat: true }), 'repeat on B');
    expectDropped(h.handle({ ...ENTER, target: C, repeat: true }), 'repeat on C');
    expectUntouched(h.handle({ ...ENTER, target: C }), 'new press after a dropped one');
  });

  it.each<[string, KeydownInit]>([
    ['Tab', TAB],
    ['ArrowDown', ARROW_DOWN],
  ])('drops a held %s whose repeat crossed into another place', (_label, init) => {
    const intoDialog = harness();
    intoDialog.places.set(B, D);
    intoDialog.places.set(C, D);
    intoDialog.handle({ ...init, target: A });
    expectDropped(intoDialog.handle({ ...init, target: B, repeat: true }), 'page to dialog');
    expectDropped(
      intoDialog.handle({ ...init, target: C, repeat: true }),
      'within the dialog after'
    );

    const outOfDialog = harness();
    outOfDialog.places.set(B, D);
    outOfDialog.handle({ ...init, target: B });
    expectDropped(outOfDialog.handle({ ...init, target: A, repeat: true }), 'dialog to page');

    const betweenDialogs = harness();
    betweenDialogs.places.set(B, D1);
    betweenDialogs.places.set(C, D2);
    betweenDialogs.handle({ ...init, target: B });
    expectDropped(betweenDialogs.handle({ ...init, target: C, repeat: true }), 'dialog to dialog');
  });

  it.each<[string, KeydownInit]>([
    ['ArrowUp', { key: 'ArrowUp', code: 'ArrowUp', keyCode: 38 }],
    ['ArrowDown', ARROW_DOWN],
    ['ArrowLeft', { key: 'ArrowLeft', code: 'ArrowLeft', keyCode: 37 }],
    ['ArrowRight', { key: 'ArrowRight', code: 'ArrowRight', keyCode: 39 }],
    ['Home', { key: 'Home', code: 'Home', keyCode: 36 }],
    ['End', { key: 'End', code: 'End', keyCode: 35 }],
    ['PageUp', { key: 'PageUp', code: 'PageUp', keyCode: 33 }],
    ['PageDown', { key: 'PageDown', code: 'PageDown', keyCode: 34 }],
    ['Tab', TAB],
    [
      'Shift+Tab with no key name',
      { key: 'Unidentified', code: 'Tab', shiftKey: true, keyCode: 9 },
    ],
  ])('follows a held %s within the same place, but not into the terminal input', (_label, init) => {
    const h = harness();
    h.terminalInputs.add(TERMINAL);
    h.handle({ ...init, target: A });
    expectUntouched(h.handle({ ...init, target: B, repeat: true }), 'moved to B');
    expectUntouched(h.handle({ ...init, target: C, repeat: true }), 'moved on to C');
    expectDropped(h.handle({ ...init, target: TERMINAL, repeat: true }), 'moved to the terminal');

    const fromTerminal = harness();
    fromTerminal.terminalInputs.add(TERMINAL);
    fromTerminal.handle({ ...init, target: TERMINAL });
    expectUntouched(fromTerminal.handle({ ...init, target: A, repeat: true }), 'moved out to A');
    expectDropped(
      fromTerminal.handle({ ...init, target: TERMINAL, repeat: true }),
      'moved back to the terminal it started on'
    );
  });

  it('does not count modifier keys, input method keys, or keyups it has no press for', () => {
    const h = harness();
    h.handle({ key: 'Shift', code: 'ShiftLeft', shiftKey: true, keyCode: 16, target: A });
    expectUntouched(
      h.handle({
        key: 'Shift',
        code: 'ShiftLeft',
        shiftKey: true,
        keyCode: 16,
        target: B,
        repeat: true,
      }),
      'Shift repeat on B'
    );
    expectUntouched(h.release({ key: 'Shift', code: 'ShiftLeft', target: B }), 'Shift keyup');

    h.handle({ key: 'Process', code: 'KeyA', keyCode: 229, target: A });
    expectUntouched(
      h.handle({ key: 'Process', code: 'KeyA', keyCode: 229, target: B, repeat: true }),
      'input method repeat on B'
    );
    expectUntouched(h.release({ key: 'a', code: 'KeyA', target: B }), 'input method keyup');

    expectUntouched(h.release({ key: 'x', code: 'KeyX', target: A }), 'keyup never pressed');
    expectUntouched(h.release({ key: 'Meta', code: 'MetaLeft', target: A }), 'Meta keyup');
    expect(h.runs).toEqual([]);
  });

  it('forgets every press on blur, so a repeat after it starts a new press', () => {
    const h = harness();
    h.handle({ ...ENTER, target: A });
    h.blur();
    expectUntouched(h.handle({ ...ENTER, target: B, repeat: true }), 'repeat after blur');
    expectDropped(h.handle({ ...ENTER, target: C, repeat: true }), 'repeat moved on to C');
    expectUntouched(
      h.handle({ key: 'Escape', code: 'Escape', keyCode: 27, target: B, repeat: true }),
      'repeat of a key never seen'
    );
  });

  it('drops the repeat of a bound chord that moved, without running it again', () => {
    const h = harness();
    h.handle({ ...CTRL_SHIFT_W, target: A });
    expectDropped(h.handle({ ...CTRL_SHIFT_W, target: B, repeat: true }), 'repeat on B');
    const expected: ActionId[] = ['close-window'];
    expect(h.runs).toEqual(expected);
  });

  it('on macOS, lets a new press through after a Meta keyup that lost the letter keyup', () => {
    const picker = harness(MAC_BINDINGS, 'mac');
    picker.handle({ key: 'p', code: 'KeyP', metaKey: true, keyCode: 80, target: A });
    picker.release({ key: 'Meta', code: 'MetaLeft', target: A });
    expectUntouched(picker.handle({ key: 'p', code: 'KeyP', keyCode: 80, target: B }), 'p on B');

    const next = harness(MAC_BINDINGS, 'mac');
    const chord: KeydownInit = {
      key: ']',
      code: 'BracketRight',
      shiftKey: true,
      metaKey: true,
      keyCode: 221,
    };
    next.handle({ ...chord, target: A });
    next.handle({ ...chord, target: B });
    const expected: ActionId[] = ['focus-next-window', 'focus-next-window'];
    expect(next.runs).toEqual(expected);
  });

  it('leaves a key with no physical code alone, keydown and keyup', () => {
    const h = harness();
    h.handle({ key: 'a', code: '', keyCode: 65, target: A });
    expectUntouched(
      h.handle({ key: 'a', code: '', keyCode: 65, target: B, repeat: true }),
      'repeat'
    );
    expectUntouched(h.release({ key: 'a', code: '', target: B }), 'keyup');
  });

  it('drops a repeat on the same element once the dialog shows something else', () => {
    const h = harness();
    h.setModal(true);
    h.places.set(A, P1);
    expectUntouched(h.handle({ ...ENTER, target: A }), 'start on P1');
    h.places.set(A, P2);
    expectDropped(h.handle({ ...ENTER, target: A, repeat: true }), 'repeat on P2');
    expectDropped(h.handle({ ...ENTER, target: A, repeat: true }), 'next repeat on P2');
    expectDropped(h.release({ ...ENTER_UP, target: A }), 'keyup');
    expectUntouched(h.handle({ ...ENTER, target: A }), 'new press on P2');

    const tab = harness();
    tab.setModal(true);
    tab.places.set(A, P1);
    tab.places.set(B, P1);
    tab.handle({ ...TAB, target: A });
    tab.places.set(A, P2);
    tab.places.set(B, P2);
    expectDropped(tab.handle({ ...TAB, target: B, repeat: true }), 'Tab repeat into P2');
  });
});

describe('while a modal dialog is open', () => {
  it('runs nothing for a bound chord, which only the dialog gets, and asks again on every keydown', () => {
    const h = harness();
    h.setModal(true);
    const inDialog = h.handle(CTRL_SHIFT_W);
    expect(inDialog.prevented()).toBe(1);
    expect(inDialog.stopped()).toBe(0);
    expect(h.runs).toEqual([]);

    h.setModal(false);
    const afterClose = h.handle(CTRL_SHIFT_W);
    expect(afterClose.prevented()).toBe(1);
    const expected: ActionId[] = ['close-window'];
    expect(h.runs).toEqual(expected);
  });

  const field = { name: 'field' };
  const checkbox = { name: 'checkbox' };
  const cmd = (key: string, code: string, over: Partial<KeydownInit> = {}): KeydownInit => ({
    key,
    code,
    metaKey: true,
    ...over,
  });
  const ctrlShift = (key: string, code: string): KeydownInit => ({
    key,
    code,
    ctrlKey: true,
    shiftKey: true,
  });

  it.each<[string, KeyboardPlatform, string, KeydownInit, object, boolean]>([
    ['Shift+Cmd+H', 'mac', 'Shift+Meta+h', cmd('h', 'KeyH', { shiftKey: true }), field, true],
    [
      'the same held down',
      'mac',
      'Shift+Meta+h',
      cmd('h', 'KeyH', { shiftKey: true, repeat: true }),
      field,
      true,
    ],
    ['Cmd+P', 'mac', 'Meta+p', cmd('p', 'KeyP'), field, true],
    ['Ctrl+Shift+H', 'windows', 'Ctrl+Shift+h', ctrlShift('H', 'KeyH'), field, true],
    ['redo in a field', 'windows', 'Ctrl+Shift+z', ctrlShift('Z', 'KeyZ'), field, false],
    ['redo elsewhere', 'windows', 'Ctrl+Shift+z', ctrlShift('Z', 'KeyZ'), checkbox, true],
    [
      'paste as text in a field',
      'mac',
      'Shift+Meta+v',
      cmd('v', 'KeyV', { shiftKey: true }),
      field,
      false,
    ],
    [
      'the caret in a field',
      'mac',
      'Shift+Meta+ArrowLeft',
      cmd('ArrowLeft', 'ArrowLeft', { shiftKey: true }),
      field,
      false,
    ],
    [
      'an arrow elsewhere',
      'mac',
      'Shift+Meta+ArrowLeft',
      cmd('ArrowLeft', 'ArrowLeft', { shiftKey: true }),
      checkbox,
      true,
    ],
    ['Enter', 'windows', 'Ctrl+Shift+Enter', ctrlShift('Enter', 'Enter'), checkbox, false],
    ['Tab', 'linux', 'Ctrl+Shift+Tab', ctrlShift('Tab', 'Tab'), field, false],
  ])(
    'keeps the system from %s on %s, unless the dialog needs it',
    (_, platform, chord, init, target, isKept) => {
      const h = harness(new Map<string, ActionId>([[chord, 'toggle-chat']]), platform);
      h.facts.set(field, { ...INERT_FACTS, tagName: 'input', type: 'text', inForm: true });
      h.facts.set(checkbox, { ...INERT_FACTS, tagName: 'input', type: 'checkbox' });
      h.setModal(true);
      const pressed = h.handle({ ...init, target });
      expect(pressed.prevented()).toBe(isKept ? 1 : 0);
      expect(pressed.stopped()).toBe(0);
      expect(h.runs).toEqual([]);
    }
  );

  it('leaves a chord that is bound to nothing alone', () => {
    const h = harness(MAC_BINDINGS, 'mac');
    h.setModal(true);
    expectUntouched(h.handle(cmd('c', 'KeyC')));
  });
});

describe('bindings take effect immediately', () => {
  it('reads the bindings on every keydown: the new chord works and the old one no longer does', () => {
    const h = harness();
    h.handle(CTRL_SHIFT_W);

    h.setBindings(new Map<string, ActionId>([['Ctrl+Shift+j', 'close-window']]));
    expectUntouched(h.handle(CTRL_SHIFT_W));
    const moved = h.handle({ key: 'J', code: 'KeyJ', ctrlKey: true, shiftKey: true, keyCode: 74 });
    expect(moved.prevented()).toBe(1);

    const expected: ActionId[] = ['close-window', 'close-window'];
    expect(h.runs).toEqual(expected);
  });
});

describe('recording a chord', () => {
  function recorder(h: Harness): (string | null)[] {
    const results: (string | null)[] = [];
    h.dispatcher.beginRecording((chord: string | null): void => {
      results.push(chord);
    });
    return results;
  }

  it('reports whether it is recording', () => {
    const h = harness();
    expect(h.dispatcher.isRecording()).toBe(false);
    recorder(h);
    expect(h.dispatcher.isRecording()).toBe(true);
  });

  it('stops every keydown, keeps waiting through modifier keys, and reports the first full chord once', () => {
    const h = harness();
    const results = recorder(h);

    const modifier = h.handle({ key: 'Control', code: 'ControlLeft', ctrlKey: true, keyCode: 17 });
    const shift = h.handle({
      key: 'Shift',
      code: 'ShiftLeft',
      ctrlKey: true,
      shiftKey: true,
      keyCode: 16,
    });
    expect(modifier.prevented()).toBe(1);
    expect(modifier.stopped()).toBe(1);
    expect(shift.prevented()).toBe(1);
    expect(results).toEqual([]);
    expect(h.dispatcher.isRecording()).toBe(true);

    const chord = h.handle({ key: 'J', code: 'KeyJ', ctrlKey: true, shiftKey: true, keyCode: 74 });
    expect(chord.prevented()).toBe(1);
    expect(chord.stopped()).toBe(1);
    expect(results).toEqual(['Ctrl+Shift+j']);
    expect(h.dispatcher.isRecording()).toBe(false);
    expect(h.runs).toEqual([]);
  });

  it('records a chord that is already bound instead of running its action', () => {
    const h = harness();
    const results = recorder(h);
    const counted = h.handle(CTRL_SHIFT_W);
    expect(counted.prevented()).toBe(1);
    expect(results).toEqual(['Ctrl+Shift+w']);
    expect(h.runs).toEqual([]);
  });

  it('stops keys that would otherwise reach the terminal, such as a plain letter', () => {
    const h = harness();
    const results = recorder(h);
    const counted = h.handle({ key: 'a', code: 'KeyA', keyCode: 65 });
    expect(counted.prevented()).toBe(1);
    expect(counted.stopped()).toBe(1);
    expect(results).toEqual(['a']);
  });

  it('cancels on a plain Escape, but records Escape with a modifier', () => {
    const h = harness();
    const cancelled = recorder(h);
    const escape = h.handle({ key: 'Escape', code: 'Escape', keyCode: 27 });
    expect(escape.prevented()).toBe(1);
    expect(cancelled).toEqual([null]);
    expect(h.dispatcher.isRecording()).toBe(false);

    const recorded = recorder(h);
    h.handle({ key: 'Escape', code: 'Escape', shiftKey: true, keyCode: 27 });
    expect(recorded).toEqual(['Shift+Escape']);
  });

  it('does not record a key that is part of a composition, and records the next key the user presses', () => {
    const h = harness();
    const results = recorder(h);
    h.handle({ key: 'a', code: 'KeyA', keyCode: 229 });
    h.handle({ ...CTRL_SHIFT_W, isComposing: true });
    expect(results).toEqual([]);
    expect(h.dispatcher.isRecording()).toBe(true);

    h.handle({ key: 'J', code: 'KeyJ', ctrlKey: true, shiftKey: true, keyCode: 74 });
    expect(results).toEqual(['Ctrl+Shift+j']);

    const cancelled = recorder(h);
    expectUntouched(h.handle({ key: 'Escape', code: 'Escape', keyCode: 229 }));
    expectUntouched(h.handle({ key: 'Enter', code: 'Enter', keyCode: 229 }));
    expect(cancelled).toEqual([]);
    expect(h.dispatcher.isRecording()).toBe(true);

    h.handle({ key: 'Escape', code: 'Escape', keyCode: 27 });
    expect(cancelled).toEqual([null]);
  });

  it('goes back to running shortcuts once the chord is recorded', () => {
    const h = harness();
    const results = recorder(h);
    h.handle({ key: 'J', code: 'KeyJ', ctrlKey: true, shiftKey: true, keyCode: 74 });
    h.handle(CTRL_SHIFT_W);
    expect(results).toEqual(['Ctrl+Shift+j']);
    const expected: ActionId[] = ['close-window'];
    expect(h.runs).toEqual(expected);
  });

  it('ends on cancelRecording without reporting, and shortcuts run again', () => {
    const h = harness();
    const results = recorder(h);
    h.dispatcher.cancelRecording();
    expect(h.dispatcher.isRecording()).toBe(false);

    const counted = h.handle(CTRL_SHIFT_W);
    expect(counted.prevented()).toBe(1);
    expect(results).toEqual([]);
    const expected: ActionId[] = ['close-window'];
    expect(h.runs).toEqual(expected);
  });
});

describe('recording while a dialog opens', () => {
  it('ends the recording without a chord, once, when a key comes with a modal dialog open', () => {
    const h = harness();
    const results: (string | null)[] = [];
    h.dispatcher.beginRecording((chord) => {
      results.push(chord);
    });
    h.setModal(true);

    h.handle({ key: 'k', code: 'KeyK', ctrlKey: true, keyCode: 75 });

    expect(results).toEqual([null]);
    expect(h.dispatcher.isRecording()).toBe(false);
    expect(h.runs).toEqual([]);
  });

  it('leaves the next key to the shortcuts once the dialog ended the recording', () => {
    const h = harness();
    h.dispatcher.beginRecording(() => undefined);
    h.setModal(true);
    h.handle({ key: 'k', code: 'KeyK', ctrlKey: true, keyCode: 75 });
    h.setModal(false);

    h.handle(CTRL_SHIFT_W);

    expect(h.runs).toHaveLength(1);
  });
});

/** Facts for an element, from the inert defaults. */
function factsOf(over: Partial<TargetFacts>): TargetFacts {
  return { ...INERT_FACTS, ...over };
}

const ENTER_KEY: KeyEventLike = {
  key: 'Enter',
  code: 'Enter',
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
};
const SPACE_KEY: KeyEventLike = { ...ENTER_KEY, key: ' ', code: 'Space' };

const BUTTON = factsOf({ tagName: 'button' });
const MARKED_TEXTAREA = factsOf({ tagName: 'textarea', enterActs: true });
const PLAIN_TEXTAREA = factsOf({ tagName: 'textarea' });
const TEXT_INPUT_IN_FORM = factsOf({ tagName: 'input', type: 'text', inForm: true });
const TERMINAL_FACTS = factsOf({ tagName: 'textarea', isTerminalInput: true });

describe('isActionPress: which Enter and Space act on the element they go to', () => {
  it.each<[string, TargetFacts]>([
    ['button', BUTTON],
    ['role button', factsOf({ role: 'button' })],
    ['role switch', factsOf({ role: 'switch' })],
    ['role menuitem', factsOf({ role: 'menuitem' })],
    ['role menuitemradio', factsOf({ role: 'menuitemradio' })],
    ['summary', factsOf({ tagName: 'summary' })],
  ])('%s: Enter and Space both act', (_label, facts) => {
    expect(isActionPress(facts, ENTER_KEY), 'Enter').toBe(true);
    expect(isActionPress(facts, SPACE_KEY), 'Space').toBe(true);
  });

  it.each(['button', 'submit', 'reset', 'image', 'checkbox', 'radio'])(
    'input %s: Space acts in or out of a form, and Enter acts in a form',
    (type) => {
      for (const inForm of [true, false]) {
        const facts = factsOf({ tagName: 'input', type, inForm });
        expect(isActionPress(facts, SPACE_KEY), `Space, inForm ${String(inForm)}`).toBe(true);
      }
      const inForm = factsOf({ tagName: 'input', type, inForm: true });
      expect(isActionPress(inForm, ENTER_KEY), 'Enter in a form').toBe(true);
    }
  );

  it.each(['button', 'submit', 'reset', 'image'])('input %s outside a form: Enter acts', (type) => {
    expect(isActionPress(factsOf({ tagName: 'input', type }), ENTER_KEY)).toBe(true);
  });

  it.each(['checkbox', 'radio'])('input %s outside a form: Enter does not act', (type) => {
    expect(isActionPress(factsOf({ tagName: 'input', type }), ENTER_KEY)).toBe(false);
  });

  it.each([
    'text',
    'search',
    'url',
    'tel',
    'email',
    'password',
    'number',
    'date',
    'month',
    'week',
    'time',
    'datetime-local',
  ])('input %s: Enter acts only in a form, and Space never acts', (type) => {
    const inForm = factsOf({ tagName: 'input', type, inForm: true });
    const outside = factsOf({ tagName: 'input', type });
    expect(isActionPress(inForm, ENTER_KEY), 'Enter in a form').toBe(true);
    expect(isActionPress(outside, ENTER_KEY), 'Enter outside a form').toBe(false);
    expect(isActionPress(inForm, SPACE_KEY), 'Space in a form').toBe(false);
    expect(isActionPress(outside, SPACE_KEY), 'Space outside a form').toBe(false);
  });

  it('a link with an href: Enter acts, Space does not', () => {
    const link = factsOf({ tagName: 'a', hasHref: true });
    expect(isActionPress(link, ENTER_KEY)).toBe(true);
    expect(isActionPress(link, SPACE_KEY)).toBe(false);
  });

  it('a textarea marked as sending on Enter: Enter and Ctrl/Alt/Meta+Enter act, Shift+Enter and Space do not', () => {
    expect(isActionPress(MARKED_TEXTAREA, ENTER_KEY), 'Enter').toBe(true);
    expect(isActionPress(MARKED_TEXTAREA, { ...ENTER_KEY, shiftKey: true }), 'Shift+Enter').toBe(
      false
    );
    expect(isActionPress(MARKED_TEXTAREA, { ...ENTER_KEY, ctrlKey: true }), 'Ctrl+Enter').toBe(
      true
    );
    expect(isActionPress(MARKED_TEXTAREA, { ...ENTER_KEY, altKey: true }), 'Alt+Enter').toBe(true);
    expect(isActionPress(MARKED_TEXTAREA, { ...ENTER_KEY, metaKey: true }), 'Meta+Enter').toBe(
      true
    );
    expect(isActionPress(MARKED_TEXTAREA, SPACE_KEY), 'Space').toBe(false);
  });

  it.each<[string, TargetFacts]>([
    ['a textarea without the mark', PLAIN_TEXTAREA],
    ['a textarea without the mark, in a form', factsOf({ tagName: 'textarea', inForm: true })],
    ['select', factsOf({ tagName: 'select', inForm: true })],
    ['the terminal input', TERMINAL_FACTS],
    ['contenteditable', factsOf({ isContentEditable: true })],
    [
      'a combobox input outside a form',
      factsOf({ tagName: 'input', type: 'text', role: 'combobox' }),
    ],
    [
      'a combobox input in a form',
      factsOf({ tagName: 'input', type: 'text', role: 'combobox', inForm: true }),
    ],
    ['a link without an href', factsOf({ tagName: 'a' })],
  ])('%s: neither Enter nor Space acts', (_label, facts) => {
    expect(isActionPress(facts, ENTER_KEY), 'Enter').toBe(false);
    expect(isActionPress(facts, SPACE_KEY), 'Space').toBe(false);
  });

  it('a button still acts on Enter with Shift or Ctrl, since only the marked textarea treats Shift+Enter as text', () => {
    expect(isActionPress(BUTTON, { ...ENTER_KEY, shiftKey: true }), 'Shift+Enter').toBe(true);
    expect(isActionPress(BUTTON, { ...ENTER_KEY, ctrlKey: true }), 'Ctrl+Enter').toBe(true);
  });

  it.each<[string, KeyEventLike]>([
    ['a letter', { ...ENTER_KEY, key: 'a', code: 'KeyA' }],
    ['Backspace', { ...ENTER_KEY, key: 'Backspace', code: 'Backspace' }],
    ['Delete', { ...ENTER_KEY, key: 'Delete', code: 'Delete' }],
    ['ArrowDown', { ...ENTER_KEY, key: 'ArrowDown', code: 'ArrowDown' }],
    ['Tab', { ...ENTER_KEY, key: 'Tab', code: 'Tab' }],
    ['Escape', { ...ENTER_KEY, key: 'Escape', code: 'Escape' }],
  ])('%s acts on no element', (_label, key) => {
    for (const facts of [
      BUTTON,
      factsOf({ role: 'switch' }),
      factsOf({ tagName: 'input', type: 'checkbox', inForm: true }),
      TEXT_INPUT_IN_FORM,
      factsOf({ tagName: 'summary' }),
      factsOf({ tagName: 'a', hasHref: true }),
      MARKED_TEXTAREA,
    ]) {
      expect(isActionPress(facts, key), JSON.stringify(facts)).toBe(false);
    }
  });
});

describe.each<[string, boolean]>([
  ['with no dialog open', false],
  ['with a modal dialog open', true],
])('a held Enter or Space on an element it acts on, %s', (_label, modal) => {
  const ACTING = { name: 'acting element' };
  const OTHER_ACTING = { name: 'another acting element' };
  const INERT = { name: 'inert element' };

  const ENTER: KeydownInit = { key: 'Enter', code: 'Enter', keyCode: 13 };
  const ENTER_UP: KeyupInit = { key: 'Enter', code: 'Enter' };
  const SPACE: KeydownInit = { key: ' ', code: 'Space', keyCode: 32 };
  const SPACE_UP: KeyupInit = { key: ' ', code: 'Space' };

  function setUp(bindings: KeyMap = WINDOWS_BINDINGS): Harness {
    const h = harness(bindings);
    h.setModal(modal);
    h.facts.set(ACTING, BUTTON);
    h.facts.set(OTHER_ACTING, BUTTON);
    return h;
  }

  it('lets the first Enter through and stops every repeat of it', () => {
    const h = setUp();
    expectUntouched(h.handle({ ...ENTER, target: ACTING }), 'first keydown');
    expectDropped(h.handle({ ...ENTER, target: ACTING, repeat: true }), 'repeat');
    expectDropped(h.handle({ ...ENTER, target: ACTING, repeat: true }), 'next repeat');
    expect(h.runs).toEqual([]);
  });

  it('runs an Enter bound to a shortcut once however long it is held', () => {
    const h = setUp(new Map<string, ActionId>([['Enter', 'toggle-settings']]));
    h.handle({ ...ENTER, target: ACTING });
    expectDropped(h.handle({ ...ENTER, target: ACTING, repeat: true }), 'repeat');
    expectDropped(h.handle({ ...ENTER, target: ACTING, repeat: true }), 'next repeat');
    const expected: ActionId[] = modal ? [] : ['toggle-settings'];
    expect(h.runs).toEqual(expected);
  });

  it('stops the repeats of Space but lets its keyup through, so the button acts once on release', () => {
    const h = setUp();
    expectUntouched(h.handle({ ...SPACE, target: ACTING }), 'first keydown');
    expectDropped(h.handle({ ...SPACE, target: ACTING, repeat: true }), 'repeat');
    expectDropped(h.handle({ ...SPACE, target: ACTING, repeat: true }), 'next repeat');
    expectUntouched(h.release({ ...SPACE_UP, target: ACTING }), 'keyup');
  });

  it('stops a repeat with no press recorded, as when the press began in an input method commit', () => {
    const h = setUp();
    expectDropped(h.handle({ ...ENTER, target: ACTING, repeat: true }), 'repeat');
    expectDropped(h.handle({ ...ENTER, target: ACTING, repeat: true }), 'next repeat');
  });

  it('leaves a repeat of an input method key alone, and stops one with Ctrl', () => {
    const h = setUp();
    expectUntouched(
      h.handle({ ...ENTER, target: ACTING, repeat: true, isComposing: true }),
      'composing'
    );
    expectUntouched(
      h.handle({ ...ENTER, target: ACTING, repeat: true, keyCode: 229 }),
      'keyCode 229'
    );
    expectUntouched(
      h.handle({
        ...ENTER,
        target: ACTING,
        repeat: true,
        keyCode: 229,
        metaKey: true,
        isComposing: true,
      }),
      'composing with Meta'
    );
    expectDropped(
      h.handle({ ...ENTER, target: ACTING, repeat: true, keyCode: 229, ctrlKey: true }),
      'keyCode 229 with Ctrl'
    );
  });

  it.each<[string, TargetFacts, KeydownInit]>([
    [
      'Enter in a textarea without the mark',
      PLAIN_TEXTAREA,
      { key: 'Enter', code: 'Enter', keyCode: 13 },
    ],
    ['Space in a one-line field', TEXT_INPUT_IN_FORM, { key: ' ', code: 'Space', keyCode: 32 }],
    ['Enter in the terminal input', TERMINAL_FACTS, { key: 'Enter', code: 'Enter', keyCode: 13 }],
    [
      'Shift+Enter in the marked textarea',
      MARKED_TEXTAREA,
      { key: 'Enter', code: 'Enter', keyCode: 13, shiftKey: true },
    ],
  ])('lets every repeat of %s through', (_name, facts, init) => {
    const h = setUp();
    h.facts.set(INERT, facts);
    expectUntouched(h.handle({ ...init, target: INERT }), 'first keydown');
    expectUntouched(h.handle({ ...init, target: INERT, repeat: true }), 'repeat');
    expectUntouched(h.handle({ ...init, target: INERT, repeat: true }), 'next repeat');
  });

  it('stops a repeat of the marked textarea with Ctrl+Enter', () => {
    const h = setUp();
    h.facts.set(INERT, MARKED_TEXTAREA);
    const ctrlEnter: KeydownInit = { ...ENTER, ctrlKey: true, target: INERT };
    expectUntouched(h.handle(ctrlEnter), 'first keydown');
    expectDropped(h.handle({ ...ctrlEnter, repeat: true }), 'repeat');
  });

  it('judges a moved press first: a repeat that moved to another acting element drops the press and its keyup', () => {
    const h = setUp();
    h.handle({ ...ENTER, target: ACTING });
    expectDropped(h.handle({ ...ENTER, target: OTHER_ACTING, repeat: true }), 'repeat moved');
    expectDropped(h.release({ ...ENTER_UP, target: OTHER_ACTING }), 'keyup of the dropped press');
  });

  it('does not make a stopped repeat a dropped press, so its keyup goes through', () => {
    const h = setUp();
    h.handle({ ...ENTER, target: ACTING });
    expectDropped(h.handle({ ...ENTER, target: ACTING, repeat: true }), 'repeat');
    expectUntouched(h.release({ ...ENTER_UP, target: ACTING }), 'keyup');
  });
});
