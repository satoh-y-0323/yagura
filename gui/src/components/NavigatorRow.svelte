<script lang="ts">
  /**
   * One window in the sidebar. Display only: which part of the list it is in and
   * how bright its lamp is are decided upstream. A window that waits for the user
   * is a card or, among many, one lit line; one whose wait the user has seen is a
   * plain line, as is one at work, and one with nothing to do is its name, which
   * shares its line with others.
   */
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { RowSize } from '../sidebar/held-list';
  import type { Wait } from '../sidebar/lamp';
  import { saidBy } from '../sidebar/said';
  import { shownStatusOf } from '../shown-status';
  import type { WindowEntry } from '../stores/window-registry';
  import { STATUS_PRESENTATION } from '../status-presentation';
  import {
    describeStatus,
    describeUnknownExplanation,
    describeWait,
    describeWaited,
    describeWindowLocation,
    describeWindowRow,
    nav,
    sidebar,
  } from '../ui-messages';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import QueuedMark from './QueuedMark.svelte';
  import StatusBadge from './StatusBadge.svelte';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let entry: WindowEntry;
  export let isCurrent: boolean;
  /** The list's one Tab stop; the other rows are reached with the row keys. */
  export let isTabStop: boolean;
  /** Minimized on the canvas: drawn faint, with the minimize mark. */
  export let isMinimized: boolean;
  /** How long the window has waited for the user; `null` while it does not. */
  export let wait: Wait | null = null;
  /** Whether the user has seen that wait and put it off, so that it is not lit. */
  export let isSeen = false;
  /** Whether the row is drawn among the windows that wait. */
  export let isAmongWaiting = false;
  /** Whether it is drawn there as a card rather than one line. */
  export let isCard = false;
  /** Whether the window has nothing to do: only its name is drawn, in the quiet color. */
  export let isQuiet = false;
  /** The size the row keeps whatever its window does, `null` while the list is not held. */
  export let heldSize: RowSize | null = null;
  /** The window is closed, and a held list keeps its place. */
  export let isGone = false;
  /** A permission request from this window waits for the user. */
  export let isAwaitingPermission: boolean;
  export let onSelect: (entry: WindowEntry) => void;
  /** The `⋯` button was pressed; the menu opens beside it. */
  export let onOpenMenu: (entry: WindowEntry, anchor: HTMLButtonElement) => void;
  export let isMenuOpen = false;
  /** The row is held by a drag. */
  export let isDragging = false;
  /** The held row would land on this edge of the row. */
  export let dropEdge: 'before' | 'after' | null = null;

  // Left out when empty, as its gap would keep the names that share a line apart.
  $: hasTail =
    wait !== null || isAwaitingPermission || entry.queuedCount !== undefined || isMinimized;
  // The heading above says that a window is idle; the others there have an icon to tell them apart.
  $: hasIcon = !isQuiet || entry.detected.status !== 'idle';
  // A name that is held is as wide as it was drawn, so nothing comes to it or goes from it.
  let drawn = { hasIcon: false, hasTail: false };
  $: if (!isQuiet || heldSize === null) {
    drawn = { hasIcon, hasTail };
  }

  let menuButton: HTMLButtonElement | undefined;

  $: isLit = wait !== null && !isSeen && !isGone;
  $: said = saidBy(entry);
  $: shown = shownStatusOf(entry);
  $: explanation = describeUnknownExplanation(entry.detected, entry.displayDetectionWarning);
  // The card repeats what the window's menu says -- where it runs and why its
  // status is unknown -- and shows whole what the row may cut short.
  $: location = describeWindowLocation({ vendor: entry.displayVendor, cwd: entry.displayCwd });
  let cardDetails: readonly (UiText | DisplayLine)[];
  $: cardDetails = [isGone ? sidebar.closed : null, said, location, explanation].filter(
    (line) => line !== null
  );
  $: waitText = wait === null ? null : describeWait(wait.minutes, said);
  $: nameId = `navigator-row-name-${entry.windowId}`;
  $: waitId = `navigator-row-wait-${entry.windowId}`;
  $: whyId = `navigator-row-why-${entry.windowId}`;
  $: minimizedId = `navigator-row-minimized-${entry.windowId}`;
  $: goneId = `navigator-row-gone-${entry.windowId}`;
  $: describedBy =
    [
      isGone ? goneId : null,
      waitText === null ? null : waitId,
      explanation === null ? null : whyId,
      isMinimized ? minimizedId : null,
    ]
      .filter((id) => id !== null)
      .join(' ') || undefined;
</script>

<li
  class="navigator-row__item"
  class:navigator-row__item--waiting={isAmongWaiting}
  class:navigator-row__item--quiet={isQuiet}
  data-drop-edge={dropEdge ?? undefined}
  data-held={heldSize !== null}
  style:height={heldSize?.height}
  style:flex={isQuiet && heldSize !== null ? `0 0 ${heldSize.width}` : undefined}
>
  <button
    type="button"
    class="navigator-row"
    class:navigator-row--card={isCard}
    data-window-id={entry.windowId}
    data-lamp={isLit ? wait?.lamp : undefined}
    data-quiet={isQuiet}
    data-minimized={isMinimized}
    data-dragging={isDragging}
    aria-disabled={isGone ? 'true' : undefined}
    tabindex={isTabStop ? 0 : -1}
    aria-current={isCurrent ? 'true' : undefined}
    aria-labelledby={nameId}
    aria-describedby={describedBy}
    use:tooltip={{ text: entry.displayName, details: cardDetails, announcedElsewhere: true }}
    on:click={() => onSelect(entry)}
  >
    <span id={nameId} hidden
      >{describeWindowRow(entry.displayName, shown, isAwaitingPermission, isSeen)}</span
    >
    {#if isGone}
      <span id={goneId} hidden>{sidebar.closed}</span>
    {/if}
    {#if waitText !== null}
      <span id={waitId} hidden>{waitText}</span>
    {/if}
    {#if explanation !== null}
      <span id={whyId} hidden>{explanation}</span>
    {/if}
    {#if isMinimized}
      <span id={minimizedId} hidden>{sidebar.minimized}</span>
    {/if}
    <span class="navigator-row__line">
      {#if drawn.hasIcon}
        {#if !isLit}
          <StatusBadge status={shown} variant="icon" needsYou={false} />
        {:else}
          <!-- The whole row is lit, so its icon is not lit once more. -->
          <span class="navigator-row__icon">
            <Icon name={STATUS_PRESENTATION[entry.detected.status].icon} size="sm" />
          </span>
        {/if}
      {/if}
      <span class="navigator-row__name">{entry.displayName}</span>
      {#if !isQuiet && !isCard}
        {#if isSeen}
          <!-- Nothing else on an unlit line says that the window waits. -->
          <span class="navigator-row__said">{describeStatus(shown)}</span>
        {:else if said !== null}
          <span class="navigator-row__said">{said}</span>
        {:else if wait === null && entry.displayVendor !== null}
          <span class="navigator-row__said">{entry.displayVendor}</span>
        {/if}
      {/if}
      {#if drawn.hasTail}
        <span class="navigator-row__tail">
          {#if isAwaitingPermission}
            <span
              class="navigator-row__permission"
              use:tooltip={{ text: sidebar.awaitingPermission, announcedElsewhere: true }}
            >
              <Icon name="shield-exclamation-point" size="xs" />
            </span>
          {/if}
          <QueuedMark count={entry.queuedCount} />
          {#if isMinimized}
            <Icon name="minus" size="xs" />
          {/if}
          {#if wait !== null && wait.minutes !== null}
            <span class="navigator-row__waited">{describeWaited(wait.minutes)}</span>
          {/if}
        </span>
      {/if}
    </span>
    {#if isCard}
      <!-- The words tell a permission from an answer; the icon alone would not. -->
      <span class="navigator-row__asked">
        <span class="navigator-row__status">{describeStatus(shown)}</span>
        {#if said !== null}<span>{said}</span>{/if}
      </span>
    {/if}
  </button>
  <!-- Out of the tab order: from the keyboard, Shift+F10 and the ContextMenu key open the same menu. -->
  <IconButton
    class="btn btn-ghost navigator-row__more"
    label={nav.windowMenu}
    tabindex={-1}
    aria-haspopup="menu"
    aria-expanded={isMenuOpen}
    bind:element={menuButton}
    on:click={() => {
      if (menuButton !== undefined) {
        onOpenMenu(entry, menuButton);
      }
    }}
  >
    <Icon name="ellipsis" size="sm" />
  </IconButton>
</li>

<style>
  .navigator-row__item {
    position: relative;
    flex: 0 0 100%;
    min-width: 0;
    list-style: none;
  }

  .navigator-row__item--quiet {
    flex: 0 1 auto;
    max-width: 100%;
  }

  /* Room for the focus frame of a lit row, which is drawn outside it. */
  .navigator-row__item--waiting {
    margin-bottom: var(--space-2);
  }

  .navigator-row__item[data-held='true'] .navigator-row {
    height: 100%;
    min-height: 0;
    overflow: hidden;
  }

  .navigator-row[aria-disabled='true'] {
    opacity: 0.45;
    cursor: default;
  }

  .navigator-row__item[data-drop-edge='before'] {
    box-shadow: inset 0 var(--line-width-strong) 0 var(--accent);
  }

  .navigator-row__item[data-drop-edge='after'] {
    box-shadow: inset 0 calc(-1 * var(--line-width-strong)) 0 var(--accent);
  }

  /* On a shared line the edges to land on are the left and the right one. */
  .navigator-row__item--quiet[data-drop-edge='before'] {
    box-shadow: inset var(--line-width-strong) 0 0 var(--accent);
  }

  .navigator-row__item--quiet[data-drop-edge='after'] {
    box-shadow: inset calc(-1 * var(--line-width-strong)) 0 0 var(--accent);
  }

  .navigator-row {
    position: relative;
    display: flex;
    flex-direction: column;
    justify-content: center;
    width: 100%;
    min-height: var(--row-height);
    padding: 0 var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background-color: transparent;
    color: var(--fg-default);
    font-family: inherit;
    font-size: var(--text-sm);
    font-weight: var(--weight-regular);
    text-align: left;
    cursor: pointer;
    transition:
      background-color var(--dur-color) var(--ease-out),
      color var(--dur-color) var(--ease-out);
  }

  .navigator-row:hover {
    background-color: var(--bg-control);
  }

  .navigator-row:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .navigator-row[aria-current='true'] {
    background-color: var(--bg-control-strong);
  }

  .navigator-row[data-dragging='true'] {
    opacity: 0.6;
    cursor: grabbing;
  }

  .navigator-row[aria-current='true']::before {
    content: '';
    position: absolute;
    top: var(--space-1);
    bottom: var(--space-1);
    left: 0;
    width: 2px;
    border-radius: var(--radius-full);
    background-color: var(--accent);
  }

  .navigator-row__line {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    min-width: 0;
    white-space: nowrap;
  }

  /* What it says has no basis of its own, so it gives up its width before the name does. */
  .navigator-row__name {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-weight: var(--weight-medium);
  }

  .navigator-row[data-quiet='true'] .navigator-row__name,
  .navigator-row[data-minimized='true'] .navigator-row__name {
    font-weight: var(--weight-regular);
  }

  .navigator-row[data-quiet='true']:not([data-lamp]) .navigator-row__name,
  .navigator-row[data-minimized='true']:not([data-lamp]) .navigator-row__name {
    color: var(--fg-muted);
  }

  .navigator-row__said {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .navigator-row__tail {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-1);
    margin-left: auto;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .navigator-row__permission {
    display: inline-flex;
    color: var(--on-lamp-weak);
  }

  /* In a row the count sits bare beside its envelope, quieter than the title bar's framed mark. */
  .navigator-row__tail :global(.queued-mark) {
    padding: 0;
    border: none;
    color: inherit;
    font-size: inherit;
  }

  /* A lit row: its fill is the lamp, so all its text takes the one color that is read on it. */
  .navigator-row[data-lamp] {
    border: var(--line-width) solid var(--lamp-weak-line);
    background-color: transparent;
  }

  .navigator-row[data-lamp='weak'] {
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .navigator-row[data-lamp='strong'] {
    border-color: var(--lamp);
    background-color: var(--lamp);
    color: var(--on-lamp);
  }

  .navigator-row--card[data-lamp='strong'] {
    box-shadow: var(--lamp-glow);
  }

  .navigator-row[data-lamp]:hover {
    border-color: currentColor;
  }

  .navigator-row[data-lamp][aria-current='true'] {
    border-color: currentColor;
  }

  .navigator-row[data-lamp][aria-current='true']::before {
    background-color: currentColor;
  }

  /* Outside the row: on the strong lamp the ring would be hard to see. */
  .navigator-row[data-lamp]:focus-visible {
    outline-offset: var(--ring-offset);
  }

  .navigator-row[data-lamp] .navigator-row__said,
  .navigator-row[data-lamp] .navigator-row__tail,
  .navigator-row[data-lamp='weak'] .navigator-row__permission,
  .navigator-row[data-lamp='strong'] .navigator-row__permission {
    color: inherit;
  }

  .navigator-row__icon {
    display: inline-flex;
    flex: 0 0 auto;
  }

  .navigator-row[data-lamp='outline'] .navigator-row__icon {
    color: var(--on-lamp-weak);
  }

  .navigator-row__waited {
    font-variant-numeric: tabular-nums;
  }

  .navigator-row--card {
    gap: var(--space-1);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
  }

  .navigator-row--card .navigator-row__name {
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
  }

  .navigator-row__asked {
    display: -webkit-box;
    overflow: hidden;
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }

  .navigator-row__status {
    margin-right: var(--space-1);
    font-weight: var(--weight-semibold);
  }

  /* Revealed on hover and while focus is in the row; always there without hover. */
  .navigator-row__item :global(.navigator-row__more) {
    position: absolute;
    top: 50%;
    right: var(--space-1);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: var(--icon-button-hit-min);
    min-height: var(--icon-button-hit-min);
    padding: 0;
    background-color: var(--bg-control-strong);
    color: var(--fg-muted);
    opacity: 0;
    transform: translateY(-50%);
  }

  /* On a card it leaves the time in view. */
  .navigator-row--card + :global(.navigator-row__more) {
    top: auto;
    bottom: var(--space-1);
    transform: none;
  }

  .navigator-row__item:hover :global(.navigator-row__more),
  .navigator-row__item:focus-within :global(.navigator-row__more),
  .navigator-row__item :global(.navigator-row__more[aria-expanded='true']) {
    opacity: 1;
  }

  /* It would lie on the name. A right click opens the same menu, as does the window's header. A
     menu opened before the window fell quiet still has its button to give the focus back to. */
  @media (hover: hover) {
    .navigator-row__item--quiet :global(.navigator-row__more:not(:focus, [aria-expanded='true'])) {
      opacity: 0;
      pointer-events: none;
    }
  }

  @media (hover: none) {
    .navigator-row__item--quiet .navigator-row {
      padding-right: calc(var(--icon-button-hit-min) + var(--space-2));
    }

    .navigator-row__item :global(.navigator-row__more) {
      opacity: 1;
    }
  }

  @media (forced-colors: active) {
    .navigator-row[aria-current='true']::before {
      content: none;
    }

    .navigator-row[aria-current='true'] {
      border-left: 2px solid Highlight;
    }
  }
</style>
