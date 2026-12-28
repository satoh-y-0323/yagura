/** How the keyboard comes to a request for permission, and which part of the page it is in. */
import type { ActionReturn } from 'svelte/action';

import type { FocusSite } from '../session/approval-focus';
import { focusAsLastInput } from './input-modality';

export function focusSiteOf(node: EventTarget | null): FocusSite {
  if (!(node instanceof Element) || node === document.body) {
    return 'nowhere';
  }
  if (node.closest('[data-approval]') !== null) {
    return 'asked';
  }
  return node.closest('dialog, [role="menu"]') === null ? 'page' : 'over';
}

type Part = Pick<HTMLElement, 'addEventListener' | 'removeEventListener' | 'contains'>;

export interface EntryHost {
  /** What hears every key and press first. */
  inputs: Pick<EventTarget, 'addEventListener' | 'removeEventListener'>;
  deny: () => HTMLElement | null;
  focus: (element: HTMLElement) => void;
}

/**
 * Has Tab and Shift+Tab both come in at Deny, which is always the first stop, so that Shift+Tab
 * goes on out of it. A press, and the focus a script gives back, go where they go.
 */
export function watchEntry(part: Part, { inputs, deny, focus }: EntryHost): () => void {
  let isTabbing = false;
  const onKeyDown = (event: Event): void => {
    const { key, ctrlKey, metaKey } = event as KeyboardEvent;
    isTabbing = key === 'Tab' && !ctrlKey && !metaKey;
  };
  const onOther = (): void => {
    isTabbing = false;
  };
  const onFocusIn = (event: Event): void => {
    const { target, relatedTarget } = event as FocusEvent;
    const first = deny();
    if (
      isTabbing &&
      first !== null &&
      target !== first &&
      !part.contains(relatedTarget as Node | null)
    ) {
      focus(first);
    }
  };
  // Capture, so that a handler that stops the event does not hide it.
  const capture = { capture: true };
  inputs.addEventListener('keydown', onKeyDown, capture);
  inputs.addEventListener('keyup', onOther, capture);
  inputs.addEventListener('pointerdown', onOther, capture);
  part.addEventListener('focusin', onFocusIn);
  return () => {
    inputs.removeEventListener('keydown', onKeyDown, capture);
    inputs.removeEventListener('keyup', onOther, capture);
    inputs.removeEventListener('pointerdown', onOther, capture);
    part.removeEventListener('focusin', onFocusIn);
  };
}

/** Svelte action: {@link watchEntry} for a request. */
export function entersAtDeny(node: HTMLElement): ActionReturn {
  return {
    destroy: watchEntry(node, {
      inputs: window,
      deny: () => node.querySelector<HTMLElement>('[data-approval-first]'),
      focus: focusAsLastInput,
    }),
  };
}
