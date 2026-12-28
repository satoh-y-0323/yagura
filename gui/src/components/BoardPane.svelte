<script lang="ts">
  /**
   * The Board's pane on the right, which holds the details of a task or the text it is
   * read in. It is a side pane beside the columns, as wide as the user dragged it, and a
   * non-modal dialog over them where there is no room for both (`isOverlaid`).
   */
  import {
    clampStoredWidth,
    createStoredWidth,
    stepStoredWidth,
    storedWidthRange,
  } from '../layout/stored-width';
  import { BOARD_PANE_WIDTH } from '../plans/reading-pane-model';
  import { plans } from '../ui-messages';
  import { keepFocus } from './focus-keeper';
  import { pointerDrag, type PointerDragOptions } from './pointer-drag';

  keepFocus();

  export let id: string;
  /** The id of the heading inside that names the pane. */
  export let headingId: string;
  export let isOverlaid: boolean;
  /** The width the columns and the pane share, `null` until measured. */
  export let workWidth: number | null;

  const widthStorage = createStoredWidth(BOARD_PANE_WIDTH);
  let storedWidth = widthStorage.load();
  let isResizing = false;

  $: widthRange = storedWidthRange(BOARD_PANE_WIDTH, workWidth ?? undefined);
  $: shownWidth = isOverlaid
    ? storedWidth
    : clampStoredWidth(BOARD_PANE_WIDTH, storedWidth, workWidth ?? undefined);

  // The handle is on the pane's left edge, so moving left widens it.
  const widthDrag: PointerDragOptions<number> = {
    start: () => {
      isResizing = true;
      return shownWidth;
    },
    move: (startWidth, { dx }) => {
      storedWidth = clampStoredWidth(BOARD_PANE_WIDTH, startWidth - dx, workWidth ?? undefined);
    },
    end: () => {
      isResizing = false;
      widthStorage.save(storedWidth);
    },
  };

  function handleHandleKeydown(event: KeyboardEvent): void {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') {
      return;
    }
    event.preventDefault();
    storedWidth = stepStoredWidth(
      BOARD_PANE_WIDTH,
      shownWidth,
      event.key === 'ArrowLeft' ? 'wider' : 'narrower',
      workWidth ?? undefined
    );
    widthStorage.save(storedWidth);
  }
</script>

<aside
  {id}
  class="board-pane"
  class:board-pane--overlaid={isOverlaid}
  role={isOverlaid ? 'dialog' : undefined}
  tabindex="-1"
  aria-labelledby={headingId}
  data-focus-scope="pane"
  style:--pane-width="{shownWidth}px"
>
  {#if !isOverlaid}
    <!-- A focusable separator is a widget (WAI-ARIA window splitter); the check reads the role as static. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex a11y_no_noninteractive_element_interactions -->
    <div
      class="board-pane__handle"
      class:board-pane__handle--active={isResizing}
      role="separator"
      aria-orientation="vertical"
      aria-label={plans.taskPaneWidth}
      aria-valuenow={shownWidth}
      aria-valuemin={widthRange.min}
      aria-valuemax={Number.isFinite(widthRange.max) ? widthRange.max : undefined}
      tabindex="0"
      use:pointerDrag={widthDrag}
      on:keydown={handleHandleKeydown}
    ></div>
  {/if}
  <slot />
</aside>

<style>
  .board-pane {
    flex: 0 0 var(--pane-width);
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-canvas);
    font-size: var(--text-sm);
    /* Entry only: leaving is immediate, as not every engine can transition `display`. */
    transition: opacity var(--dur-color) var(--ease-out);
  }

  @starting-style {
    .board-pane {
      opacity: 0;
    }
  }

  /* Over the columns, never over the plan's heading. */
  .board-pane--overlaid {
    position: absolute;
    top: 0;
    bottom: 0;
    right: 0;
    width: min(var(--pane-width), 100%);
    z-index: 5;
    box-shadow: var(--shadow-overlay);
  }

  @media (prefers-reduced-motion: no-preference) {
    .board-pane--overlaid {
      transition:
        opacity var(--dur-color) var(--ease-out),
        translate var(--dur-move) var(--ease-out);
    }

    @starting-style {
      .board-pane--overlaid {
        translate: 24px 0;
      }
    }
  }

  .board-pane__handle {
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(-1 * var(--space-2) - 2px);
    z-index: 1;
    width: 12px;
    cursor: ew-resize;
    touch-action: pan-y;
  }

  .board-pane__handle:hover,
  .board-pane__handle--active {
    background-image: linear-gradient(var(--accent), var(--accent));
    background-repeat: no-repeat;
    background-position: center;
    background-size: var(--line-width-strong) 100%;
  }

  .board-pane__handle:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }
</style>
