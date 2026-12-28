import type { ActionReturn } from 'svelte/action';

import { portalPlaceOf } from './overlay-host';

/** Why a floating element asks to be closed without a key press. */
export type OutsideDismissReason = 'outside' | 'resize';

export interface DismissOnOutsideOptions {
  /** A press inside this element (the button that opens the node) is not outside. */
  keepOpenWithin: HTMLElement | undefined;
  onDismiss: (reason: OutsideDismissReason) => void;
}

/**
 * Whether `target` is outside the floating element `node`. A menu opened from
 * inside it is not, wherever it is drawn, and neither is a modal dialog, which
 * covers the page: it gives way to the element when it closes.
 */
export function isOutside(node: HTMLElement, target: EventTarget | null): boolean {
  if (!(target instanceof Element)) {
    return true;
  }
  const place = portalPlaceOf(target);
  const from = node.contains(target) ? target : (place?.returnTo ?? place?.origin ?? target);
  const modal = target.closest('dialog:modal');
  return !node.contains(from) && (modal === null || modal.contains(node));
}

/**
 * Svelte action for a floating element shown only while it is open: asks to
 * be closed on a press outside it and on a window resize, which would leave it
 * away from what it was opened next to. Keys stay with the element itself.
 */
export function dismissOnOutside(
  node: HTMLElement,
  options: DismissOnOutsideOptions
): ActionReturn<DismissOnOutsideOptions> {
  let current = options;

  function handlePointerDown(event: PointerEvent): void {
    if (current.keepOpenWithin?.contains(event.target as Node) === true) {
      return;
    }
    // No preventDefault: the outside press is usually the start of another
    // gesture (a title-bar drag), which must still run.
    if (isOutside(node, event.target)) {
      current.onDismiss('outside');
    }
  }

  function handleResize(): void {
    current.onDismiss('resize');
  }

  window.addEventListener('pointerdown', handlePointerDown);
  window.addEventListener('resize', handleResize);
  return {
    update(next: DismissOnOutsideOptions): void {
      current = next;
    },
    destroy(): void {
      window.removeEventListener('pointerdown', handlePointerDown);
      window.removeEventListener('resize', handleResize);
    },
  };
}
