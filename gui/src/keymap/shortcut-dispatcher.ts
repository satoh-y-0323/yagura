/**
 * The single keydown entry point for shortcuts. It decides, for every key the
 * app sees, whether the key is a shortcut (stopped and run), input for the
 * terminal and the text fields (left untouched), or the rest of a press that
 * moved away from where it started (dropped), and records a new chord for the
 * Keyboard settings. One press of Enter or Space acts once: its held-down
 * repeats are stopped when they go to an element the key acts on.
 */

import { isDialogKey } from './dialog-keys';
import type { ActionId, KeyMap } from './key-binding';
import { chordOfEvent, isImeKey, keyNameOf, type KeyEventLike } from './key-chord';
import type { KeyboardPlatform } from './keyboard-platform';
import { isReloadKey } from './reload-keys';

/** The parts of a `KeyboardEvent` the dispatcher reads and acts on. */
export interface KeydownLike extends KeyEventLike {
  /** The element the key goes to; only compared with `===`. */
  target: unknown;
  isComposing: boolean;
  keyCode: number;
  repeat: boolean;
  preventDefault: () => void;
  stopPropagation: () => void;
}

/** The parts of a keyup the dispatcher reads and acts on. */
export interface KeyupLike {
  key: string;
  code: string;
  /** The element the key goes to; only compared with `===`. */
  target: unknown;
  preventDefault: () => void;
  stopPropagation: () => void;
}

/** What the dispatcher reads on every keydown and what it runs. */
export interface ShortcutDispatcherDeps {
  /** The current bindings; read on every keydown so a change applies at once. */
  bindings: () => KeyMap;
  /** Whether a modal dialog is open; the dialog then owns every key, and no action runs. */
  isModalOpen: () => boolean;
  /** Runs a matched action. */
  run: (action: ActionId) => void;
  /** The platform whose reload and editing keys are told apart. */
  platform: KeyboardPlatform;
  /** Whether `target` is the terminal's input, which a held focus key must not reach. */
  isTerminalInput: (target: unknown) => boolean;
  /**
   * Where `target` stands: an opaque value, null for the page. Two targets are
   * in the same place only when the values are `===`; the value is never read.
   */
  placeOf: (target: unknown) => unknown;
  /** The facts of `target`; a target that is not an element gets facts no key acts on. */
  targetFactsOf: (target: unknown) => TargetFacts;
}

/** What the shell reads from the element a key goes to. */
export interface TargetFacts {
  /** The lower-case tag name. */
  tagName: string;
  /** The `role` attribute, or null when there is none. */
  role: string | null;
  /** An input's lower-case `type`, or null for any other element. */
  type: string | null;
  /** Whether the element is inside a form. */
  inForm: boolean;
  /** Whether the element has an `href`. */
  hasHref: boolean;
  /** Whether the element carries {@link ENTER_ACTS_ATTRIBUTE}: a textarea that sends on Enter. */
  enterActs: boolean;
  /** Whether the element is the terminal's input. */
  isTerminalInput: boolean;
  isContentEditable: boolean;
}

/** The attribute that marks a textarea whose Enter without Shift sends instead of breaking the line. */
export const ENTER_ACTS_ATTRIBUTE = 'data-enter-acts';

/** The facts of a target that is not an element: neither Enter nor Space acts on it. */
export const INERT_TARGET_FACTS: Readonly<TargetFacts> = Object.freeze({
  tagName: '',
  role: null,
  type: null,
  inForm: false,
  hasHref: false,
  enterActs: false,
  isTerminalInput: false,
  isContentEditable: false,
});

// Roles whose Enter and Space both activate the element, as a button does.
const ACTIVATING_ROLES: ReadonlySet<string> = new Set([
  'button',
  'switch',
  'menuitem',
  'menuitemradio',
]);

// Input types the browser clicks on Space; the button-like ones are clicked on Enter too.
const BUTTON_INPUT_TYPES: ReadonlySet<string> = new Set(['button', 'submit', 'reset', 'image']);
const TOGGLE_INPUT_TYPES: ReadonlySet<string> = new Set(['checkbox', 'radio']);

// Fields whose Enter submits the form they are in (the HTML implicit submission).
const IMPLICIT_SUBMIT_INPUT_TYPES: ReadonlySet<string> = new Set([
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
]);

/**
 * Whether `event` (Enter or Space with its modifiers) acts on an element with
 * `facts`: clicks it, submits its form, follows its link, or sends its text.
 * Any other key, and Enter or Space where it types or breaks a line, does not.
 */
export function isActionPress(facts: TargetFacts, event: KeyEventLike): boolean {
  const key = keyNameOf(event);
  const enter = key === 'Enter';
  if ((!enter && key !== 'Space') || facts.isTerminalInput || facts.isContentEditable) {
    return false;
  }
  if (facts.role !== null && ACTIVATING_ROLES.has(facts.role)) {
    return true;
  }
  // A combobox's Enter picks an option, whatever element carries the role.
  if (facts.role === 'combobox') {
    return false;
  }
  switch (facts.tagName) {
    case 'button':
    case 'summary':
      return true;
    case 'a':
      return enter && facts.hasHref;
    case 'textarea':
      // Shift+Enter is the marked textarea's line break; other modifiers still send.
      return enter && facts.enterActs && !event.shiftKey;
    case 'input':
      return inputActs(facts, enter);
    default:
      return false;
  }
}

function inputActs(facts: TargetFacts, enter: boolean): boolean {
  const type = facts.type ?? '';
  if (BUTTON_INPUT_TYPES.has(type)) {
    return true;
  }
  if (TOGGLE_INPUT_TYPES.has(type)) {
    return !enter || facts.inForm;
  }
  return enter && facts.inForm && IMPLICIT_SUBMIT_INPUT_TYPES.has(type);
}

/** Whether an element with `facts` is typed in. */
function isTextField(facts: TargetFacts): boolean {
  const type = facts.type ?? '';
  return (
    facts.isContentEditable ||
    facts.tagName === 'textarea' ||
    (facts.tagName === 'input' && !BUTTON_INPUT_TYPES.has(type) && !TOGGLE_INPUT_TYPES.has(type))
  );
}

/** The dispatcher, bound to its dependencies. */
export interface ShortcutDispatcher {
  /** Handles one keydown; meant for a window-level listener in the capture phase. */
  handleKeydown: (event: KeydownLike) => void;
  /** Handles one keyup; meant for a window-level listener in the capture phase. */
  handleKeyup: (event: KeyupLike) => void;
  /** Forgets every key held down; for the window losing focus, which sends no keyup. */
  handleBlur: () => void;
  /**
   * Makes the next complete chord a recording instead of a shortcut.
   * `onResult` is called once: with the chord, or with null when a plain
   * Escape or an opening modal dialog cancels the recording.
   */
  beginRecording: (onResult: (chord: string | null) => void) => void;
  /** Ends a recording without reporting anything. */
  cancelRecording: () => void;
  /** Whether a recording is in progress. */
  isRecording: () => boolean;
}

/** One physical key held down: the element it last reached, and the place its first keydown went to. */
interface Press {
  origin: unknown;
  place: unknown;
  dropping: boolean;
}

// Keys whose own job is to move focus, so a held one may follow the focus it moved.
const FOCUS_MOVING_KEYS: ReadonlySet<string> = new Set([
  'ArrowUp',
  'ArrowDown',
  'ArrowLeft',
  'ArrowRight',
  'Home',
  'End',
  'PageUp',
  'PageDown',
  'Tab',
]);

function stop(event: { preventDefault: () => void; stopPropagation: () => void }): void {
  event.preventDefault();
  event.stopPropagation();
}

// Only the physical key stays the same for the whole press: `key` changes when
// Shift is pressed or released midway. A key without a code is not tracked.
function pressKeyOf(event: { code: string }): string | null {
  return event.code === '' ? null : event.code;
}

/**
 * Builds the shortcut dispatcher. A matched keydown is stopped and runs its
 * action once (a held-down repeat is stopped but not run again); anything
 * else, or a composing key, is left for the terminal and the inputs. While a
 * modal dialog is open a matched key runs nothing and goes to the dialog, but
 * the system and the web view do nothing with it either, unless the dialog
 * needs it ({@link isDialogKey}). A reload key only has its default cancelled,
 * whatever the state, and still reaches the terminal.
 *
 * A press belongs to the element and the place its first keydown went to. Once
 * a repeat of it goes anywhere else, the press is dropped (the keydown and its
 * default are stopped, nothing runs) until its keyup, a window blur, or a new
 * keydown of the same key that is not a repeat. A held focus-moving key may
 * follow the focus within the same place, but never into the terminal's input.
 *
 * A repeat of Enter or Space that {@link isActionPress} says acts on its target
 * is stopped, even while a modal dialog is open; its keyup still goes through,
 * so a button clicked on Space acts once when the key is released.
 */
export function createShortcutDispatcher(deps: ShortcutDispatcherDeps): ShortcutDispatcher {
  let recording: ((chord: string | null) => void) | null = null;
  const presses = new Map<string, Press>();

  function followsFocus(event: KeydownLike, place: unknown, press: Press): boolean {
    return (
      FOCUS_MOVING_KEYS.has(keyNameOf(event)) &&
      !deps.isTerminalInput(event.target) &&
      place === press.place
    );
  }

  /** Counts `event` into its press; true when the press moved away and the key must be dropped. */
  function isMovedPress(event: KeydownLike): boolean {
    const pressKey = pressKeyOf(event);
    // Modifiers alone run nothing, and stopping an input method key breaks the conversion.
    if (pressKey === null || chordOfEvent(event) === null || isImeKey(event)) {
      return false;
    }
    const press = presses.get(pressKey);
    if (press === undefined || !event.repeat) {
      presses.set(pressKey, {
        origin: event.target,
        place: deps.placeOf(event.target),
        dropping: false,
      });
      return false;
    }
    if (press.dropping) {
      return true;
    }
    const place = deps.placeOf(event.target);
    if (event.target === press.origin && place === press.place) {
      return false;
    }
    if (followsFocus(event, place, press)) {
      // A press that began in the terminal input must not be let back into it.
      press.origin = event.target;
      return false;
    }
    press.dropping = true;
    return true;
  }

  function record(event: KeydownLike, report: (chord: string | null) => void): void {
    const finish = (chord: string | null): void => {
      recording = null;
      report(chord);
    };
    // The dialog takes over the keyboard, so the recording gives way to it.
    if (deps.isModalOpen()) {
      finish(null);
      dispatch(event);
      return;
    }
    // Stopping a composing key would break the input method's conversion.
    if (isImeKey(event)) {
      return;
    }
    stop(event);
    const chord = chordOfEvent(event);
    if (chord === null) {
      return;
    }
    finish(chord === 'Escape' ? null : chord);
  }

  function dispatch(event: KeydownLike): void {
    const chord = chordOfEvent(event);
    const action = chord === null ? undefined : deps.bindings().get(chord);
    if (action === undefined) {
      return;
    }
    if (isImeKey(event)) {
      // No input method of macOS takes a key with Cmd, but its app menu does.
      if (deps.platform === 'mac' && event.metaKey) {
        event.preventDefault();
      }
      return;
    }
    if (deps.isModalOpen()) {
      const isInText = isTextField(deps.targetFactsOf(event.target));
      if (!isDialogKey(event, isInText, deps.platform)) {
        event.preventDefault();
      }
      return;
    }
    stop(event);
    if (!event.repeat) {
      deps.run(action);
    }
  }

  return {
    handleKeydown: (event) => {
      if (isMovedPress(event)) {
        stop(event);
        return;
      }
      // Stopping an input method key would break the conversion it is part of.
      if (
        event.repeat &&
        !isImeKey(event) &&
        isActionPress(deps.targetFactsOf(event.target), event)
      ) {
        stop(event);
        return;
      }
      const reload = isReloadKey(event, deps.platform);
      // Not stopped: the terminal ignores defaultPrevented, so Ctrl+R still reaches the CLI.
      if (reload) {
        event.preventDefault();
      }
      if (recording !== null) {
        record(event, recording);
      } else if (!reload) {
        dispatch(event);
      }
    },
    handleKeyup: (event) => {
      const pressKey = pressKeyOf(event);
      const press = pressKey === null ? undefined : presses.get(pressKey);
      if (pressKey === null || press === undefined) {
        // Modifier keyups and presses the page never saw start are not ours to touch.
        return;
      }
      presses.delete(pressKey);
      // A delivered press keeps its keyup: a button's Space and the Chat input's keyup act on it.
      if (press.dropping) {
        stop(event);
      }
    },
    handleBlur: () => {
      presses.clear();
    },
    beginRecording: (onResult) => {
      recording = onResult;
    },
    cancelRecording: () => {
      recording = null;
    },
    isRecording: () => recording !== null,
  };
}
