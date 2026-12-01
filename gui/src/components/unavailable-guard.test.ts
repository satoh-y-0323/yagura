/**
 * A control that cannot act keeps its focus (`aria-disabled`, not `disabled`),
 * so a click on it has to be stopped somewhere. One capture-phase listener on the
 * document stops it before any listener of the control or its ancestors runs.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { installUnavailableGuard, isUnavailableTarget } from './unavailable-guard';

/** The test environment has no DOM: a minimal element with attributes, a parent and `closest`. */
class FakeElement extends EventTarget {
  readonly nodeType = 1;
  private readonly attributes = new Map<string, string>();

  constructor(
    attributes: Record<string, string> = {},
    readonly parentElement: FakeElement | null = null
  ) {
    super();
    for (const [name, value] of Object.entries(attributes)) {
      this.attributes.set(name, value);
    }
  }

  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null;
  }

  hasAttribute(name: string): boolean {
    return this.attributes.has(name);
  }

  matches(selector: string): boolean {
    const parsed = /^\[([\w-]+)(?:=(["']?)([^"'\]]*)\2)?\]$/.exec(selector.trim());
    if (parsed === null) {
      throw new Error(`FakeElement does not understand the selector ${selector}`);
    }
    const [, name, , value] = parsed;
    const actual = this.getAttribute(name ?? '');
    return value === undefined ? actual !== null : actual === value;
  }

  closest(selector: string): FakeElement | null {
    return this.matches(selector) ? this : (this.parentElement?.closest(selector) ?? null);
  }
}

/**
 * Records the options each listener was added with. Boolean options are passed on
 * as `{ capture }` because Node's EventTarget does not remove a listener added with `true`.
 */
class RecordingTarget extends EventTarget {
  readonly added: Array<{ type: string; capture: boolean }> = [];

  override addEventListener(
    type: string,
    listener: EventListenerOrEventListenerObject | null,
    options?: boolean | AddEventListenerOptions
  ): void {
    const capture = captureOf(options);
    this.added.push({ type, capture });
    super.addEventListener(type, listener, typeof options === 'boolean' ? { capture } : options);
  }

  override removeEventListener(
    type: string,
    listener: EventListenerOrEventListenerObject | null,
    options?: boolean | EventListenerOptions
  ): void {
    super.removeEventListener(type, listener, { capture: captureOf(options) });
  }
}

function captureOf(options: boolean | EventListenerOptions | undefined): boolean {
  return typeof options === 'boolean' ? options : (options?.capture ?? false);
}

beforeEach(() => {
  vi.stubGlobal('Element', FakeElement);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

/** A cancelable click whose target is `target`, as the browser reports it to a document listener. */
function clickOn(target: unknown): Event {
  const event = new Event('click', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'target', { value: target });
  return event;
}

/** Installs the guard on a document stand-in, then counts the clicks that reach a later listener. */
function guardedDocument(): {
  document: RecordingTarget;
  reached: () => number;
  remove: () => void;
} {
  const document = new RecordingTarget();
  const remove = installUnavailableGuard(document);
  let reached = 0;
  document.addEventListener('click', () => {
    reached += 1;
  });
  return { document, reached: () => reached, remove };
}

const unavailableButton = (): FakeElement => new FakeElement({ 'aria-disabled': 'true' });

describe('isUnavailableTarget', () => {
  it('is true for an aria-disabled="true" element and for anything inside it', () => {
    const button = unavailableButton();
    const icon = new FakeElement({}, button);
    const glyph = new FakeElement({}, icon);

    expect(isUnavailableTarget(button)).toBe(true);
    expect(isUnavailableTarget(icon)).toBe(true);
    expect(isUnavailableTarget(glyph)).toBe(true);
  });

  it('is false when no ancestor is unavailable, or aria-disabled is "false"', () => {
    const panel = new FakeElement({ role: 'group' });
    const button = new FakeElement({}, panel);
    const available = new FakeElement({ 'aria-disabled': 'false' }, panel);
    const inside = new FakeElement({}, available);

    expect(isUnavailableTarget(button)).toBe(false);
    expect(isUnavailableTarget(available)).toBe(false);
    expect(isUnavailableTarget(inside)).toBe(false);
  });

  it('is false for no target and for a target that is not an element', () => {
    expect(isUnavailableTarget(null)).toBe(false);
    expect(isUnavailableTarget(new EventTarget())).toBe(false);
  });
});

describe('installUnavailableGuard', () => {
  it('stops a click on an unavailable element before later listeners and cancels its default', () => {
    const { document, reached } = guardedDocument();
    const event = clickOn(unavailableButton());

    document.dispatchEvent(event);

    expect(reached()).toBe(0);
    expect(event.defaultPrevented).toBe(true);
  });

  it('stops a click on a child of an unavailable element', () => {
    const { document, reached } = guardedDocument();
    const event = clickOn(new FakeElement({}, unavailableButton()));

    document.dispatchEvent(event);

    expect(reached()).toBe(0);
    expect(event.defaultPrevented).toBe(true);
  });

  it.each<[string, () => unknown]>([
    ['an available element', () => new FakeElement({ role: 'button' })],
    ['an element with aria-disabled="false"', () => new FakeElement({ 'aria-disabled': 'false' })],
    ['no target', () => null],
    ['a target that is not an element', () => new EventTarget()],
  ])('lets a click on %s through untouched', (_label, makeTarget) => {
    const { document, reached } = guardedDocument();
    const event = clickOn(makeTarget());

    document.dispatchEvent(event);

    expect(reached()).toBe(1);
    expect(event.defaultPrevented).toBe(false);
  });

  it('listens for click in the capture phase, so it runs before the target and its ancestors', () => {
    const { document } = guardedDocument();

    const guardEntries = document.added.filter((entry) => entry.type === 'click');
    expect(guardEntries[0]).toEqual({ type: 'click', capture: true });
  });

  it('stops nothing after the returned function removes it', () => {
    const { document, reached, remove } = guardedDocument();
    remove();
    const event = clickOn(unavailableButton());

    document.dispatchEvent(event);

    expect(reached()).toBe(1);
    expect(event.defaultPrevented).toBe(false);
  });
});
