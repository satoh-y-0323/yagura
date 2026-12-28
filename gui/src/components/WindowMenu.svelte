<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  import type { UiText } from '../display/ui-text';
  import type { WindowTicketChip } from '../plans/owner-ticket-chip';
  import { resolveConfirmTarget } from '../session/confirm-target';
  import type { WindowActions } from '../session/window-actions';
  import type { ThemeOption } from '../theme/window-theme-options';
  import {
    buttons,
    describeInterruptHint,
    describeUnknownExplanation,
    hints,
    menus,
    themes,
  } from '../ui-messages';
  import PopupMenu, { type CloseReason } from './PopupMenu.svelte';
  import type { Rect } from './menu-position';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** The window the menu acts on. */
  export let entry: Parameters<WindowActions['goTo']>[0];
  export let actions: WindowActions;
  export let isOpen = false;
  export let anchor: HTMLButtonElement | undefined;
  /** Where the menu opens instead of beside `anchor`, such as a right-click's point. */
  export let at: Rect | null = null;
  export let onClose: (reason: CloseReason) => void;
  export let themeValue: string;
  export let themeOptions: readonly ThemeOption[];
  export let onThemeChange: (event: Event & { currentTarget: HTMLSelectElement }) => void;
  export let onRename: (() => void) | undefined;
  /** Whether minimize and maximize are offered; Focus has no window size to change. */
  export let offersSizeControls: boolean;
  /** Why minimize and maximize cannot act now, `null` while they can. */
  export let sizeBlock: UiText | null = null;
  /** The reference of a plan this window owns, `null` when it owns none with one. */
  export let ticketChip: WindowTicketChip | null = null;
  /** Opens the chip's plan in the Board. */
  export let onOpenTicketChip: ((chip: WindowTicketChip) => void) | undefined = undefined;
  /** Moves the window within its room; Move up and Move down are offered only when set. */
  export let onMove: ((direction: 'up' | 'down') => void) | undefined = undefined;
  export let canMoveUp = false;
  export let canMoveDown = false;

  const instance = ++instanceCount;
  const firstId = `window-menu-${instance}-first`;
  const lastId = `window-menu-${instance}-last`;
  const interruptBlockId = `window-menu-${instance}-interrupt-block`;
  const sizeBlockId = `window-menu-${instance}-size-block`;
  const whyId = `window-menu-${instance}-why`;

  $: anchorRect = isOpen && anchor ? (at ?? anchor.getBoundingClientRect()) : null;
  $: interruptTarget = resolveConfirmTarget(entry.detected.status, 'interrupt');
  $: unknownExplanation = describeUnknownExplanation(entry.detected, entry.displayDetectionWarning);
</script>

<PopupMenu {isOpen} anchor={anchorRect} keepOpenWithin={anchor} {onClose}>
  <div class="window-menu__label">{menus.sectionLabel}</div>
  <div class="window-menu__theme-item">
    <span class="window-menu__theme-label">{menus.theme}</span>
    <select
      class="window-theme-select"
      aria-label={themes.windowSelectLabel}
      value={themeValue}
      on:change={onThemeChange}
    >
      <option value="">{themeOptions.find((o) => o.value === '')?.label}</option>
      {#each themeOptions as option (option.value)}
        {#if option.value !== ''}
          <option value={option.value}>{option.label}</option>
        {/if}
      {/each}
    </select>
  </div>
  <button
    type="button"
    class="popup-menu__item"
    role="menuitem"
    on:click={() => {
      onRename?.();
    }}
  >
    <span class="popup-menu__label">{menus.rename}</span>
  </button>
  {#if onMove !== undefined}
    {@const move = onMove}
    <hr class="popup-menu__divider" />
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={canMoveUp ? undefined : 'true'}
      aria-describedby={canMoveUp ? undefined : firstId}
      on:click={() => move('up')}
    >
      <span class="popup-menu__label">{menus.moveUp}</span>
      {#if !canMoveUp}<span id={firstId} class="popup-menu__badge" aria-hidden="true"
          >{menus.alreadyFirst}</span
        >{/if}
    </button>
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={canMoveDown ? undefined : 'true'}
      aria-describedby={canMoveDown ? undefined : lastId}
      on:click={() => move('down')}
    >
      <span class="popup-menu__label">{menus.moveDown}</span>
      {#if !canMoveDown}<span id={lastId} class="popup-menu__badge" aria-hidden="true"
          >{menus.alreadyLast}</span
        >{/if}
    </button>
  {/if}
  <!-- Every operation a narrow header drops is here, so none is lost with its button. -->
  <hr class="popup-menu__divider" />
  <button
    type="button"
    class="popup-menu__item"
    role="menuitem"
    aria-disabled={interruptTarget.allowed ? undefined : 'true'}
    aria-describedby={interruptTarget.allowed ? undefined : interruptBlockId}
    on:click={() => {
      void actions.interrupt(entry);
    }}
  >
    <span class="popup-menu__label">{buttons.interrupt}</span>
    {#if !interruptTarget.allowed}<span
        id={interruptBlockId}
        class="popup-menu__badge"
        aria-hidden="true">{describeInterruptHint(interruptTarget)}</span
      >{/if}
  </button>
  {#if offersSizeControls}
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={sizeBlock === null ? undefined : 'true'}
      aria-describedby={sizeBlock === null ? undefined : sizeBlockId}
      on:click={() => actions.minimize(entry)}
    >
      <span class="popup-menu__label">{buttons.minimize}</span>
      {#if sizeBlock !== null}<span id={sizeBlockId} class="popup-menu__badge" aria-hidden="true"
          >{sizeBlock}</span
        >{/if}
    </button>
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={sizeBlock === null ? undefined : 'true'}
      aria-describedby={sizeBlock === null ? undefined : sizeBlockId}
      on:click={() => actions.maximize(entry)}
    >
      <span class="popup-menu__label"
        >{entry.display.isMaximized ? buttons.restore : buttons.maximize}</span
      >
      {#if sizeBlock !== null}<span class="popup-menu__badge" aria-hidden="true">{sizeBlock}</span
        >{/if}
    </button>
  {/if}
  {#if ticketChip !== null && onOpenTicketChip !== undefined}
    {@const chip = ticketChip}
    {@const open = onOpenTicketChip}
    <button type="button" class="popup-menu__item" role="menuitem" on:click={() => open(chip)}>
      <span class="popup-menu__label">{menus.openPlan}</span>
    </button>
  {/if}
  {#if unknownExplanation !== null}
    <!-- Nothing to choose: the item is a stop for the arrows, so its text can be read. -->
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled="true"
      aria-describedby={whyId}
    >
      <span class="popup-menu__label">{hints.whyUnknown}</span>
      <span id={whyId} class="popup-menu__badge window-menu__explanation" aria-hidden="true"
        >{unknownExplanation}</span
      >
    </button>
  {/if}
</PopupMenu>

<style>
  .window-menu__label {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--fg-muted);
    padding: 0 var(--space-2);
  }

  .window-menu__theme-item {
    padding: var(--space-1) var(--space-2);
  }

  .window-menu__theme-label {
    color: var(--fg-default);
    font-size: var(--text-md);
  }

  .popup-menu__badge.window-menu__explanation {
    grid-column: 2 / -1;
    max-width: 320px;
  }

  .window-theme-select {
    flex: 1;
  }
</style>
