import { describe, expect, it } from 'vitest';

import { watchEntry } from './approval-entry';

/** A request with three stops, and what stands for the page around it. */
function setUp() {
  const [deny, allow, body, outside] = ['deny', 'allow', 'body', 'outside'].map(
    (id) => ({ id }) as unknown as HTMLElement
  );
  const inside = new Set<unknown>([deny, allow, body]);
  const part = Object.assign(new EventTarget(), {
    contains: (node: Node | null) => inside.has(node),
  });
  const inputs = new EventTarget();
  const moved: HTMLElement[] = [];
  const stop = watchEntry(part, {
    inputs,
    deny: () => deny ?? null,
    focus: (element) => moved.push(element),
  });
  const send = (target: EventTarget, type: string, fields: object = {}): void => {
    const event = new Event(type);
    for (const [name, value] of Object.entries(fields)) {
      Object.defineProperty(event, name, { value });
    }
    target.dispatchEvent(event);
  };
  return {
    deny,
    allow,
    body,
    outside,
    moved,
    stop,
    key: (key: string, fields = {}) => {
      send(inputs, 'keydown', { key, ctrlKey: false, metaKey: false, ...fields });
    },
    input: (type: string) => {
      send(inputs, type);
    },
    focusFrom: (relatedTarget: unknown, target: unknown) => {
      send(part, 'focusin', { target, relatedTarget });
    },
  };
}

describe('watchEntry', () => {
  it.each(['allow', 'body'] as const)('goes to Deny when Tab or Shift+Tab comes in at %s', (at) => {
    const page = setUp();
    page.key('Tab', { shiftKey: true });
    page.focusFrom(page.outside, page[at]);
    expect(page.moved).toEqual([page.deny]);
  });

  it('leaves Tab alone at Deny and from one stop to the next', () => {
    const page = setUp();
    page.key('Tab');
    page.focusFrom(page.outside, page.deny);
    page.focusFrom(page.deny, page.allow);
    page.focusFrom(page.allow, page.body);
    expect(page.moved).toEqual([]);
  });

  it.each([
    ['a press', 'pointerdown'],
    ['a focus given back after the key', 'keyup'],
  ])('leaves %s where it goes', (_, type) => {
    const page = setUp();
    page.key('Tab');
    page.input(type);
    page.focusFrom(page.outside, page.body);
    page.key('Enter');
    page.focusFrom(null, page.allow);
    expect(page.moved).toEqual([]);
  });

  it('hears nothing once it is stopped', () => {
    const page = setUp();
    page.key('Tab');
    page.stop();
    page.focusFrom(page.outside, page.allow);
    expect(page.moved).toEqual([]);
  });
});
