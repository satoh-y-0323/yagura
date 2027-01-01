<script lang="ts">
  /**
   * One floating window: a draggable, resizable frame around the pane of a
   * single window.
   *
   * The frame owns no layout state. Pointer gestures are turned into
   * rectangles by the pure functions of `float-layout` and written straight
   * back through the registry mutators it is given, and every operation with
   * a contract goes through `window-actions`, so this component never decides
   * whether an operation is allowed.
   */
  import { onDestroy, onMount } from 'svelte';

  import {
    maximizedRect,
    moveRect,
    placedRect,
    resizeRect,
    type Rect,
    type ResizeHandle,
    type Size,
  } from '../layout/float-layout';
  import type { SessionController } from '../session/session-controller';
  import type { WindowActions } from '../session/window-actions';
  import type { Wait } from '../sidebar/lamp';
  import type { SessionStore } from '../stores/session-store';
  import type { WindowEntry } from '../stores/window-registry';
  import { bindPalette } from '../theme/theme-apply';
  import { resolveWindowPaletteFromState } from '../theme/theme-resolve';
  import type { ThemeStore } from '../theme/theme-store';
  import type { WindowTicketChip } from '../plans/owner-ticket-chip';
  import { describePaneNotice } from '../ui-messages';
  import type { DisplayLine } from '../display/untrusted-text';
  import Icon from './Icon.svelte';
  import { isPressOnControl, pointerDrag, type PointerDragOptions } from './pointer-drag';
  import TerminalPane from './TerminalPane.svelte';
  import WindowHeader from './WindowHeader.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** The registry mutators that own this window's position and size. */
  interface WindowLayoutSink {
    setWindowPosition: (windowId: string, position: { x: number; y: number }) => void;
    setWindowSize: (windowId: string, size: Size) => void;
  }

  export let entry: WindowEntry;
  export let controller: SessionController;
  export let sessionStore: SessionStore;
  /** Size of the float area the window is placed in. */
  export let area: Size;
  export let layout: WindowLayoutSink;
  export let actions: WindowActions;
  /** The application theme store; this window reads and overrides it. */
  export let themeStore: ThemeStore;
  /** Whether the window is shown; `false` while it is minimized. */
  export let isVisible = true;
  /** Whether keyboard operations currently act on this window. */
  export let isCurrent = false;
  /**
   * Whether the window fills the area (Focus): it is drawn at the area bounds
   * and offers no move or resize, so the canvas placement is neither read nor written.
   */
  export let fillsArea = false;
  /** What the window's CLI is called, `null` when it has none. */
  export let cliName: DisplayLine | null;
  /** How long the window's status has lasted. */
  export let elapsed: Wait;
  /** The windows the user has seen and put off, which no lamp is lit for. */
  export let seen: ReadonlySet<string>;
  /** Shows every window on the map. */
  export let onSeeAll: () => void;
  /** Shows this window alone; `null` where the windows are not shown together. */
  export let onShowOnly: (() => void) | null;
  /** Callback to open the rename dialog for this window. */
  export let onRename: (() => void) | undefined = undefined;
  /** Begins continuing this window's work in another CLI. */
  export let onContinue: (() => void) | undefined = undefined;
  /** The reference of a plan the window owns, `null` when it owns none with one. */
  export let ticketChip: WindowTicketChip | null = null;
  export let onOpenTicketChip: ((chip: WindowTicketChip) => void) | undefined = undefined;
  /**
   * Called once a press on the window has been released; `pressOnControl` says
   * whether it landed on a control that owns its focus. Not called for a
   * cancelled press.
   */
  export let onPressed: (pressOnControl: boolean) => void;

  const RESIZE_HANDLES: readonly ResizeHandle[] = [
    'top',
    'right',
    'bottom',
    'left',
    'top-left',
    'top-right',
    'bottom-left',
    'bottom-right',
  ];

  /** The subtree the window palette is written to; see the theme scope below. */
  let themeScope: HTMLDivElement;
  let unbindWindowPalette: (() => void) | null = null;

  $: rect = fillsArea ? maximizedRect(area) : placedRect(entry.display, area);
  $: notice = describePaneNotice($sessionStore.phase);

  // The scope element only exists once the window is in the DOM, so the
  // palette is bound from `onMount` rather than at initialization.
  onMount(() => {
    unbindWindowPalette = bindPalette(
      themeStore,
      (state) => resolveWindowPaletteFromState(state, entry.vendor, entry.windowId),
      themeScope
    );
  });

  onDestroy(() => {
    unbindWindowPalette?.();
    unbindWindowPalette = null;
    // The override outlives the window otherwise: the store keys them by
    // window id, and ids are not reused but the entry would linger.
    themeStore.setWindowOverride(entry.windowId, null);
  });

  /** The press in progress on this window, recorded when it starts. */
  let press: { pointerId: number; onControl: boolean } | null = null;

  function raise(event: PointerEvent): void {
    // Only the primary button chooses the window for typing: a secondary press
    // opens a context menu that must keep the focus it takes.
    press =
      event.button === 0
        ? { pointerId: event.pointerId, onControl: isPressOnControl(event.target) }
        : null;
    actions.goTo(entry);
  }

  // Reported on release rather than on press: the browser's own focus handling
  // of the press (the mousedown default) has finished by then and would
  // otherwise undo a move asked for at pointerdown.
  function reportPress(event: PointerEvent): void {
    if (press?.pointerId !== event.pointerId) {
      return;
    }
    const { onControl } = press;
    press = null;
    onPressed(onControl);
  }

  function forgetPress(event: PointerEvent): void {
    if (press?.pointerId === event.pointerId) {
      press = null;
    }
  }

  /**
   * Focus can enter the window without a pointer (keyboard, programmatic), so
   * it raises here too; a current window is already raised, and raising it on
   * every focus move would update the store for nothing.
   */
  function raiseOnFocusIn(): void {
    if (!isCurrent) {
      actions.goTo(entry);
    }
  }

  /** The rect a move or resize starts from, or null while drawn at the area bounds. */
  function gestureStartRect(): Rect | null {
    // A gesture on a window drawn at the area bounds would write coordinates
    // that are not the ones on screen.
    return fillsArea || entry.display.isMaximized ? null : rect;
  }

  const moveDrag: PointerDragOptions<Rect> = {
    start: (event) => {
      // Capturing the pointer here would swallow the interaction with the
      // controls the header contains: its buttons, and the menu they open, which
      // is mounted inside the header as a descendant of WindowControls.
      if (isPressOnControl(event.target)) {
        return null;
      }
      return gestureStartRect();
    },
    move: (startRect, delta) => {
      layout.setWindowPosition(entry.windowId, moveRect(area, startRect, delta).position);
    },
  };

  function resizeDrag(handle: ResizeHandle): PointerDragOptions<Rect> {
    return {
      start: gestureStartRect,
      move: (startRect, delta) => {
        const resized = resizeRect(area, startRect, delta, handle);
        layout.setWindowPosition(entry.windowId, resized.position);
        layout.setWindowSize(entry.windowId, resized.size);
      },
    };
  }
</script>

<article
  class="float-window"
  aria-label={entry.displayName}
  data-window-frame={entry.windowId}
  class:float-window--card={!fillsArea}
  class:float-window--current={!fillsArea && isCurrent}
  class:float-window--hidden={!isVisible}
  style="left: {rect.position.x}px; top: {rect.position.y}px; width: {rect.size
    .width}px; height: {rect.size.height}px; --window-height: {rect.size.height}px; z-index: {entry
    .display.zOrder};"
  on:pointerdown|capture={raise}
  on:pointerup|capture={reportPress}
  on:pointercancel|capture={forgetPress}
  on:focusin={raiseOnFocusIn}
>
  <!-- The window palette is written here, not on the article: the frame keeps
       the application palette so a window never loses its outline.
       `display: contents` keeps the wrapper out of the layout. -->
  <div class="float-window__theme-scope" bind:this={themeScope}>
    <div
      class="float-window__drag"
      class:float-window__drag--movable={!fillsArea && !entry.display.isMaximized}
      role="presentation"
      use:pointerDrag={moveDrag}
    >
      <WindowHeader
        {entry}
        {actions}
        {themeStore}
        {cliName}
        {seen}
        {elapsed}
        {onSeeAll}
        {onShowOnly}
        {onRename}
        {onContinue}
        {ticketChip}
        {onOpenTicketChip}
        variant={fillsArea ? 'focus' : 'canvas'}
      />
    </div>

    {#if notice !== null}
      <p class="float-window__notice" role="status">
        <Icon name="triangle-exclamation-point" size="sm" />
        <span class="float-window__notice-text">{notice}</span>
      </p>
    {/if}

    <slot name="band" />

    <TerminalPane
      {controller}
      {isVisible}
      {themeStore}
      windowId={entry.windowId}
      vendor={entry.vendor}
    />

    {#if !fillsArea}
      {#each RESIZE_HANDLES as handle (handle)}
        <!-- Pointer-only affordance: keyboard move/resize belongs to the shortcut
             layer, so the grips are not exposed to assistive technology. -->
        <div
          class="float-window__grip float-window__grip--{handle}"
          aria-hidden="true"
          use:pointerDrag={resizeDrag(handle)}
        ></div>
      {/each}
    {/if}
  </div>
</article>

<style>
  .float-window {
    position: absolute;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background-color: var(--bg-canvas);
  }

  .float-window--card {
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
  }

  .float-window--current {
    border-color: var(--line-strong);
  }

  .float-window--hidden {
    display: none;
  }

  /* Carries the window palette without taking part in the layout, so the
     frame above it keeps the application palette. */
  .float-window__theme-scope {
    display: contents;
  }

  .float-window__drag {
    display: flex;
    flex-direction: column;
    flex: 0 0 auto;
    min-width: 0;
    touch-action: none;
    user-select: none;
  }

  .float-window__drag--movable {
    cursor: move;
  }

  .float-window__notice {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 28px;
    margin: 0;
    padding: 0 var(--space-3);
    border-bottom: var(--line-width) solid var(--line);
    background-color: var(--bg-control);
    color: var(--fg-default);
    font-size: var(--text-xs);
  }

  .float-window__notice :global(svg) {
    color: var(--fg-default);
  }

  .float-window__notice-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Room around the terminal's cells; the pane measures its own padding when it fits. Less on the
     right, where the part of a column that does not fit is left empty too. */
  .float-window :global(.terminal-pane) {
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
  }

  .float-window__grip {
    position: absolute;
    touch-action: none;
  }

  .float-window__grip--top,
  .float-window__grip--bottom {
    left: 6px;
    right: 6px;
    height: 6px;
    cursor: ns-resize;
  }

  .float-window__grip--left,
  .float-window__grip--right {
    top: 6px;
    bottom: 6px;
    width: 6px;
    cursor: ew-resize;
  }

  .float-window__grip--top {
    top: 0;
  }

  .float-window__grip--bottom {
    bottom: 0;
  }

  .float-window__grip--left {
    left: 0;
  }

  .float-window__grip--right {
    right: 0;
  }

  .float-window__grip--top-left,
  .float-window__grip--top-right,
  .float-window__grip--bottom-left,
  .float-window__grip--bottom-right {
    width: 12px;
    height: 12px;
  }

  .float-window__grip--top-left {
    top: 0;
    left: 0;
    cursor: nwse-resize;
  }

  .float-window__grip--top-right {
    top: 0;
    right: 0;
    cursor: nesw-resize;
  }

  .float-window__grip--bottom-left {
    bottom: 0;
    left: 0;
    cursor: nesw-resize;
  }

  .float-window__grip--bottom-right {
    bottom: 0;
    right: 0;
    cursor: nwse-resize;
  }
</style>
