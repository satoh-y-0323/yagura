/**
 * What a press opens goes back to the pressed button, also where the web view leaves focus where
 * it was. Only while that press is handled: what a key or yagura itself opens is told by focus.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { followPressedControl, type PressedControl } from './pressed-control';

/** The test environment has no DOM: an element with a selector it matches and a parent. */
class FakeElement extends EventTarget {
  constructor(
    private readonly selector: string,
    private readonly parent: FakeElement | null = null
  ) {
    super();
  }

  closest(selector: string): FakeElement | null {
    return this.selector === selector ? this : (this.parent?.closest(selector) ?? null);
  }
}

/** In a browser an event keeps its phase until its last listener has run; Node drops it earlier. */
class FakeUIEvent extends Event {
  phase: number = Event.NONE;

  constructor(
    type: string,
    readonly detail: number
  ) {
    super(type, { bubbles: true, cancelable: true });
  }

  override get eventPhase(): number {
    return this.phase;
  }
}

class FakeDocument extends EventTarget {
  activeElement: Element | null = null;
}

const terminal = new FakeElement('textarea');
const newWindow = new FakeElement('button');
const search = new FakeElement('button');

let page: FakeDocument;
let control: PressedControl;
/** What the control answers inside the handlers of each click. */
let answers: Array<HTMLElement | null>;
/** What the pressed control's own handlers do before something opens. */
let handler: () => void;

beforeEach(() => {
  vi.stubGlobal('Element', FakeElement);
  vi.stubGlobal('UIEvent', FakeUIEvent);
  page = new FakeDocument();
  control = followPressedControl(page);
  answers = [];
  handler = () => undefined;
  page.addEventListener('click', () => {
    handler();
    answers.push(control.current());
  });
  focus(terminal);
});

afterEach(() => {
  control.stop();
  vi.unstubAllGlobals();
});

function send(type: string, target: FakeElement, detail = 1, before?: (event: Event) => void) {
  const event = new FakeUIEvent(type, detail);
  Object.defineProperty(event, 'target', { value: target });
  before?.(event);
  event.phase = Event.BUBBLING_PHASE;
  page.dispatchEvent(event);
  event.phase = Event.NONE;
}

function focus(element: FakeElement): void {
  page.activeElement = element as unknown as Element;
  send('focusin', element);
}

function press(element: FakeElement): void {
  send('mousedown', element);
  send('click', element);
}

describe('followPressedControl', () => {
  it('names the pressed button while its click is handled, where the press left focus', () => {
    press(newWindow);

    expect(answers).toEqual([newWindow]);
  });

  it('names the button for a press on what is inside it', () => {
    press(new FakeElement('svg', newWindow));

    expect(answers).toEqual([newWindow]);
  });

  it('names each press anew', () => {
    press(newWindow);
    press(search);

    expect(answers).toEqual([newWindow, search]);
  });

  it('names nothing once the click has been handled', () => {
    press(newWindow);

    expect(control.current()).toBeNull();
  });

  it('names nothing for a click by the keyboard, also after a press that became no click', () => {
    send('click', newWindow, 0);
    send('mousedown', newWindow);
    send('click', newWindow, 0);

    expect(answers).toEqual([null, null]);
  });

  it('names nothing when the click is not on the button that was pressed', () => {
    send('mousedown', newWindow);
    send('click', search);

    expect(answers).toEqual([null]);
  });

  it('leaves it to focus when the press focused the button, wherever focus went since', () => {
    send('mousedown', newWindow);
    focus(newWindow);
    focus(terminal);
    send('click', newWindow);

    expect(answers).toEqual([null]);
  });

  it('leaves it to focus for a button that keeps a press from moving it', () => {
    send('mousedown', newWindow, 1, (event) => event.preventDefault());
    send('click', newWindow);

    expect(answers).toEqual([null]);
  });

  it('leaves it to focus once a handler has moved it, as a closing dialog does', () => {
    handler = () => focus(search);
    press(newWindow);

    expect(answers).toEqual([null]);
  });

  it('leaves it to focus for the items of a menu, and for what is no button', () => {
    press(new FakeElement('button', new FakeElement('[role="menu"]')));
    press(terminal);

    expect(answers).toEqual([null, null]);
  });

  it('names nothing after it was stopped', () => {
    control.stop();
    press(newWindow);

    expect(answers).toEqual([null]);
  });
});
