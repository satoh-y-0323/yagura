<script context="module" lang="ts">
  import type { OutsideDismissReason } from './dismiss-on-outside';

  /** Why the menu asks to be closed; `choose` follows a usable item's own click handler. */
  export type CloseReason = 'escape' | 'tab' | 'choose' | OutsideDismissReason;
</script>

<script lang="ts">
  /**
   * A menu drawn in the overlay host (the open modal, else the app's overlay
   * layer), not where it is declared, so a menu opened from inside a floating
   * window or a dialog is neither clipped nor inert. Items are `role="menuitem"` (or `menuitemradio`)
   * children, optionally laid out as `popup-menu__icon`, `popup-menu__label`
   * and `popup-menu__badge`; a `<select>` is reachable like an item.
   *
   * An item that cannot act carries `aria-disabled="true"` and stays a stop for
   * the arrows and the pointer, so its reason can be read; the document's guard
   * (`unavailable-guard`) stops a press on it, and the menu stays open.
   *
   * Choosing a usable item gives focus back to `keepOpenWithin`, runs the item's
   * handler, then calls `onClose('choose')`, so callers neither close nor return
   * focus themselves. That order relies on items using an element listener
   * (`on:click`) that lets the click bubble. Whether the item was usable is
   * judged before its handler runs, so a handler that makes its own item
   * unavailable (such as one that starts sending) still closes the menu.
   *
   * However it closes, and also when that button is gone, the focus port sees to
   * it that focus is not left on nothing.
   */
  import { afterUpdate, onDestroy, tick } from 'svelte';

  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import { isImeKey } from '../keymap/key-chord';
  import { modalFocusPort } from '../session/modal-focus-port';
  import { createButtonGuard } from './answer-guard';
  import { dismissOnOutside } from './dismiss-on-outside';
  import { handleMenuKey, openingEntry, type MenuEntry } from './menu-navigation';
  import { placeMenu, type Rect } from './menu-position';
  import { countsAsOpenMenu } from './open-menus';
  import { overlayPortal } from './overlay-host';
  import { isUnavailableTarget } from './unavailable-guard';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  const ITEM = '[role="menuitem"], [role="menuitemradio"]';
  const NAVIGABLE = `${ITEM}, [role="separator"], hr, select`;
  const MENU_KEYS_ON_SELECT = new Set(['ArrowUp', 'ArrowDown', 'Home', 'End', 'Escape', 'Tab']);

  export let isOpen = false;
  /** The menu's accessible name, for one that is about something with a name. */
  export let label: UiText | DisplayLine | null = null;
  /** Viewport-relative box the menu opens next to; a point is a zero-size box. */
  export let anchor: Rect | null;
  /** The button that opens the menu: a press on it is not outside, and Tab leaves from it. */
  export let keepOpenWithin: HTMLElement | undefined = undefined;
  /**
   * What the items are, for a menu that opens where the user has just pressed: until it has been
   * before them for a moment, and again when this changes, an item is not chosen. `null` for a
   * menu that takes a choice at once.
   */
  export let guardedAs: string | null = null;
  export let onClose: (reason: CloseReason) => void;

  const guard = createButtonGuard();

  let originMarker: HTMLSpanElement | undefined;
  let menuElement: HTMLDivElement | undefined;
  let menuPosition = { left: 0, top: 0 };
  let isPlaced = false;
  /** Clicks that chose a usable item, recorded when they entered the menu. */
  const chosenClicks = new WeakSet<MouseEvent>();

  $: if (!isOpen) {
    isPlaced = false;
  }

  const focusPort = modalFocusPort();
  let reportGone: ((isPressed: boolean) => void) | null = null;
  let isClosedByPress = false;
  /** Whether an item was chosen: the menu is closing, and focus belongs to what the item does. */
  let isChosen = false;

  function followOpen(open: boolean): void {
    if (open === (reportGone !== null)) {
      return;
    }
    if (open) {
      isClosedByPress = false;
      isChosen = false;
      reportGone = focusPort?.menuOpened(keepOpenWithin ?? null) ?? null;
      return;
    }
    reportGone?.(isClosedByPress);
    reportGone = null;
  }

  $: followOpen(isOpen);

  // An owner that goes away takes its open menu with it.
  onDestroy(() => followOpen(false));

  // After the DOM update, so the menu is measured where it finally lives (the
  // overlay host may give it other inherited styles than where it is declared).
  afterUpdate(() => {
    if (!isOpen || menuElement === undefined) {
      return;
    }
    guard.look();
    if (anchor !== null) {
      const menuRect = menuElement.getBoundingClientRect();
      const next = placeMenu(
        anchor,
        { width: menuRect.width, height: menuRect.height },
        { width: window.innerWidth, height: window.innerHeight }
      );
      if (!isPlaced || next.left !== menuPosition.left || next.top !== menuPosition.top) {
        menuPosition = next;
        isPlaced = true;
      }
    }
    // After `tick`, because a menu that is still hidden cannot take focus and
    // Svelte does not run this callback again in the flush that reveals it.
    void tick().then(focusMenu);
  });

  // Not a focus trap: the menu is left on the next Tab. Focus goes to the
  // checked choice, else the first item; the menu itself takes it only when it
  // has no item, so Escape still reaches it.
  function focusMenu(): void {
    if (
      !isOpen ||
      isChosen ||
      menuElement === undefined ||
      menuElement.contains(document.activeElement)
    ) {
      return;
    }
    const elements = navigable();
    const index = openingEntry(elements.map(describeEntry));
    (index === null ? menuElement : (elements[index] ?? menuElement)).focus();
  }

  function navigable(): HTMLElement[] {
    return menuElement === undefined
      ? []
      : Array.from(menuElement.querySelectorAll<HTMLElement>(NAVIGABLE));
  }

  function describeEntry(element: HTMLElement): MenuEntry {
    if (element instanceof HTMLSelectElement) {
      return { role: 'menuitem' };
    }
    return {
      role: element instanceof HTMLHRElement ? 'separator' : element.getAttribute('role'),
      checked: element.getAttribute('aria-checked') === 'true',
    };
  }

  function handleKeyDown(event: KeyboardEvent): void {
    if (isImeKey(event)) {
      return;
    }
    // On a closed <select>, Windows and Linux change the value with the arrows, so the
    // menu keeps them; Space or Alt+Down still opens its list.
    const isOnSelect = event.target instanceof HTMLSelectElement;
    if (isOnSelect && (event.altKey || !MENU_KEYS_ON_SELECT.has(event.key))) {
      return;
    }
    const elements = navigable();
    const current = elements.findIndex((element) => element === document.activeElement);
    const outcome = handleMenuKey(event.key, elements.map(describeEntry), current);
    if (outcome === null) {
      return;
    }
    if (outcome.type === 'focus') {
      elements[outcome.index]?.focus();
      event.preventDefault();
      return;
    }
    if (outcome.restoreFocus) {
      event.preventDefault();
      keepOpenWithin?.focus();
      onClose('escape');
      return;
    }
    // The menu lives at the end of the document, so the browser's own Tab would
    // start from there; starting from the button that opened it keeps the order.
    keepOpenWithin?.focus();
    onClose('tab');
  }

  function chosenItem(event: MouseEvent): HTMLElement | null {
    const item = event.target instanceof Element ? event.target.closest(ITEM) : null;
    return item instanceof HTMLElement && !isUnavailableTarget(item) ? item : null;
  }

  // Capture runs before the item's handler, so an action that opens a dialog
  // records the opener as where focus returns, not the closing menu.
  function handleItemClickCapture(event: MouseEvent): void {
    if (chosenItem(event) === null) {
      return;
    }
    if (guardedAs !== null && !guard.accepts(event)) {
      event.stopPropagation();
      event.preventDefault();
      return;
    }
    chosenClicks.add(event);
    isChosen = true;
    keepOpenWithin?.focus();
  }

  // Not judged again here: the item's handler may already have made the item unavailable.
  // A set, not a slot: a click dispatched inside a handler must not displace this one.
  function handleItemClick(event: MouseEvent): void {
    if (chosenClicks.delete(event)) {
      onClose('choose');
    }
  }

  function handleDismiss(reason: OutsideDismissReason): void {
    // An outside press already moves focus where the user pressed.
    if (reason === 'resize') {
      keepOpenWithin?.focus();
    }
    isClosedByPress = reason === 'outside';
    onClose(reason);
  }

  // Hover and keyboard focus are one highlight: pointing at an item focuses it. Only a pointer that
  // moves points: a menu that opens or scrolls under a resting one leaves the focus to the keyboard.
  function handlePointerMove(event: PointerEvent): void {
    const item = event.target instanceof Element ? event.target.closest(ITEM) : null;
    if (item instanceof HTMLElement) {
      item.focus({ preventScroll: true });
    }
  }
</script>

<span class="popup-menu__origin" hidden bind:this={originMarker}></span>

{#if isOpen}
  <div
    class="popup-menu"
    bind:this={menuElement}
    role="menu"
    aria-label={label ?? undefined}
    tabindex="-1"
    style="left: {menuPosition.left}px; top: {menuPosition.top}px; visibility: {isPlaced ||
    anchor === null
      ? 'visible'
      : 'hidden'};"
    use:guard.watch={isPlaced ? guardedAs : null}
    use:countsAsOpenMenu
    use:overlayPortal={{ origin: originMarker ?? null, returnTo: keepOpenWithin }}
    use:dismissOnOutside={{ keepOpenWithin, onDismiss: handleDismiss }}
    on:keydown={handleKeyDown}
    on:click|capture={handleItemClickCapture}
    on:click={handleItemClick}
    on:pointermove={handlePointerMove}
  >
    <slot />
  </div>
{/if}

<style>
  .popup-menu {
    position: fixed;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: var(--menu-min-width);
    max-height: 100vh;
    padding: var(--space-1);
    overflow-y: auto;
    cursor: auto;
    user-select: text;
    background-color: var(--bg-canvas);
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-overlay);
    color: var(--fg-default);
    font-size: var(--text-sm);
    pointer-events: auto;
    z-index: var(--z-popover);
  }

  /* One row is an icon frame, a label and an optional badge on the right. The
     frame stays reserved when an item has no icon, so labels line up. */
  .popup-menu :global(.popup-menu__item) {
    display: grid;
    grid-template-columns: var(--icon-md) 1fr auto;
    align-items: center;
    column-gap: var(--space-2);
    padding: var(--space-1) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background-color: transparent;
    color: var(--fg-default);
    font-family: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }

  .popup-menu :global(.popup-menu__icon) {
    display: inline-flex;
    width: var(--icon-md);
    height: var(--icon-md);
    color: var(--fg-muted);
  }

  .popup-menu :global(.popup-menu__label) {
    grid-column: 2;
  }

  .popup-menu :global(.popup-menu__badge) {
    grid-column: 3;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .popup-menu :global(.popup-menu__item:hover),
  .popup-menu :global(.popup-menu__item:focus) {
    background-color: var(--bg-control-strong);
  }

  .popup-menu :global(.popup-menu__item:focus-visible) {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .popup-menu :global(.popup-menu__divider) {
    margin: var(--space-1) 0;
    border: none;
    border-top: var(--line-width) solid var(--line);
  }
</style>
