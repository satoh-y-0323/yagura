import { derived, writable } from 'svelte/store';

const count = writable(0);

/** Whether a menu lies over the page. */
export const isMenuOpen = derived(count, (open) => open > 0);

/** Svelte action: counts `node` as an open menu for as long as it is drawn. */
export function countsAsOpenMenu(_node: HTMLElement): { destroy: () => void } {
  count.update((open) => open + 1);
  return {
    destroy: () => {
      count.update((open) => open - 1);
    },
  };
}
