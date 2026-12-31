<script lang="ts">
  /**
   * One window on the map: its name, what it asks or does, its state and since when. Its size
   * and place never depend on its state; only its colors do.
   */
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { Wait } from '../sidebar/lamp';
  import { saidBy } from '../sidebar/said';
  import { shownStatusOf } from '../shown-status';
  import { STATUS_PRESENTATION } from '../status-presentation';
  import { callsYou } from '../status-tone';
  import type { WindowEntry } from '../stores/window-registry';
  import { describeStatus, describeWaited, describeWindowRow, sidebar } from '../ui-messages';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';
  import { tooltip } from './tooltip';

  keepFocus();

  export let entry: WindowEntry;
  /** The windows the user has seen and put off, which no lamp is lit for. */
  export let seen: ReadonlySet<string>;
  /** How long the state has lasted, and how bright its lamp is if it calls for the user. */
  export let elapsed: Wait;
  /** Whether the work area shows this window once the map closes. */
  export let isCurrent: boolean;
  /** The map's one Tab stop among the tiles; the others are reached with the arrow keys. */
  export let isTabStop: boolean;
  /** A permission request from this window waits for the user. */
  export let isAwaitingPermission: boolean;
  export let onOpen: (entry: WindowEntry) => void;

  let nameElement: HTMLElement | undefined;
  let saidElement: HTMLElement | undefined;
  /** Whether the tile shows less than the whole text, which its tooltip then has. */
  let isCut = false;

  $: said = saidBy(entry);
  $: status = entry.detected.status;
  $: shown = shownStatusOf(entry);
  $: isLit = callsYou(entry, seen);
  $: isSeen = seen.has(entry.windowId);
  $: isQuiet = !isLit && !isSeen && status !== 'running' && status !== 'unknown';
  $: labelId = `map-tile-label-${entry.windowId}`;
  $: saidId = `map-tile-said-${entry.windowId}`;
  $: sinceId = `map-tile-since-${entry.windowId}`;
  $: describedBy =
    [said === null ? null : saidId, elapsed.minutes === null ? null : sinceId]
      .filter((id) => id !== null)
      .join(' ') || undefined;
  let details: readonly (UiText | DisplayLine)[];
  $: details = said === null ? [] : [said];

  function lookForCut(): void {
    isCut = [nameElement, saidElement].some(
      (element) => element !== undefined && element.scrollHeight > element.clientHeight
    );
  }
</script>

<li class="map-tile__item">
  <!-- Beside the button: WebKitGTK names a button by its content once a hidden label in it changes. -->
  <span id={labelId} hidden
    >{describeWindowRow(entry.displayName, shown, isAwaitingPermission, isSeen)}</span
  >
  <button
    type="button"
    class="map-tile"
    data-map-tile={entry.windowId}
    data-focus-home={isTabStop ? '' : undefined}
    data-lamp={isLit ? elapsed.lamp : undefined}
    data-status={status}
    data-quiet={isQuiet}
    tabindex={isTabStop ? 0 : -1}
    aria-current={isCurrent ? 'true' : undefined}
    aria-labelledby={labelId}
    aria-describedby={describedBy}
    use:tooltip={isCut ? { text: entry.displayName, details, announcedElsewhere: true } : undefined}
    on:pointerenter={lookForCut}
    on:focus={lookForCut}
    on:click={() => onOpen(entry)}
  >
    <span class="map-tile__name" bind:this={nameElement}>{entry.displayName}</span>
    {#if said !== null}
      <span id={saidId} class="map-tile__said" bind:this={saidElement}>{said}</span>
    {/if}
    <span class="map-tile__state">
      <Icon name={STATUS_PRESENTATION[status].icon} size="sm" />
      <span class="map-tile__status">{describeStatus(shown)}</span>
      {#if elapsed.minutes !== null}
        <span id={sinceId} class="map-tile__since">{describeWaited(elapsed.minutes)}</span>
      {/if}
      {#if isAwaitingPermission}
        <span
          class="map-tile__permission"
          use:tooltip={{ text: sidebar.awaitingPermission, announcedElsewhere: true }}
        >
          <Icon name="shield-exclamation-point" size="sm" />
        </span>
      {/if}
    </span>
  </button>
</li>

<style>
  .map-tile__item {
    display: flex;
    min-width: 0;
    list-style: none;
  }

  /* Filled and raised above the glow of a lit tile, which would else lie under its words. */
  .map-tile {
    z-index: 1;
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    height: var(--map-tile-height);
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-chrome);
    color: var(--fg-default);
    font-family: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-regular);
    line-height: var(--leading);
    text-align: left;
    cursor: pointer;
    transition:
      background-color var(--dur-color) var(--ease-out),
      border-color var(--dur-color) var(--ease-out),
      color var(--dur-color) var(--ease-out);
  }

  .map-tile[data-status='running'] {
    border-color: transparent;
    background-color: var(--bg-control-strong);
  }

  .map-tile[data-status='unknown'] {
    border-color: var(--line-strong);
    border-style: dashed;
  }

  .map-tile[data-quiet='true'] {
    color: var(--fg-muted);
  }

  /* The same three strengths as the rows of the sidebar. */
  .map-tile[data-lamp] {
    border: var(--line-width) solid var(--lamp-weak-line);
  }

  .map-tile[data-lamp='weak'] {
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .map-tile[data-lamp='strong'] {
    z-index: 0;
    border-color: var(--lamp);
    background-color: var(--lamp);
    box-shadow: var(--lamp-glow);
    color: var(--on-lamp);
  }

  .map-tile:hover,
  .map-tile[aria-current='true'] {
    border-color: currentColor;
  }

  .map-tile[aria-current='true'] {
    border-style: solid;
  }

  /* Outside the tile: on the strong lamp the ring would be hard to see. */
  .map-tile:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .map-tile__name,
  .map-tile__said {
    display: -webkit-box;
    flex: 0 0 auto;
    overflow: hidden;
    overflow-wrap: anywhere;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }

  .map-tile__name {
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
  }

  .map-tile__state {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    margin-top: auto;
    white-space: nowrap;
  }

  .map-tile[data-lamp='outline'] .map-tile__state,
  .map-tile[data-lamp='outline'] .map-tile__permission {
    color: var(--on-lamp-weak);
  }

  /* Where the line is short of room, the time gives way and the state stays whole. */
  .map-tile__status {
    flex: 0 0 auto;
    font-weight: var(--weight-medium);
  }

  .map-tile__since {
    min-width: 0;
    margin-left: var(--space-1);
    overflow: hidden;
    text-overflow: ellipsis;
    font-variant-numeric: tabular-nums;
  }

  .map-tile__permission {
    display: inline-flex;
    flex: 0 0 auto;
    margin-left: auto;
    color: var(--on-lamp-weak);
  }

  .map-tile[data-lamp='weak'] .map-tile__permission,
  .map-tile[data-lamp='strong'] .map-tile__permission {
    color: inherit;
  }

  /* System colors drop the fills, so a wider edge tells a window that waits for the user. */
  @media (forced-colors: active) {
    .map-tile[data-lamp] {
      border-width: var(--line-width-strong);
      border-color: Highlight;
    }
  }
</style>
