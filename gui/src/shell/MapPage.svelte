<script lang="ts">
  /**
   * The map: every window at once in place of the work area, a section for each folder and in it
   * the windows in the order they were opened. Nothing here is placed by a window's state, so
   * a window stays where the user learned to find it.
   */
  import type { UiText } from '../display/ui-text';
  import { isTileKey, sectionColumns, tileKeyTarget, type TileBounds } from '../map/map-tiles';
  import type { WorkMode } from '../session/current-window';
  import { waitAt } from '../sidebar/lamp';
  import { folderOfRoom, windowsInDisplayOrder, type RoomGroup } from '../sidebar/room-groups';
  import { LIST_PARTS, type WindowSections } from '../sidebar/window-sections';
  import { statusBeganAtMs, type WindowEntry } from '../stores/window-registry';
  import { map, picker, sidebar } from '../ui-messages';
  import Icon from '../components/Icon.svelte';
  import IconButton from '../components/IconButton.svelte';
  import MapTile from '../components/MapTile.svelte';
  import { keepFocus, provideFocusRoot } from '../components/focus-keeper';
  import { focusAsLastInput } from '../components/input-modality';
  import { closeOnEscape } from '../components/panel-focus';

  /** The rooms that hold a window, each with its windows in the order they were opened. */
  export let groups: readonly RoomGroup<WindowEntry>[];
  /** Every window by its state, for how many there are of each. */
  export let sections: WindowSections<WindowEntry>;
  /** The windows the user has seen and put off, which no lamp is lit for. */
  export let seen: ReadonlySet<string>;
  /** The time now, which how long each state has lasted is read from. */
  export let nowMs: number;
  /** The window the work area shows once the map closes, `null` for none. */
  export let currentWindowId: string | null;
  /** The window the map was opened from, whose tile is the first to have the keyboard. */
  export let startWindowId: string | null;
  export let workMode: WorkMode;
  /** The windows a permission request waits on. */
  export let awaitingPermission: ReadonlySet<string>;
  export let onOpenWindow: (entry: WindowEntry) => void;
  /** Starts a new window in `folder`. */
  export let onNewWindow: (folder: string) => void;
  export let onClose: () => void;

  const COUNTED: Readonly<Record<keyof WindowSections<unknown>, (count: number) => UiText>> = {
    waiting: sidebar.waitingForYou,
    seen: map.seen,
    working: map.working,
    unknown: map.statusUnknown,
    idle: map.idle,
  };

  let sheet: HTMLElement | undefined;
  /** The tile that is the Tab stop, and its place, which the next one takes when its window ends. */
  let stop: { windowId: string | null; index: number } = { windowId: null, index: 0 };

  $: windows = windowsInDisplayOrder(groups);
  $: stopAt(startWindowId);
  $: keepStop(windows);
  let counts: readonly { part: keyof WindowSections<unknown>; text: UiText }[];
  $: counts = LIST_PARTS.flatMap((part) =>
    sections[part].length === 0 ? [] : [{ part, text: COUNTED[part](sections[part].length) }]
  );

  function stopAt(windowId: string | null): void {
    stop = { windowId, index: 0 };
  }

  function keepStop(listed: readonly WindowEntry[]): void {
    const index = listed.findIndex(({ windowId }) => windowId === stop.windowId);
    if (index !== -1) {
      stop = { windowId: stop.windowId, index };
      return;
    }
    const last = Math.max(0, listed.length - 1);
    const next = Math.min(stop.index, last);
    stop = { windowId: listed[next]?.windowId ?? null, index: next };
  }

  function tileOf(windowId: string): HTMLElement | null {
    return sheet?.querySelector<HTMLElement>(`[data-map-tile="${CSS.escape(windowId)}"]`) ?? null;
  }

  /** Where the tiles are laid out; a tile still on its way to its place counts as there. */
  function tileBounds(): TileBounds[] {
    return groups.flatMap(({ roomId, entries }) =>
      entries.flatMap(({ windowId }): TileBounds[] => {
        const tile = tileOf(windowId);
        return tile === null
          ? []
          : [
              {
                windowId,
                sectionId: roomId,
                left: tile.offsetLeft,
                top: tile.offsetTop,
                width: tile.offsetWidth,
                height: tile.offsetHeight,
              },
            ];
      })
    );
  }

  // Listened to on the sheet rather than on each tile, so the tiles stay display only.
  function tileKeys(node: HTMLElement): { destroy: () => void } {
    const handleKeyDown = (event: KeyboardEvent): void => {
      const tile =
        event.target instanceof Element
          ? event.target.closest<HTMLElement>('[data-map-tile]')
          : null;
      const windowId = tile?.dataset.mapTile;
      const hasModifier = event.altKey || event.ctrlKey || event.metaKey || event.shiftKey;
      if (windowId === undefined || hasModifier || !isTileKey(event.key)) {
        return;
      }
      event.preventDefault();
      moveTo(tileKeyTarget(tileBounds(), windowId, event.key));
    };
    const handleFocusIn = (event: FocusEvent): void => {
      const windowId = event.target instanceof HTMLElement ? event.target.dataset.mapTile : null;
      if (windowId !== undefined && windowId !== null) {
        stop = { ...stop, windowId };
        keepStop(windows);
      }
    };
    node.addEventListener('keydown', handleKeyDown);
    node.addEventListener('focusin', handleFocusIn);
    return {
      destroy: () => {
        node.removeEventListener('keydown', handleKeyDown);
        node.removeEventListener('focusin', handleFocusIn);
      },
    };
  }

  function moveTo(windowId: string): void {
    const tile = tileOf(windowId);
    if (tile !== null) {
      focusAsLastInput(tile);
    }
  }

  /** By position: a folder's id is its path, which may hold spaces an IDREF list cannot. */
  function headingId(index: number): string {
    return `map-section-${index}`;
  }

  provideFocusRoot();
  keepFocus();
</script>

<section class="map-page" data-focus-root="map" use:closeOnEscape={onClose} aria-label={map.title}>
  <header class="map-page__header">
    <h1 class="map-page__heading" tabindex="-1" data-focus-heading>
      {picker.windowCount(windows.length)}
    </h1>
    <div class="map-page__counts-room">
      {#if counts.length > 0}
        <ul class="map-page__counts">
          {#each counts as { part, text } (part)}
            <li>{text}</li>
          {/each}
        </ul>
      {/if}
      <!-- Every count as wide as it can get, so that no change of state wraps the header anew. -->
      <div class="map-page__counts map-page__counts--widest" aria-hidden="true">
        {#each LIST_PARTS as part (part)}
          <span>{COUNTED[part](windows.length)}</span>
        {/each}
      </div>
    </div>
    <button
      type="button"
      class="btn btn-secondary map-page__back"
      data-focus-home={windows.length === 0 ? '' : undefined}
      aria-keyshortcuts="Escape"
      on:click={onClose}
    >
      {workMode === 'focus' ? map.backToOne : map.backToWindows}
      <kbd class="key-hint" aria-hidden="true">{map.backKey}</kbd>
    </button>
  </header>

  <div class="map-page__scroller">
    <div class="map-page__sheet" bind:this={sheet} use:tileKeys>
      {#each groups as group, index (group.roomId)}
        <section
          class="map-page__section"
          style:--columns={sectionColumns(group.entries.length)}
          aria-labelledby={headingId(index)}
        >
          <div class="map-page__section-head">
            <h2 id={headingId(index)} class="map-page__section-title">
              <span class="map-page__section-name">{group.name}</span>
              <span class="map-page__section-count">{group.entries.length}</span>
            </h2>
            <IconButton
              class="btn btn-ghost map-page__new"
              label={map.newWindowIn(group.name)}
              on:click={() => onNewWindow(folderOfRoom(group))}
            >
              <Icon name="plus" size="sm" />
            </IconButton>
          </div>
          <ul class="map-page__tiles">
            {#each group.entries as entry (entry.windowId)}
              <MapTile
                {entry}
                {seen}
                elapsed={waitAt(statusBeganAtMs(entry), nowMs)}
                isCurrent={entry.windowId === currentWindowId}
                isTabStop={entry.windowId === stop.windowId}
                isAwaitingPermission={awaitingPermission.has(entry.windowId)}
                onOpen={onOpenWindow}
              />
            {/each}
          </ul>
        </section>
      {:else}
        <p class="map-page__empty">{sidebar.empty}</p>
      {/each}
    </div>
  </div>
</section>

<style>
  /* Fills the work area in place of the windows; the notice lane stays below it. */
  .map-page {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background-color: var(--bg-canvas);
    container-type: inline-size;
  }

  .map-page__header {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-1) var(--space-4);
    padding: var(--space-2) var(--space-3) var(--space-2) var(--space-4);
  }

  .map-page__heading {
    flex: 0 0 auto;
    margin: 0;
    color: var(--fg-default);
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
  }

  .map-page__heading:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .map-page__counts-room {
    display: grid;
    min-width: 0;
  }

  .map-page__counts {
    display: flex;
    grid-area: 1 / 1;
    flex-wrap: wrap;
    gap: 0 var(--space-3);
    margin: 0;
    padding: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
    list-style: none;
  }

  .map-page__counts--widest {
    visibility: hidden;
  }

  .map-page__back {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-2);
    margin-left: auto;
    white-space: nowrap;
  }

  /* Without room for all in one line, the counts go below the number of windows and the way back. */
  @container (inline-size < 720px) {
    .map-page__header {
      flex-wrap: wrap;
    }

    .map-page__counts-room {
      flex: 1 0 100%;
      order: 1;
    }
  }

  /* The bar keeps its room, so that the tiles hold their places when the last row comes or goes. */
  .map-page__scroller {
    flex: 1 1 auto;
    min-height: 0;
    overflow: hidden auto;
    scroll-padding: var(--space-4);
    scrollbar-gutter: stable;
  }

  /* A tile on its way is drawn larger than the sheet, which must not make the page scroll. */
  .map-page__sheet {
    position: relative;
    isolation: isolate;
    display: flex;
    flex-wrap: wrap;
    align-content: flex-start;
    gap: var(--space-3);
    box-sizing: border-box;
    min-height: 100%;
    padding: var(--space-1) var(--space-3) var(--space-3);
    overflow: hidden;
    overflow: clip;
  }

  .map-page__section {
    --section-padding: var(--space-2);
    /* What a section has besides its columns, each with the gap after it. */
    --around: calc(2 * var(--section-padding) - var(--space-2));

    flex: var(--columns) 1
      calc(var(--columns) * (var(--map-tile-min-width) + var(--space-2)) + var(--around));
    box-sizing: border-box;
    min-width: 0;
    max-width: min(
      100%,
      calc(var(--columns) * (var(--map-tile-max-width) + var(--space-2)) + var(--around))
    );
    padding: var(--section-padding);
    border-radius: var(--radius-lg);
    background-color: var(--bg-chrome);
  }

  /* Above the glow of a lit tile, as the tiles are. */
  .map-page__section-head {
    position: relative;
    z-index: 1;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0 0 var(--space-1) var(--space-1);
    background-color: var(--bg-chrome);
  }

  .map-page__section-title {
    display: flex;
    flex: 1 1 auto;
    gap: var(--space-2);
    min-width: 0;
    margin: 0;
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
  }

  .map-page__section-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .map-page__section-count {
    flex: 0 0 auto;
    color: var(--fg-muted);
    font-weight: var(--weight-regular);
    font-variant-numeric: tabular-nums;
  }

  .map-page__section-head :global(.map-page__new) {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: center;
    min-width: var(--icon-button-size);
    min-height: var(--icon-button-size);
    padding: 0;
  }

  .map-page__tiles {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(var(--map-tile-min-width), 100%), 1fr));
    gap: var(--space-2);
    margin: 0;
    padding: 0;
  }

  .map-page__empty {
    margin: var(--space-6) auto;
    color: var(--fg-muted);
  }
</style>
