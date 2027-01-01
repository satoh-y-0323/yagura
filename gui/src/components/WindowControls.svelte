<script lang="ts">
  /**
   * The two buttons of one window header -- the one that shows every window, and the
   * `⋯` menu's -- with the menu they open, so the menu has exactly one owner and no
   * caller ever holds its anchor. The menu has every operation on the window; a header
   * too narrow for both buttons (`WindowHeader`) keeps `⋯`.
   *
   * Each button carries `data-window-control`: focus left on one is not an
   * input target (`isInputTarget` in `focus-moves.ts`), because the window it
   * acts on can change under it. What was opened from one gives focus back to it.
   * The menu items do not carry it.
   */
  import type { DisplayLine } from '../display/untrusted-text';
  import type { WindowActions } from '../session/window-actions';
  import type { WindowTicketChip } from '../plans/owner-ticket-chip';
  import type { ThemeStore } from '../theme/theme-store';
  import { windowThemeOptions } from '../theme/window-theme-options';
  import { nav, workArea } from '../ui-messages';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import WindowMenu from './WindowMenu.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /**
   * The window the buttons act on, read back from `WindowActions` rather than
   * from the registry module: every item hands the entry straight to an
   * action, so the store stays out of this import graph.
   */
  type ControlledWindow = Parameters<WindowActions['goTo']>[0];

  export let entry: ControlledWindow;
  export let actions: WindowActions;
  /** The application theme store; the menu reads and overrides it. */
  export let themeStore: ThemeStore;
  /** Whether the menu offers minimize and maximize. */
  export let offersSizeControls: boolean;
  /** Shows every window on the map. */
  export let onSeeAll: () => void;
  /** Shows this window alone; `null` where the windows are not shown together. */
  export let onShowOnly: (() => void) | null;
  /** What the menu calls the window's CLI, `null` when it has none. */
  export let cliName: DisplayLine | null;
  /** Callback to open the rename dialog for this window. */
  export let onRename: (() => void) | undefined = undefined;
  /** Begins continuing this window's work in another CLI. */
  export let onContinue: (() => void) | undefined = undefined;
  /** The reference of a plan this window owns, and what choosing it in the menu does. */
  export let ticketChip: WindowTicketChip | null = null;
  export let onOpenTicketChip: ((chip: WindowTicketChip) => void) | undefined = undefined;

  let isMenuOpen = false;
  let menuAnchor: HTMLButtonElement | undefined;

  $: windowThemeValue = $themeStore.windowOverrides[entry.windowId] ?? '';
  $: themeOptions = windowThemeOptions($themeStore.userPalettes);

  function handleThemeChange(event: Event & { currentTarget: HTMLSelectElement }): void {
    const value = event.currentTarget.value;
    themeStore.setWindowOverride(entry.windowId, value === '' ? null : value);
  }
</script>

<div class="window-controls">
  <IconButton
    data-window-control
    class="btn btn-secondary window-controls__view"
    label={workArea.seeAllWindows}
    on:click={onSeeAll}
  >
    <Icon name="layout-grid" size="sm" />
    <span class="window-controls__view-word">{workArea.seeAll}</span>
  </IconButton>
  <IconButton
    data-window-control
    data-window-menu
    class="window-controls__button"
    label={nav.windowMenu}
    aria-haspopup="menu"
    aria-expanded={isMenuOpen}
    bind:element={menuAnchor}
    on:click={() => {
      isMenuOpen = !isMenuOpen;
    }}
  >
    <Icon name="ellipsis" size="md" />
  </IconButton>

  <WindowMenu
    {entry}
    {actions}
    {cliName}
    {offersSizeControls}
    {onSeeAll}
    {onShowOnly}
    {ticketChip}
    {onOpenTicketChip}
    isOpen={isMenuOpen}
    anchor={menuAnchor}
    onClose={() => {
      isMenuOpen = false;
    }}
    themeValue={windowThemeValue}
    {themeOptions}
    onThemeChange={handleThemeChange}
    onRename={() => onRename?.()}
    onContinue={() => onContinue?.()}
  />
</div>

<style>
  .window-controls {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }

  .window-controls :global(.window-controls__view) {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--icon-button-size);
    padding: 0 var(--space-2);
    white-space: nowrap;
  }
</style>
