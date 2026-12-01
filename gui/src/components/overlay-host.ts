/**
 * Where a floating element (tooltip, menu) is drawn. A modal dialog makes the
 * rest of the page inert and paints above it, so anything floating on behalf of
 * an element inside an open modal must live inside that modal; everything else
 * goes to the application's overlay layer.
 */

interface Queryable<E> {
  querySelector: (selector: string) => E | null;
}

/**
 * The host for a floating element opened from `origin`: the open modal's own
 * `.modal-overlay-host` when `origin` is inside one, else the `#overlay-layer`
 * under `root`. Null when neither exists.
 */
export function resolveOverlayHost<E>(
  origin: { closest: (selector: string) => Queryable<E> | null },
  root: Queryable<E>
): E | null {
  const modal = origin.closest('dialog[open]');
  return modal?.querySelector('.modal-overlay-host') ?? root.querySelector('#overlay-layer');
}

/** Where a portalled element was opened from, and where it gives focus back. */
export interface PortalPlace {
  /** An element left where the floating element is declared, or null before it exists. */
  origin: Element | null;
  /** The element focus goes back to when the floating element closes, if it has one. */
  returnTo?: HTMLElement | undefined;
}

// One record per moved node: focus inside it belongs where it was opened from.
const portalled = new WeakMap<Element, PortalPlace>();

/** The place of the portalled element holding `element`, or null when it is in none. */
export function portalPlaceOf(element: Element): PortalPlace | null {
  for (let at: Element | null = element; at !== null; at = at.parentElement) {
    const place = portalled.get(at);
    if (place !== undefined) {
      return place;
    }
  }
  return null;
}

/**
 * Svelte action: moves `node` into the host for `place.origin`, keeps it there,
 * and records `place` for {@link portalPlaceOf}. Without a host (the layer is
 * not mounted yet) the node goes to `document.body`.
 */
export function overlayPortal(node: HTMLElement, place: PortalPlace) {
  function apply(next: PortalPlace): void {
    portalled.set(node, next);
    const host = next.origin === null ? null : resolveOverlayHost(next.origin, document);
    const target = host ?? document.body;
    if (node.parentElement !== target) {
      target.appendChild(node);
    }
  }

  apply(place);

  return {
    update(next: PortalPlace): void {
      apply(next);
    },
    destroy(): void {
      portalled.delete(node);
      node.remove();
    },
  };
}
