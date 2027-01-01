<script lang="ts">
  /**
   * The sidebar, the one column on the left: where to go on top, then the window
   * list, the windows that wait for the user first and then the ones whose wait the user
   * has seen, with its rooms below. In a narrow application it is a strip that keeps the
   * same buttons as icons, how many windows wait to be seen and the way to the next one,
   * and opens the list over the work area. It draws what the shell derived and calls back.
   *
   * The shell fills the slot `places` (the windows, the Board and Chat) and the slot
   * `tools` (the notifications and Settings), which are drawn in the list and in the strip alike.
   */
  import { beforeUpdate, tick } from 'svelte';

  import Icon from '../components/Icon.svelte';
  import IconButton from '../components/IconButton.svelte';
  import NavigatorRow from '../components/NavigatorRow.svelte';
  import PopupMenu from '../components/PopupMenu.svelte';
  import WindowMenu from '../components/WindowMenu.svelte';
  import { tooltip } from '../components/tooltip';
  import type { Rect } from '../components/menu-position';
  // The small-size glyph the .ico also uses at 16-32px; the master icon blurs at this size.
  import appMark from '../../src-tauri/icons/icon-small.svg';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { ActionVerdict } from '../keymap/action-availability';
  import { ariaKeyShortcutsOf, chordText, isImeKey } from '../keymap/key-chord';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import type { WorkMode } from '../session/current-window';
  import type { WindowTicketChip } from '../plans/owner-ticket-chip';
  import type { RoomActions } from '../session/room-actions';
  import type { WindowActions } from '../session/window-actions';
  import { heldSections, type HeldList, type RowSize } from '../sidebar/held-list';
  import { waitAt } from '../sidebar/lamp';
  import type { RoomGroup } from '../sidebar/room-groups';
  import {
    orderIndexAtSlot,
    resolveDropIndex,
    rowKeyTarget,
    rowTabStop,
    type Point,
    type RowBounds,
    type RowKey,
  } from '../sidebar/row-order';
  import {
    cardCount,
    listedWindows,
    listLines,
    type ListLine,
    type WindowSections,
  } from '../sidebar/window-sections';
  import { shownSidebarWidth, SIDEBAR_STRIP_WIDTH } from '../layout/sidebar-width';
  import { cliNameOf, waitBeganAtMs, type WindowEntry } from '../stores/window-registry';
  import type { ThemeStore } from '../theme/theme-store';
  import { windowThemeOptions } from '../theme/window-theme-options';
  import {
    describeActionBlock,
    describeRoomTitle,
    describeWaited,
    hints,
    picker,
    sidebar,
  } from '../ui-messages';
  import { compareAfterFlush, keepFocus } from '../components/focus-keeper';
  import { sharedInputModality } from '../components/input-modality';
  import { dismissOnOutside, isOutside } from '../components/dismiss-on-outside';
  import { endSlides, rowPlaces, slideRows, type RowPlaces } from '../components/row-motion';
  import { needsYou } from '../status-tone';

  keepFocus();

  /** The narrowest list with room for the application's mark and for the filter's words. */
  const ROOMY_MIN_WIDTH = 280;

  export let entries: readonly WindowEntry[];
  /** Whether a window list was read since the app started; until then none is counted. */
  export let isWindowListRead: boolean;
  /** The parts of the list; while the pointer is on the list they are drawn as it came to them. */
  export let sections: WindowSections<WindowEntry>;
  /** The windows the user has seen and put off, which no lamp is lit for. */
  export let seen: ReadonlySet<string>;
  /** The time now, which how long a window has waited is read from. */
  export let nowMs: number;
  /** Every room that holds a window. */
  export let groups: readonly RoomGroup<WindowEntry>[];
  /** The user's order of the windows; a reorder hands back a position in it. */
  export let order: readonly string[];
  export let currentWindowId: string | null;
  export let workMode: WorkMode;
  /** The windows a permission request waits on. */
  export let awaitingPermission: ReadonlySet<string>;
  /** Whether the Needs you filter is on. */
  export let onlyNeedsYou: boolean;
  /** Whether the application is too narrow for the list, so that a strip stands in for it. */
  export let isStrip: boolean;
  /** Whether the list is open over the work area beside the strip. */
  export let isListOpen: boolean;
  export let onOpenList: () => void;
  /** Closes the list over the work area; focus goes back to the strip when it was in the list. */
  export let onCloseList: (reason: 'escape' | 'away') => void;
  export let roomActions: RoomActions;
  /** The operations of the row menu. */
  export let windowActions: WindowActions;
  /** What the CLI of each vendor is called, by vendor. */
  export let cliNames: ReadonlyMap<string, DisplayLine>;
  /** Shows every window on the map, which starts at the one it is called for; `null` while it is shown. */
  export let onSeeAll: ((entry: WindowEntry) => void) | null;
  /** Shows the window it is called for alone; `null` where the windows are not shown together. */
  export let onShowOnly: ((entry: WindowEntry) => void) | null;
  /** The reference badge of each owner window, by window id; the row menu opens its plan. */
  export let ticketChips: ReadonlyMap<string, WindowTicketChip>;
  export let onOpenTicketChip: (chip: WindowTicketChip) => void;
  /** The application theme store; the row menu reads and overrides it. */
  export let themeStore: ThemeStore;
  /** The width the user gave the sidebar, in pixels. */
  export let width: number;
  /** Told the width the list is drawn in, for the shell's divider; see `shownSidebarWidth`. */
  export let onShownWidth: (shownWidth: number) => void;
  /** The sidebar element, for the shell's focus moves. */
  export let element: HTMLElement | null = null;
  export let onToggleNeedsYou: () => void;
  export let onSelectWindow: (entry: WindowEntry) => void;
  export let onChooseWorkMode: (mode: WorkMode) => void;
  /** Whether the view menu's Tile does anything now, judged as the shortcut runner judges it. */
  export let tileAvailability: ActionVerdict;
  /** Whether a room's Tile, Minimize all and Show all, and a row's Minimize and Maximize, can act now. */
  export let roomArrangeAvailability: ActionVerdict;
  export let onTileWindows: () => void;
  export let onNewWindow: () => void;
  /** The chord that opens the window picker, `null` while the user has it switched off. */
  export let goToWindowChord: string | null;
  /** The chord that goes to the next waiting window, `null` while the user has it switched off. */
  export let nextWaitingChord: string | null;
  export let platform: KeyboardPlatform;
  /** Goes to the next window that waits for the user, as its key does. */
  export let onNextWaiting: () => void;
  /** Opens the window picker, as its key does. */
  export let onGoToWindow: () => void;
  export let onOpenChat: (roomId: string) => void;
  export let onRenameWindow: (entry: WindowEntry) => void;
  export let onContinueWindow: (entry: WindowEntry) => void;
  /** Moves a window to `targetIndex` of {@link order}. */
  export let onMoveWindow: (windowId: string, targetIndex: number) => void;

  /** A row menu: the row it belongs to, the button it returns to, and a pointer's point. */
  interface RowMenu {
    windowId: string;
    anchor: HTMLButtonElement;
    at: Rect | null;
  }

  /** A press on a row, which becomes a drag once it leaves the threshold. */
  interface RowDrag {
    pointerId: number;
    windowId: string;
    origin: Point;
    slot: number | null;
  }

  const ROW_KEYS: readonly string[] = [
    'ArrowUp',
    'ArrowLeft',
    'ArrowDown',
    'ArrowRight',
    'Home',
    'End',
  ] satisfies RowKey[];
  const ROW = 'button[data-window-id]';

  /** The heading of each part; the one of the windows that call for the user is their number. */
  const TITLES: Readonly<Record<keyof WindowSections<unknown>, UiText | null>> = {
    waiting: null,
    seen: sidebar.seen,
    working: sidebar.working,
    unknown: sidebar.statusUnknown,
    idle: sidebar.idle,
  };

  let listElement: HTMLElement | undefined;
  /** The list with its header, rooms and buttons: all that the strip stands in for. */
  let bodyElement: HTMLElement | undefined;
  let bodyWidth: number | null = null;
  let listOpener: HTMLButtonElement | undefined;
  /** The list as the pointer came to it, `null` while it is elsewhere or the keyboard is in use. */
  let held: HeldList<WindowEntry> | null = null;
  let rowMenu: RowMenu | null = null;
  let drag: RowDrag | null = null;
  /** The row a drag just ended on, whose trailing click must not select it. */
  let draggedRowId: string | null = null;
  /** The row a row key last moved to; it holds the Tab stop until the current window changes. */
  let movedRowId: string | null = null;

  function forgetMovedRow(_currentWindowId: string | null): void {
    movedRowId = null;
  }

  let viewButton: HTMLButtonElement | undefined;
  let isViewMenuOpen = false;
  let menuRoomId: string | null = null;
  let menuAnchor: Rect | null = null;
  let menuTrigger: HTMLElement | undefined;

  $: waitingCount = sections.waiting.length;
  // The ones the user has seen are gone to as well, once no other waits.
  $: nextBlock =
    waitingCount === 0 && sections.seen.length === 0 ? sidebar.nobodyWaiting : undefined;
  $: drawnSections = held === null ? sections : heldSections(held.sections, entries);
  $: cards = cardCount(drawnSections.waiting.length);
  $: openIds = new Set(entries.map((entry) => entry.windowId));
  // Held, the list may have no heading that counts them.
  $: isWaitUntold = held !== null && waitingCount > 0 && drawnSections.waiting.length === 0;
  // The first has waited longest, so its lamp is the brightest.
  $: longestWait = waitingCount === 0 ? null : waitOf(sections.waiting[0], nowMs);
  $: shownWidth = shownSidebarWidth(width, bodyWidth);
  $: onShownWidth(shownWidth);
  $: isRoomy = shownWidth >= ROOMY_MIN_WIDTH;
  // The list has a part for these; the strip has no other place that tells them.
  $: hasUntoldUnknown = isStrip && !isListOpen && waitingCount === 0 && sections.unknown.length > 0;
  $: isCanvas = workMode === 'canvas';
  $: goToWindowKey = goToWindowChord === null ? null : chordText(goToWindowChord, platform);
  $: goToWindowHint =
    goToWindowKey === null
      ? sidebar.goToWindow
      : sidebar.withKey(sidebar.goToWindow, goToWindowKey);
  $: nextWaitingHint =
    nextWaitingChord === null
      ? undefined
      : sidebar.withKey(sidebar.nextWaiting, chordText(nextWaitingChord, platform));
  let lines: readonly ListLine<WindowEntry>[];
  $: lines = listLines(drawnSections);
  // The room menu goes when its room, or the list that draws it, does.
  $: menuGroup = onlyNeedsYou ? undefined : groups.find((group) => group.roomId === menuRoomId);
  $: if (menuRoomId !== null && menuGroup === undefined) {
    closeRoomMenu();
  }
  $: viewAnchor = isViewMenuOpen && viewButton ? rectOf(viewButton) : null;
  // Why a view or room menu item cannot act now; its badge shows it and describes the item.
  $: tileBlock = tileAvailability.ok ? null : describeActionBlock(tileAvailability.reason);
  $: roomTileBlock = roomArrangeAvailability.ok
    ? null
    : describeActionBlock(roomArrangeAvailability.reason);
  $: minimizeAllBlock =
    roomTileBlock ??
    (menuGroup !== undefined && menuGroup.minimized === menuGroup.entries.length
      ? sidebar.allMinimized
      : null);
  $: showAllBlock =
    roomTileBlock ??
    (menuGroup !== undefined && menuGroup.minimized === 0 ? sidebar.noneMinimized : null);

  const TILE_BLOCK_ID = 'navigator-tile-block';
  const ROOM_TILE_BLOCK_ID = 'navigator-room-tile-block';
  const MINIMIZE_ALL_BLOCK_ID = 'navigator-minimize-all-block';
  const SHOW_ALL_BLOCK_ID = 'navigator-show-all-block';
  $: walkOrder = listedWindows(drawnSections).map((entry) => entry.windowId);
  // Selecting a window hands the Tab stop back to the current window.
  $: forgetMovedRow(currentWindowId);
  $: tabStopId = rowTabStop(walkOrder, movedRowId ?? currentWindowId);
  $: menuEntry =
    rowMenu === null ? undefined : entries.find((entry) => entry.windowId === rowMenu?.windowId);
  $: if (rowMenu !== null && (menuEntry === undefined || !walkOrder.includes(rowMenu.windowId))) {
    closeRowMenu();
  }
  $: menuThemeValue =
    menuEntry === undefined ? '' : ($themeStore.windowOverrides[menuEntry.windowId] ?? '');
  $: menuThemeOptions = windowThemeOptions($themeStore.userPalettes);
  $: menuMoves =
    menuEntry === undefined ? null : rowMoves(menuEntry.windowId, order, drawnSections);
  $: dropMark = drag === null ? null : dropMarkOf(drag, drawnSections);
  // What every row's props are drawn from; one object so the rows re-render when any part changes.
  $: rowContext = {
    currentWindowId,
    tabStopId,
    isCanvas,
    awaitingPermission,
    menuWindowId: rowMenu?.windowId,
    dropMark,
    draggingWindowId: drag?.windowId,
    sizes: held?.sizes,
    openIds,
  };

  /** The props every row takes, so the parts of the list draw their rows alike. */
  function rowProps(entry: WindowEntry, context: typeof rowContext) {
    const id = entry.windowId;
    return {
      entry,
      isCurrent: id === context.currentWindowId,
      isTabStop: id === context.tabStopId,
      isMinimized: context.isCanvas && entry.display.isMinimized,
      isAwaitingPermission: context.awaitingPermission.has(id),
      onSelect: selectRow,
      onOpenMenu: toggleRowMenu,
      isMenuOpen: context.menuWindowId === id,
      heldSize: context.sizes?.get(id) ?? null,
      isGone: !context.openIds.has(id),
      isDragging: context.dropMark !== null && context.draggingWindowId === id,
      dropEdge: context.dropMark?.windowId === id ? context.dropMark.edge : null,
    };
  }

  function waitOf(entry: WindowEntry | undefined, now: number) {
    return waitAt(entry === undefined ? null : waitBeganAtMs(entry), now);
  }

  function rectOf(target: HTMLElement): Rect {
    const rect = target.getBoundingClientRect();
    return { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
  }

  /** By position: a folder's id is its path, which may hold spaces an IDREF list cannot. */
  function roomElementId(part: string, index: number): string {
    return `navigator-room-${part}-${index}`;
  }

  function closeViewMenu(): void {
    isViewMenuOpen = false;
  }

  function openRoomMenu(roomId: string, event: MouseEvent): void {
    const trigger = event.currentTarget instanceof HTMLElement ? event.currentTarget : undefined;
    if (menuRoomId === roomId && trigger === menuTrigger) {
      closeRoomMenu();
      return;
    }
    menuRoomId = roomId;
    menuAnchor =
      trigger === undefined
        ? { left: event.clientX, top: event.clientY, width: 0, height: 0 }
        : rectOf(trigger);
    menuTrigger = trigger;
  }

  function closeRoomMenu(): void {
    menuRoomId = null;
    menuAnchor = null;
    menuTrigger = undefined;
  }

  function rowButton(windowId: string): HTMLButtonElement | null {
    return (
      listElement?.querySelector<HTMLButtonElement>(
        `${ROW}[data-window-id="${CSS.escape(windowId)}"]`
      ) ?? null
    );
  }

  function rowButtonOf(target: EventTarget | null): HTMLButtonElement | null {
    const row = target instanceof Element ? target.closest<HTMLButtonElement>(ROW) : null;
    return row !== null && listElement?.contains(row) === true ? row : null;
  }

  function isRowKey(key: string): key is RowKey {
    return ROW_KEYS.includes(key);
  }

  /**
   * The rows `windowId` can be moved among: its own part of the list. `null` for a
   * window that waits, seen or not, whose place is how long it has waited.
   */
  function movableRows(windowId: string, parts: WindowSections<WindowEntry>): string[] | null {
    const part = [parts.working, parts.unknown, parts.idle].find((entries) =>
      entries.some((entry) => entry.windowId === windowId)
    );
    return part?.map((entry) => entry.windowId) ?? null;
  }

  function moveRow(windowId: string, rows: readonly string[], slot: number): void {
    const targetIndex = orderIndexAtSlot(order, rows, windowId, slot);
    if (targetIndex !== null) {
      releaseList();
      onMoveWindow(windowId, targetIndex);
    }
  }

  /** Whether each Move item would change the order; `null` for a window that cannot be moved. */
  function rowMoves(
    windowId: string,
    from: readonly string[],
    parts: WindowSections<WindowEntry>
  ): { up: boolean; down: boolean } | null {
    const rows = movableRows(windowId, parts);
    if (rows === null) {
      return null;
    }
    const at = rows.indexOf(windowId);
    const moves = (slot: number): boolean => orderIndexAtSlot(from, rows, windowId, slot) !== null;
    return { up: moves(at - 1), down: moves(at + 1) };
  }

  function moveFromRowMenu(direction: 'up' | 'down'): void {
    chooseFromRowMenu(({ windowId }) => {
      const rows = movableRows(windowId, drawnSections) ?? [];
      moveRow(windowId, rows, rows.indexOf(windowId) + (direction === 'up' ? -1 : 1));
    });
  }

  function openRowMenu(windowId: string, anchor: HTMLButtonElement, at: Rect | null): void {
    // Opening again from the same row, as the contextmenu event after a menu key does, keeps the menu.
    if (rowMenu !== null && rowMenu.anchor === anchor) {
      return;
    }
    rowMenu = { windowId, anchor, at };
  }

  function toggleRowMenu(entry: WindowEntry, anchor: HTMLButtonElement): void {
    if (rowMenu !== null && rowMenu.anchor === anchor) {
      closeRowMenu();
      return;
    }
    openRowMenu(entry.windowId, anchor, null);
  }

  function closeRowMenu(): void {
    rowMenu = null;
  }

  /** Acts on the row the menu is open on; the menu itself closes and returns focus. */
  function chooseFromRowMenu(action: (entry: WindowEntry) => void): void {
    const menu = rowMenu;
    const entry = menuEntry;
    if (menu === null || entry === undefined) {
      return;
    }
    action(entry);
    // A reordered list may move the focused row's node, which drops its focus.
    void tick().then(() => {
      if (menu.anchor.isConnected && document.activeElement === document.body) {
        menu.anchor.focus();
      }
    });
  }

  /** {@link chooseFromRowMenu} as the handler of an item. */
  function chooserFromRowMenu(action: (entry: WindowEntry) => void): () => void {
    return () => chooseFromRowMenu(action);
  }

  function handleThemeChange(event: Event & { currentTarget: HTMLSelectElement }): void {
    const value = event.currentTarget.value;
    if (rowMenu !== null) {
      themeStore.setWindowOverride(rowMenu.windowId, value === '' ? null : value);
    }
  }

  /** Holds the list as it is now, if a mouse or a pen is what moves on it: a finger does not hover. */
  function holdList(event: PointerEvent): void {
    if (held !== null || event.pointerType === 'touch') {
      return;
    }
    endSlides(listElement, ITEM);
    const sizes = new Map<string, RowSize>();
    for (const item of listElement?.querySelectorAll<HTMLElement>(ITEM) ?? []) {
      const windowId = keyOfItem(item);
      if (windowId !== null) {
        // The computed style rounds them, which would move what comes after the row.
        const { width, height } = item.getBoundingClientRect();
        sizes.set(windowId, { width: `${width}px`, height: `${height}px` });
      }
    }
    // What the list says and offers in place of rows must not be held.
    if (sizes.size > 0) {
      held = { sections, sizes };
    }
  }

  function releaseList(): void {
    held = null;
  }

  function releaseAtKey(event: KeyboardEvent): void {
    const row = rowButtonOf(document.activeElement);
    // The row of a closed window goes now, and the press must not act on the one the focus goes to.
    if (row?.ariaDisabled === 'true' && (event.key === 'Enter' || event.key === ' ')) {
      event.preventDefault();
    }
    releaseList();
  }

  function handleRowPointerLeave(event: PointerEvent): void {
    // A finger that lifts leaves the list, where a mouse may still be.
    if (event.pointerType !== 'touch') {
      releaseList();
    }
  }

  function selectRow(entry: WindowEntry): void {
    if (draggedRowId === entry.windowId) {
      draggedRowId = null;
      return;
    }
    onSelectWindow(entry);
  }

  function handleRowKeyDown(event: KeyboardEvent): void {
    // A key press is not the click that ends a drag.
    draggedRowId = null;
    const row = rowButtonOf(event.target);
    const windowId = row?.dataset.windowId;
    if (row === null || windowId === undefined || event.altKey || event.ctrlKey || event.metaKey) {
      return;
    }
    if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
      event.preventDefault();
      openRowMenu(windowId, row, null);
      return;
    }
    if (!event.shiftKey && isRowKey(event.key)) {
      event.preventDefault();
      const target = rowKeyTarget(walkOrder, windowId, event.key);
      movedRowId = target;
      rowButton(target)?.focus();
    }
  }

  function handleRowContextMenu(event: MouseEvent): void {
    const row = rowButtonOf(event.target);
    const windowId = row?.dataset.windowId;
    if (row === null || windowId === undefined) {
      return;
    }
    event.preventDefault();
    openRowMenu(windowId, row, { left: event.clientX, top: event.clientY, width: 0, height: 0 });
  }

  function pointOf(event: PointerEvent): Point {
    return { x: event.clientX, y: event.clientY };
  }

  function boundsOf(rows: readonly string[]): RowBounds[] {
    return rows.flatMap((windowId) => {
      const rect = rowButton(windowId)?.getBoundingClientRect();
      return rect === undefined
        ? []
        : [{ windowId, left: rect.left, top: rect.top, width: rect.width, height: rect.height }];
    });
  }

  function handleRowPointerDown(event: PointerEvent): void {
    draggedRowId = null;
    const row = rowButtonOf(event.target);
    const windowId = row?.dataset.windowId;
    if (row === null || windowId === undefined || event.button !== 0) {
      return;
    }
    if (movableRows(windowId, drawnSections) === null) {
      return;
    }
    row.setPointerCapture(event.pointerId);
    drag = { pointerId: event.pointerId, windowId, origin: pointOf(event), slot: null };
  }

  function dropSlotOf(started: RowDrag, pointer: Point): number | null {
    return resolveDropIndex({
      rows: boundsOf(movableRows(started.windowId, drawnSections) ?? []),
      windowId: started.windowId,
      origin: started.origin,
      pointer,
    });
  }

  function handleRowPointerMove(event: PointerEvent): void {
    if (drag !== null && drag.pointerId === event.pointerId) {
      // A held row that changes its part of the list loses the pointer, and may miss its release.
      if (event.buttons === 0) {
        drag = null;
        return;
      }
      drag = { ...drag, slot: dropSlotOf(drag, pointOf(event)) };
    }
  }

  function handleRowPointerUp(event: PointerEvent): void {
    const started = drag;
    if (started === null || started.pointerId !== event.pointerId) {
      return;
    }
    drag = null;
    const slot = dropSlotOf(started, pointOf(event));
    if (slot !== null) {
      draggedRowId = started.windowId;
      moveRow(started.windowId, movableRows(started.windowId, drawnSections) ?? [], slot);
    }
  }

  function handleRowPointerCancel(): void {
    drag = null;
  }

  function handleLostPointerCapture(event: PointerEvent): void {
    // Another element can hand its capture over to the row, which then has it.
    if (
      drag !== null &&
      drag.pointerId === event.pointerId &&
      rowButton(drag.windowId)?.hasPointerCapture(event.pointerId) !== true
    ) {
      drag = null;
    }
  }

  /** Where the held row would land: before the row now in its slot, or after the last row. */
  function dropMarkOf(
    started: RowDrag,
    parts: WindowSections<WindowEntry>
  ): { windowId: string; edge: 'before' | 'after' } | null {
    if (started.slot === null) {
      return null;
    }
    const others = (movableRows(started.windowId, parts) ?? []).filter(
      (windowId) => windowId !== started.windowId
    );
    const before = others[started.slot];
    if (before !== undefined) {
      return { windowId: before, edge: 'before' };
    }
    const last = others[others.length - 1];
    return last === undefined ? null : { windowId: last, edge: 'after' };
  }

  const PLACE = 'button[data-place]';

  function placeButtons(): HTMLButtonElement[] {
    return Array.from(element?.querySelectorAll<HTMLButtonElement>(PLACE) ?? []);
  }

  function placeButtonOf(target: Element | null): HTMLButtonElement | null {
    return target?.closest<HTMLButtonElement>(PLACE) ?? null;
  }

  const ITEM = 'li';
  const keyOfItem = (item: HTMLElement): string | null =>
    item.querySelector<HTMLElement>(ROW)?.dataset.windowId ?? null;

  // A window that changes its part of the list slides there from where it was. Moving a focused row
  // in the page drops its focus, so the row takes it back. When the strip takes the list's place, or
  // the list the strip's, a button that both have keeps the focus, else the way into the new one takes it.
  beforeUpdate(
    compareAfterFlush(
      (): {
        places: RowPlaces;
        focused: string | undefined;
        place: string | undefined;
        wasInside: boolean;
      } => ({
        places: rowPlaces(listElement, ITEM, keyOfItem),
        focused: rowButtonOf(document.activeElement)?.dataset.windowId,
        place: placeButtonOf(document.activeElement)?.dataset.place,
        wasInside: element?.contains(document.activeElement) ?? false,
      }),
      ({ places, focused, place, wasInside }) => {
        slideRows(listElement, ITEM, keyOfItem, places);
        if (!wasInside || document.activeElement !== document.body) {
          return;
        }
        const samePlace = placeButtons().find((button) => button.dataset.place === place);
        if (samePlace !== undefined) {
          samePlace.focus();
          return;
        }
        const row = [focused, tabStopId].flatMap((id) => rowButton(id ?? '') ?? [])[0];
        (isStrip && !isListOpen ? listOpener : row)?.focus();
      }
    )
  );

  /** The list over the work area closes on Escape and when the focus leaves it for the page. */
  function closesWithKeyboard(node: HTMLElement): { destroy: () => void } {
    const handleKeyDown = (event: KeyboardEvent): void => {
      if (isListOpen && event.key === 'Escape' && !isImeKey(event) && !event.defaultPrevented) {
        event.preventDefault();
        onCloseList('escape');
      }
    };
    const handleFocusIn = (event: FocusEvent): void => {
      if (isListOpen && isOutside(node, event.target)) {
        onCloseList('away');
      }
    };
    node.addEventListener('keydown', handleKeyDown);
    document.addEventListener('focusin', handleFocusIn);
    return {
      destroy: () => {
        node.removeEventListener('keydown', handleKeyDown);
        document.removeEventListener('focusin', handleFocusIn);
      },
    };
  }

  // Listened to on the list rather than on each row, so the rows stay display only.
  function rowGestures(node: HTMLElement): { destroy: () => void } {
    const listeners: [string, EventListener][] = [
      ['keydown', handleRowKeyDown as EventListener],
      ['contextmenu', handleRowContextMenu as EventListener],
      ['pointerdown', handleRowPointerDown as EventListener],
      ['pointermove', handleRowPointerMove as EventListener],
      ['pointerup', handleRowPointerUp as EventListener],
      ['pointercancel', handleRowPointerCancel],
      ['pointermove', holdList as EventListener],
      ['pointerleave', handleRowPointerLeave as EventListener],
    ];
    for (const [type, listener] of listeners) {
      node.addEventListener(type, listener);
    }
    // On the document, which is told when the row that had the pointer has left the page.
    document.addEventListener('lostpointercapture', handleLostPointerCapture, true);
    // Who types is not about to press, and a pointer left on the list must not hold it for good.
    const stopListening = sharedInputModality().onKey(releaseAtKey);
    window.addEventListener('blur', releaseList);
    return {
      destroy: () => {
        releaseList();
        stopListening();
        window.removeEventListener('blur', releaseList);
        document.removeEventListener('lostpointercapture', handleLostPointerCapture, true);
        for (const [type, listener] of listeners) {
          node.removeEventListener(type, listener);
        }
      },
    };
  }

  function chooseFromRoomMenu(action: (roomId: string) => void): void {
    if (menuRoomId !== null) {
      action(menuRoomId);
    }
  }
</script>

<aside
  class="navigator"
  class:navigator--strip={isStrip}
  bind:this={element}
  style:flex-basis="{isStrip ? SIDEBAR_STRIP_WIDTH : width}px"
>
  {#if isStrip && !isListOpen}
    <div class="navigator__strip">
      <IconButton
        class="btn btn-ghost navigator__tool navigator__tool--large"
        label={sidebar.showList}
        aria-expanded={false}
        bind:element={listOpener}
        on:click={onOpenList}
      >
        <Icon name="panel-left-open" size="md" />
      </IconButton>
      <slot name="places" isIconOnly={true} {hasUntoldUnknown} />
      <!-- Lit as the longest wait is, and not at all while nobody waits. -->
      <p class="navigator__strip-count" data-lamp={longestWait?.lamp}>
        <span class="navigator__strip-number" aria-hidden="true">{waitingCount}</span>
        <span class="navigator__unseen">{nextBlock ?? sidebar.waitingForYou(waitingCount)}</span>
        {#if longestWait !== null && longestWait.minutes !== null}
          <span class="navigator__strip-waited">{describeWaited(longestWait.minutes)}</span>
        {/if}
      </p>
      <IconButton
        class="btn btn-secondary navigator__strip-next"
        label={sidebar.nextWaiting}
        hint={nextWaitingHint}
        disabledReason={nextBlock}
        on:click={onNextWaiting}
      >
        {sidebar.next}
      </IconButton>
      <div class="navigator__strip-spacer"></div>
      {#if entries.length > 0}
        <IconButton
          class="btn btn-ghost navigator__tool navigator__tool--large"
          label={sidebar.goToWindow}
          hint={goToWindowHint}
          on:click={onGoToWindow}
        >
          <Icon name="search" size="md" />
        </IconButton>
      {/if}
      <IconButton
        class="btn btn-ghost navigator__tool navigator__tool--large"
        label={sidebar.newWindow}
        on:click={onNewWindow}
      >
        <Icon name="plus" size="md" />
      </IconButton>
      <slot name="tools" />
    </div>
  {:else}
    <div
      class="navigator__body"
      class:navigator__body--over={isStrip}
      style:width={isStrip ? `${width}px` : undefined}
      bind:this={bodyElement}
      bind:clientWidth={bodyWidth}
      use:closesWithKeyboard
      use:dismissOnOutside={{
        keepOpenWithin: undefined,
        onDismiss: () => {
          if (isListOpen) {
            onCloseList('away');
          }
        },
      }}
    >
      <div class="navigator__places" class:navigator__places--tight={!isRoomy}>
        {#if isRoomy}<img class="navigator__mark" src={appMark} alt="" aria-hidden="true" />{/if}
        <slot name="places" isIconOnly={false} {hasUntoldUnknown} />
      </div>
      <div class="navigator__header">
        <h2 class="navigator__title">
          {#if isWaitUntold}
            {sidebar.waitingForYou(waitingCount)}
          {:else}
            {isWindowListRead ? picker.windowCount(entries.length) : sidebar.title}
          {/if}
        </h2>
        <button
          type="button"
          class="btn btn-ghost navigator__tool navigator__filter"
          aria-pressed={onlyNeedsYou}
          use:tooltip={isRoomy ? undefined : { text: sidebar.needsYou, announcedElsewhere: true }}
          on:click={onToggleNeedsYou}
        >
          <Icon name="funnel" size="xs" />
          <span class:navigator__unseen={!isRoomy}>{sidebar.needsYou}</span>
        </button>
        <IconButton
          class="btn btn-ghost navigator__tool"
          label={sidebar.viewMenu(isCanvas ? sidebar.canvasMode : sidebar.focusMode)}
          aria-haspopup="menu"
          aria-expanded={isViewMenuOpen}
          bind:element={viewButton}
          on:click={() => {
            isViewMenuOpen = !isViewMenuOpen;
          }}
        >
          <Icon name={isCanvas ? 'layout-grid' : 'square'} size="sm" />
        </IconButton>
        {#if isStrip}
          <IconButton
            class="btn btn-ghost navigator__tool"
            label={sidebar.hideList}
            aria-expanded={true}
            on:click={() => onCloseList('escape')}
          >
            <Icon name="panel-left-close" size="sm" />
          </IconButton>
        {/if}
      </div>

      <div class="navigator__list" bind:this={listElement} use:rowGestures>
        {#if entries.length === 0}
          {#if isWindowListRead}<p class="navigator__empty">{sidebar.empty}</p>{/if}
        {:else if onlyNeedsYou && lines.length === 0}
          <div class="navigator__nothing">
            <Icon name="check" size="md" />
            <p>{sidebar.nothingNeedsYou}</p>
            <button type="button" class="btn btn-ghost" on:click={onToggleNeedsYou}
              >{sidebar.showAllWindows}</button
            >
          </div>
        {/if}
        {#if lines.length > 0}
          <!-- One list for all its parts: a row that goes to another part stays the same element, so a
            press on it, its menu and its tooltip outlast the move. -->
          <ul class="navigator__rows">
            {#each lines as line (line.key)}
              {#if line.kind === 'row'}
                <NavigatorRow
                  {...rowProps(line.entry, rowContext)}
                  wait={needsYou(line.entry) ? waitOf(line.entry, nowMs) : null}
                  isSeen={seen.has(line.entry.windowId)}
                  isAmongWaiting={line.part === 'waiting'}
                  isCard={line.part === 'waiting' && line.index < cards}
                  isQuiet={line.part === 'idle'}
                />
              {:else if line.kind === 'heading'}
                <!-- Beside the first windows it goes to: the seen ones once no other is drawn. -->
                {@const title = TITLES[line.part]}
                {@const hasNext =
                  line.part === 'waiting' ||
                  (line.part === 'seen' && drawnSections.waiting.length === 0)}
                <li
                  class={title === null ? 'navigator__waiting-head' : 'navigator__section-head'}
                  class:navigator__section-head--next={hasNext && title !== null}
                >
                  {#if title === null}
                    <!-- Told as a number when none waits too: other words could take another line and move the rows. -->
                    <h3 class="navigator__waiting">{sidebar.waitingForYou(waitingCount)}</h3>
                  {:else}
                    <h3 class="navigator__section">
                      {title}
                      <span class="navigator__count">{line.count}</span>
                    </h3>
                  {/if}
                  {#if hasNext}
                    <IconButton
                      class="btn btn-ghost navigator__tool"
                      label={sidebar.nextWaiting}
                      hint={nextWaitingHint}
                      disabledReason={nextBlock}
                      on:click={onNextWaiting}
                    >
                      {sidebar.next}
                      <Icon name="arrow-right" size="xs" />
                    </IconButton>
                  {/if}
                </li>
              {/if}
            {/each}
          </ul>
        {/if}
      </div>

      <!-- Below the list and not in it, so that a room stays in place while its rows come and go. -->
      {#if groups.length > 0 && !onlyNeedsYou}
        <div class="navigator__rooms">
          <h3 class="navigator__section">{sidebar.rooms}</h3>
          {#each groups as group, index (group.roomId)}
            {@const headingId = roomElementId('name', index)}
            {@const hintId = roomElementId('hint', index)}
            {@const hint = group.collapsed ? sidebar.roomHiddenHint : sidebar.roomShownHint}
            <div class="navigator__room">
              <button
                type="button"
                class="navigator__room-toggle"
                aria-expanded={!group.collapsed}
                aria-labelledby={headingId}
                aria-describedby={hintId}
                use:tooltip={{ text: hint, announcedElsewhere: true }}
                on:click={() => roomActions.toggleCollapsed(group.roomId)}
              >
                <span id={headingId} hidden
                  >{describeRoomTitle(group.name, group.entries.length)}</span
                >
                <span id={hintId} hidden>{hint}</span>
                <Icon name={group.kind === 'room' ? 'messages-square' : 'folder'} size="sm" />
                <span class="navigator__room-name">{group.name}</span>
                <span class="navigator__count">{group.entries.length}</span>
                {#if group.collapsed}<Icon name="eye-off" size="xs" />{/if}
              </button>
              <IconButton
                class="btn btn-ghost navigator__tool navigator__room-more"
                label={group.kind === 'room' ? sidebar.roomActions : sidebar.folderActions}
                aria-haspopup="menu"
                aria-expanded={menuRoomId === group.roomId}
                on:click={(event) => openRoomMenu(group.roomId, event)}
              >
                <Icon name="ellipsis" size="sm" />
              </IconButton>
            </div>
          {/each}
        </div>
      {/if}

      <div class="navigator__foot">
        <!-- With no window the picker would open empty, so the way in is left out. -->
        {#if entries.length > 0}
          <button
            type="button"
            class="navigator__go-to"
            aria-keyshortcuts={goToWindowChord === null
              ? undefined
              : ariaKeyShortcutsOf(goToWindowChord)}
            use:tooltip={{ text: goToWindowHint, announcedElsewhere: true }}
            on:click={onGoToWindow}
          >
            <span class="navigator__go-to-icon"><Icon name="search" size="sm" /></span>
            <span class="navigator__go-to-label">{sidebar.goToWindow}</span>
            {#if goToWindowKey !== null}<kbd class="key-hint" aria-hidden="true"
                >{goToWindowKey}</kbd
              >{/if}
          </button>
        {/if}
        <IconButton
          class="btn btn-ghost navigator__tool navigator__tool--large navigator__new"
          label={sidebar.newWindow}
          on:click={onNewWindow}
        >
          <Icon name="plus" size="md" />
        </IconButton>
        <slot name="tools" />
      </div>
    </div>
  {/if}
</aside>

{#if menuEntry !== undefined}
  <WindowMenu
    entry={menuEntry}
    actions={windowActions}
    offersSizeControls={isCanvas && !menuEntry.display.isMinimized}
    sizeBlock={roomTileBlock}
    ticketChip={ticketChips.get(menuEntry.windowId) ?? null}
    {onOpenTicketChip}
    isOpen={rowMenu !== null}
    anchor={rowMenu?.anchor}
    at={rowMenu?.at ?? null}
    onClose={closeRowMenu}
    themeValue={menuThemeValue}
    themeOptions={menuThemeOptions}
    onThemeChange={handleThemeChange}
    cliName={cliNameOf(menuEntry, cliNames)}
    onSeeAll={onSeeAll === null ? null : chooserFromRowMenu(onSeeAll)}
    onShowOnly={onShowOnly === null ? null : chooserFromRowMenu(onShowOnly)}
    onRename={() => chooseFromRowMenu(onRenameWindow)}
    onContinue={() => chooseFromRowMenu(onContinueWindow)}
    onMove={menuMoves === null ? undefined : moveFromRowMenu}
    canMoveUp={menuMoves?.up ?? false}
    canMoveDown={menuMoves?.down ?? false}
  />
{/if}

<PopupMenu
  isOpen={isViewMenuOpen}
  anchor={viewAnchor}
  keepOpenWithin={viewButton}
  onClose={closeViewMenu}
>
  <button
    type="button"
    class="popup-menu__item"
    role="menuitemradio"
    aria-checked={!isCanvas}
    on:click={() => onChooseWorkMode('focus')}
  >
    <span class="popup-menu__icon">
      {#if !isCanvas}<Icon name="check" size="md" />{/if}
    </span>
    <span class="popup-menu__label">{sidebar.focusMode}</span>
  </button>
  <button
    type="button"
    class="popup-menu__item"
    role="menuitemradio"
    aria-checked={isCanvas}
    on:click={() => onChooseWorkMode('canvas')}
  >
    <span class="popup-menu__icon">
      {#if isCanvas}<Icon name="check" size="md" />{/if}
    </span>
    <span class="popup-menu__label">{sidebar.canvasMode}</span>
  </button>
  <hr class="popup-menu__divider" />
  <button
    type="button"
    class="popup-menu__item"
    role="menuitem"
    aria-disabled={tileBlock === null ? undefined : 'true'}
    aria-describedby={tileBlock === null ? undefined : TILE_BLOCK_ID}
    on:click={onTileWindows}
  >
    <span class="popup-menu__label">{hints.tileWindows}</span>
    {#if tileBlock !== null}<span id={TILE_BLOCK_ID} class="popup-menu__badge" aria-hidden="true"
        >{tileBlock}</span
      >{/if}
  </button>
</PopupMenu>

<PopupMenu
  isOpen={menuGroup !== undefined}
  anchor={menuAnchor}
  keepOpenWithin={menuTrigger}
  onClose={closeRoomMenu}
>
  {#if menuGroup !== undefined}
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={roomTileBlock === null ? undefined : 'true'}
      aria-describedby={roomTileBlock === null ? undefined : ROOM_TILE_BLOCK_ID}
      on:click={() => chooseFromRoomMenu(roomActions.tile)}
    >
      <span class="popup-menu__label">{sidebar.tileRoom}</span>
      {#if roomTileBlock !== null}<span
          id={ROOM_TILE_BLOCK_ID}
          class="popup-menu__badge"
          aria-hidden="true">{roomTileBlock}</span
        >{/if}
    </button>
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={minimizeAllBlock === null ? undefined : 'true'}
      aria-describedby={minimizeAllBlock === null ? undefined : MINIMIZE_ALL_BLOCK_ID}
      on:click={() => chooseFromRoomMenu(roomActions.minimizeAll)}
    >
      <span class="popup-menu__label">{sidebar.minimizeAll}</span>
      {#if minimizeAllBlock !== null}<span
          id={MINIMIZE_ALL_BLOCK_ID}
          class="popup-menu__badge"
          aria-hidden="true">{minimizeAllBlock}</span
        >{/if}
    </button>
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={showAllBlock === null ? undefined : 'true'}
      aria-describedby={showAllBlock === null ? undefined : SHOW_ALL_BLOCK_ID}
      on:click={() => chooseFromRoomMenu(roomActions.restoreAll)}
    >
      <span class="popup-menu__label">{sidebar.showAll}</span>
      {#if showAllBlock !== null}<span
          id={SHOW_ALL_BLOCK_ID}
          class="popup-menu__badge"
          aria-hidden="true">{showAllBlock}</span
        >{/if}
    </button>
    {#if menuGroup.kind === 'room'}
      <button
        type="button"
        class="popup-menu__item"
        role="menuitem"
        on:click={() => chooseFromRoomMenu(onOpenChat)}
      >
        <span class="popup-menu__label">{sidebar.openChat}</span>
      </button>
    {/if}
    <hr class="popup-menu__divider" />
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      on:click={() => chooseFromRoomMenu(roomActions.toggleCollapsed)}
    >
      <span class="popup-menu__label"
        >{menuGroup.collapsed ? sidebar.showRoom : sidebar.hideRoom}</span
      >
    </button>
  {/if}
</PopupMenu>

<style>
  .navigator {
    position: relative;
    display: flex;
    /* The user's width, less what a window beside it needs; a long name never widens it. */
    flex: 0 1 auto;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background-color: var(--bg-chrome);
  }

  /* Above the work area, whose windows are in a stack of their own. */
  .navigator--strip {
    flex-shrink: 0;
    z-index: var(--z-drawer);
  }

  /* The buttons' own insets line the first of them up with what is below. */
  .navigator__places {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-1);
    min-height: var(--navigator-header-height);
    padding: var(--space-1) var(--space-1) 0;
  }

  .navigator__places--tight {
    --place-button-padding: var(--space-1);
    padding: var(--space-1) var(--space-2) 0;
  }

  .navigator__mark {
    flex: 0 0 auto;
    width: 24px;
    height: 24px;
    margin-left: var(--space-2);
  }

  .navigator__header {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-1);
    height: var(--navigator-header-height);
    padding: 0 var(--space-2) 0 var(--space-3);
  }

  .navigator__title {
    flex: 1 1 auto;
    min-width: 0;
    margin: 0;
    overflow: hidden;
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .navigator__count {
    flex: 0 0 auto;
    margin-left: var(--space-1);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-regular);
    font-variant-numeric: tabular-nums;
  }

  .navigator :global(.navigator__tool) {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: center;
    gap: var(--space-1);
    min-width: var(--icon-button-hit-min);
    min-height: var(--icon-button-hit-min);
    padding: 0 var(--space-2);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    white-space: nowrap;
  }

  /* As large as the buttons that go somewhere, which stand beside it. */
  .navigator :global(.navigator__tool--large) {
    min-width: var(--place-button-size);
    min-height: var(--place-button-size);
  }

  .navigator :global(.navigator__tool:hover) {
    color: var(--fg-default);
  }

  .navigator__filter[aria-pressed='true'] {
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
  }

  /* Read by a screen reader only: what is drawn beside it says the same to the eye. */
  .navigator__unseen {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  .navigator__body {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-height: 0;
  }

  /* Over the work area, so opening the list does not resize the windows. */
  .navigator__body--over {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    z-index: var(--z-drawer);
    background-color: var(--bg-chrome);
    box-shadow: var(--shadow-overlay);
  }

  .navigator__strip {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    align-items: center;
    gap: var(--space-1);
    min-height: 0;
    padding: var(--space-2) 0;
    /* The application is never lower than this needs, unless the screen is. */
    overflow: hidden auto;
    scrollbar-width: none;
  }

  .navigator__strip-count {
    display: flex;
    flex-direction: column;
    align-items: center;
    align-self: stretch;
    margin: var(--space-1);
    padding: var(--space-1) 0;
    border: var(--line-width) solid transparent;
    border-radius: var(--radius-md);
    color: var(--fg-muted);
  }

  .navigator__strip-count[data-lamp] {
    border-color: var(--lamp-weak-line);
    color: var(--fg-default);
  }

  .navigator__strip-count[data-lamp='weak'] {
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .navigator__strip-count[data-lamp='strong'] {
    border-color: var(--lamp);
    background-color: var(--lamp);
    color: var(--on-lamp);
    box-shadow: var(--lamp-glow);
  }

  .navigator__strip-number {
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
  }

  .navigator__strip-waited {
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    text-align: center;
  }

  .navigator :global(.navigator__strip-next) {
    align-self: stretch;
    margin: 0 var(--space-1);
    padding: 0;
  }

  .navigator__strip-spacer {
    flex: 1 1 auto;
  }

  .navigator__foot {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-2);
  }

  .navigator__foot :global(.navigator__new) {
    margin-left: auto;
  }

  /* Drawn as a search field, since it opens the search by name, yet it is a button. */
  .navigator__go-to {
    display: flex;
    flex: 1 1 0;
    /* The key and then the words go to a line of their own, which is cut off, when they do not fit. */
    flex-wrap: wrap;
    align-content: flex-start;
    column-gap: var(--space-2);
    min-width: 0;
    height: var(--button-height);
    overflow: hidden;
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-control);
    color: var(--fg-muted);
    font-family: inherit;
    font-size: var(--text-xs);
    text-align: left;
    cursor: pointer;
  }

  .navigator__go-to:hover {
    background-color: var(--bg-control-strong);
  }

  .navigator__go-to:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .navigator__go-to > * {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    /* A whole line each, so that nothing of a line that is cut off shows. */
    height: 100%;
    white-space: nowrap;
  }

  .navigator__go-to-label {
    margin-right: auto;
  }

  .navigator__list {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
    scrollbar-width: thin;
    padding: 0 var(--space-2) var(--space-2);
  }

  .navigator__rows {
    display: flex;
    flex-wrap: wrap;
    margin: 0;
    padding: 0;
  }

  .navigator__waiting-head {
    display: flex;
    flex: 0 0 100%;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    /* Below it, room for the focus frame of the first card, which is drawn outside the card. */
    padding: 0 0 var(--space-1) var(--space-1);
  }

  /* Keeps the heading's space above it apart from the space below the last waiting row. */
  .navigator__section-head {
    display: flow-root;
    flex: 0 0 100%;
  }

  .navigator__section-head--next {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2);
  }

  .navigator__waiting {
    min-width: 0;
    margin: 0;
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
  }

  .navigator__rooms {
    flex: 0 0 auto;
    /* Four rooms, or fewer in a low application; more of them scroll, so they never push the windows
       out of the list. */
    max-height: min(calc(5 * var(--row-height)), 30%);
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
    scrollbar-width: thin;
    padding: 0 var(--space-2);
    border-top: var(--line-width) solid var(--line);
  }

  .navigator__room {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    border-radius: var(--radius-sm);
  }

  .navigator__room-toggle {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    height: var(--row-height);
    padding: 0 var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background-color: transparent;
    color: var(--fg-muted);
    font-family: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    text-align: left;
    cursor: pointer;
  }

  .navigator__room-toggle:hover {
    background-color: var(--bg-control);
  }

  .navigator__room-toggle:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .navigator__room-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Revealed on hover and while focus is inside the row; always there without hover. */
  .navigator__room :global(.navigator__room-more) {
    opacity: 0;
  }

  .navigator__room:hover :global(.navigator__room-more),
  .navigator__room:focus-within :global(.navigator__room-more),
  .navigator__room :global(.navigator__room-more[aria-expanded='true']) {
    opacity: 1;
  }

  @media (hover: none) {
    .navigator__room :global(.navigator__room-more) {
      opacity: 1;
    }
  }

  .navigator__section {
    margin: var(--space-2) 0 0;
    padding: 0 var(--space-2);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .navigator__empty {
    margin: 0;
    padding: var(--space-4) var(--space-2);
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .navigator__nothing {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-6) var(--space-2);
    color: var(--fg-muted);
    font-size: var(--text-sm);
    text-align: center;
  }

  .navigator__nothing p {
    margin: 0;
  }
</style>
