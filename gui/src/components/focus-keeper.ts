/**
 * Keeps keyboard focus on the same thing when an update takes the focused
 * element away or redraws it. The one keeper writes down where focus is before
 * the first update of a flush and compares after it: the shell registers it on
 * its own updates, and every component inside a screen root on theirs, so the
 * first DOM change of any flush comes after some component wrote focus down.
 * The DOM is read here and in the shell only.
 */
import { afterUpdate, beforeUpdate, getContext, onDestroy, setContext } from 'svelte';

import {
  hasLostFocus,
  type FocusFacts,
  type FocusTreeReader,
  type KeptFocusSnapshot,
  type KeptScopeStep,
} from '../session/focus-moves';
import { portalPlaceOf } from './overlay-host';

const ROOT_ATTRIBUTE = 'data-focus-root';
const SCOPE_ATTRIBUTE = 'data-focus-scope';
const PART_ATTRIBUTE = 'data-focus-part';
const ROOT_SELECTOR = `[${ROOT_ATTRIBUTE}]`;
const SCOPE_SELECTOR = `[${SCOPE_ATTRIBUTE}]`;
const PART_SELECTOR = `[${PART_ATTRIBUTE}]`;
const HOME_SELECTOR = '[data-focus-home]';
const HEADING_SELECTOR = '[data-focus-heading]';

const KEEPER_CONTEXT = Symbol('focus-keeper');
const ROOT_CONTEXT = Symbol('focus-root');

/** The pair of update hooks a component registers to keep focus. */
interface UpdateHooks {
  before: () => void;
  after: () => void;
}

/** What {@link installFocusKeeper} needs from the shell. */
export interface FocusKeeperDeps {
  /** What the DOM says about the active element (null for the body). */
  facts: (element: Element | null) => FocusFacts;
  /** Called when an update dropped the focus written down in `snapshot`. */
  offer: (snapshot: KeptFocusSnapshot<HTMLElement>) => void;
}

/** What the keeper remembers for the shell. */
export interface FocusKeeper {
  /** The element that last took focus inside `root`, whether or not it can still take it. */
  lastFocused: (root: Element) => HTMLElement | null;
}

const OUTSIDE_EVERY_ROOT: KeptFocusSnapshot<HTMLElement> = {
  root: null,
  scopes: [],
  part: null,
  portalReturn: null,
};

/**
 * Creates the application's one keeper and registers it on the calling
 * component's own updates. Called once, while the shell initializes; every
 * {@link keepFocus} below it uses this keeper.
 */
export function installFocusKeeper(deps: FocusKeeperDeps): FocusKeeper {
  let written: KeptFocusSnapshot<HTMLElement> | null = null;
  const lastInRoot = new WeakMap<Element, HTMLElement>();

  const compare = (): void => {
    const kept = written;
    written = null;
    if (kept !== null && hasLostFocus(kept, deps.facts(document.activeElement))) {
      deps.offer(kept);
    }
  };

  const hooks: UpdateHooks = {
    before: () => {
      if (written !== null) {
        return;
      }
      written = snapshotOfFocus(document.activeElement);
      // A component torn down in this flush runs no `after`; the microtask still
      // runs after the flush, once its DOM changes are done.
      queueMicrotask(compare);
    },
    after: compare,
  };

  const noteFocus = (event: FocusEvent): void => {
    const element = event.target instanceof Element ? logicalFocus(event.target) : null;
    const root = element?.closest(ROOT_SELECTOR) ?? null;
    if (element instanceof HTMLElement && root !== null) {
      lastInRoot.set(root, element);
    }
  };
  document.addEventListener('focusin', noteFocus);
  onDestroy(() => document.removeEventListener('focusin', noteFocus));

  setContext(KEEPER_CONTEXT, hooks);
  beforeUpdate(hooks.before);
  afterUpdate(hooks.after);

  return { lastFocused: (root) => lastInRoot.get(root) ?? null };
}

/**
 * Marks the calling component as a screen root for the components below it.
 * The component puts `data-focus-root` on its root element itself, and calls
 * {@link keepFocus} after this to keep focus on its own updates.
 */
export function provideFocusRoot(): void {
  setContext(ROOT_CONTEXT, true);
}

/**
 * Registers the keeper on the calling component's updates while it is inside
 * a screen root; outside every root it registers nothing, so it costs nothing.
 */
export function keepFocus(): void {
  const hooks = getContext<UpdateHooks | undefined>(KEEPER_CONTEXT);
  if (hooks === undefined || getContext<boolean | undefined>(ROOT_CONTEXT) !== true) {
    return;
  }
  beforeUpdate(hooks.before);
  afterUpdate(hooks.after);
}

/** The root element of the screen named `name`, or null when it is not drawn. */
export function focusRootOf(name: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[${ROOT_ATTRIBUTE}="${CSS.escape(name)}"]`);
}

/** Reads keyed places in the DOM; `isUsable` is the shell's input-target test. */
export function domFocusTree(
  isUsable: (element: HTMLElement) => boolean
): FocusTreeReader<HTMLElement> {
  return {
    scope: (parent, value) => nearestUnder(parent, `[${SCOPE_ATTRIBUTE}="${CSS.escape(value)}"]`),
    part: (container, part) => nearestUnder(container, `[${PART_ATTRIBUTE}="${CSS.escape(part)}"]`),
    home: (scope) => nearestUnder(scope, HOME_SELECTOR),
    heading: (container) => nearestUnder(container, HEADING_SELECTOR),
    isUsable,
  };
}

/** Focus inside a portalled menu counts as being where the menu gives it back. */
function logicalFocus(element: Element): Element | null {
  const portal = portalPlaceOf(element);
  return portal === null ? element : (portal.returnTo ?? portal.origin);
}

function snapshotOfFocus(active: Element | null): KeptFocusSnapshot<HTMLElement> {
  const portal = active === null ? null : portalPlaceOf(active);
  const element = active === null ? null : logicalFocus(active);
  const root = element?.closest<HTMLElement>(ROOT_SELECTOR) ?? null;
  if (element === null || root === null) {
    return OUTSIDE_EVERY_ROOT;
  }
  const chain: HTMLElement[] = [];
  for (
    let scope = element.closest<HTMLElement>(SCOPE_SELECTOR);
    scope !== null && scope !== root && root.contains(scope);
    scope = scope.parentElement?.closest<HTMLElement>(SCOPE_SELECTOR) ?? null
  ) {
    chain.unshift(scope);
  }
  const scopes: KeptScopeStep[] = chain.map((scope, depth) => ({
    value: scope.getAttribute(SCOPE_ATTRIBUTE) ?? '',
    siblings: scopesDirectlyUnder(chain[depth - 1] ?? root).map(
      (sibling) => sibling.getAttribute(SCOPE_ATTRIBUTE) ?? ''
    ),
  }));
  const innermost = chain[chain.length - 1] ?? root;
  const part = element.closest(PART_SELECTOR);
  return {
    root,
    scopes,
    part:
      part !== null && innermost.contains(part) && noScopeBetween(innermost, part)
        ? part.getAttribute(PART_ATTRIBUTE)
        : null,
    portalReturn: portal?.returnTo ?? null,
  };
}

function scopesDirectlyUnder(container: Element): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(SCOPE_SELECTOR)).filter((scope) =>
    noScopeBetween(container, scope)
  );
}

function nearestUnder(container: Element, selector: string): HTMLElement | null {
  for (const candidate of container.querySelectorAll<HTMLElement>(selector)) {
    if (noScopeBetween(container, candidate)) {
      return candidate;
    }
  }
  return null;
}

/** Whether no scope sits strictly between `container` and `element`, which is inside it. */
function noScopeBetween(container: Element, element: Element): boolean {
  const above = element.parentElement?.closest(SCOPE_SELECTOR) ?? null;
  return above === null || above === container || !container.contains(above);
}
