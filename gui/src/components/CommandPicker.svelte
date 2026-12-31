<script context="module" lang="ts">
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';

  let instanceCount = 0;

  /** A run of a shown text, marked or not. */
  interface TextPiece {
    text: DisplayLine | UiText;
    marked: boolean;
    /** Something is left out before it. */
    isCut: boolean;
  }
</script>

<script lang="ts">
  /**
   * The go-to-window picker and the command palette: one dialog, two modes.
   * Display only. Which rows there are, their order, what is marked and where
   * the selection goes all come from `picker-model`; the shell decides when the
   * dialog is open and what a chosen row does.
   */
  import { onDestroy, tick } from 'svelte';

  import { excerptOf } from '../command-picker/excerpt';
  import {
    chosenRow,
    moveSelection,
    openPicker,
    openingInput,
    pointAt,
    pressOpenKey,
    refreshPicker,
    typeInput,
    type MarkSpan,
    type PickerAction,
    type PickerHeading,
    type PickerMode,
    type PickerSource,
    type PickerState,
    type PickerText,
    type PickerWindowRow,
    type PickerWindow,
  } from '../command-picker/picker-model';
  import {
    formatPathLeafForDisplay,
    sliceDisplayText,
    sliceUiText,
  } from '../display/untrusted-text';
  import { folderNames } from '../session/open-folders';
  import type { ActionVerdict } from '../keymap/action-availability';
  import { defaultKeysFor } from '../keymap/default-keymap';
  import type { ActionId } from '../keymap/key-binding';
  import { chordOfEvent, chordText, isImeKey } from '../keymap/key-chord';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import type { Keys } from '../keymap/keymap-model';
  import { keyboardRows } from '../settings/keyboard-settings-model';
  import type { Wait } from '../sidebar/lamp';
  import { saidBy } from '../sidebar/said';
  import { shownStatusOf, type ShownStatus } from '../shown-status';
  import { callsYou } from '../status-tone';
  import type { WindowEntry } from '../stores/window-registry';
  import {
    describeActionBlock,
    describePickerActionRow,
    describePickerEmpty,
    describePickerResults,
    describePickerWindowDetails,
    describePickerWindowRow,
    describeQueuedMessages,
    describeStatus,
    describeWaited,
    picker,
    settings,
    workArea,
  } from '../ui-messages';
  import Icon from './Icon.svelte';
  import ModalDialog from './ModalDialog.svelte';
  import QueuedMark from './QueuedMark.svelte';
  import StatusBadge from './StatusBadge.svelte';
  import WindowMark from './WindowMark.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let isOpen: boolean;
  /** The mode the picker opens in. */
  export let mode: PickerMode;
  /** The open windows, in sidebar order. */
  export let windows: readonly WindowEntry[];
  /** Whether a window list was read since the app started. */
  export let isWindowListRead: boolean;
  /** The windows the user has seen and put off, which no lamp is lit for. */
  export let seen: ReadonlySet<string>;
  export let currentId: string | null;
  /** The titles of the plans each window owns, by its id. */
  export let ownedPlans: ReadonlyMap<string, readonly DisplayLine[]>;
  /** What the CLI of each window is called, by its id. */
  export let cliNames: ReadonlyMap<string, DisplayLine | null>;
  /** How long each window has had its status, by its id. */
  export let lasting: ReadonlyMap<string, Wait>;
  /** The windows whose permission request waits for the user. */
  export let awaitingPermission: ReadonlySet<string>;
  /** The effective keys: the ones shown, and the two that switch modes. */
  export let keys: Keys;
  export let platform: KeyboardPlatform;
  /** Whether an action can run now; asked each time the rows are built. */
  export let actionVerdict: (action: ActionId) => ActionVerdict;
  export let onChooseWindow: (entry: WindowEntry) => void;
  export let onChooseAction: (action: ActionId) => void;
  /** Escape, the backdrop or the close button. */
  export let onCancel: () => void;

  /** One window as the picker shows it, with the entry a choice hands back. */
  interface PickerEntry extends PickerWindow {
    name: DisplayLine;
    place: DisplayLine;
    folder: DisplayLine;
    shownId: DisplayLine;
    cwd: DisplayLine;
    cli: DisplayLine | null;
    vendor: DisplayLine | null;
    said: DisplayLine | null;
    plans: readonly DisplayLine[];
    shown: ShownStatus;
    statusWords: UiText;
    entry: WindowEntry;
  }

  /** One action as the palette shows it. */
  interface PickerEntryAction extends PickerAction {
    name: UiText;
    keywords: UiText;
    section: UiText;
  }

  // The list shows this many rows before it scrolls, and Page Up / Page Down move by it.
  const PAGE_ROWS = 10;
  // Read once typing pauses; the delay paces the screen reader and nothing else.
  const ANNOUNCE_DELAY_MS = 500;
  // How many narrow letters a text is sure to show: one with most of the row to itself, and one
  // whose share of it the style sheet caps, or that gives up width to what stands beside it.
  const WIDE_ROOM = 20;
  const NARROW_ROOM = 12;

  const instance = instanceCount++;
  const listId = `command-picker-${instance}-list`;

  let inputElement: HTMLInputElement | null = null;
  let listElement: HTMLDivElement | null = null;
  let state: PickerState<PickerEntry, PickerEntryAction> | null = null;
  let wasOpen = false;
  let announcement: UiText | null = null;
  let announceTimer: ReturnType<typeof setTimeout> | null = null;

  function pickerWindowOf(
    entry: WindowEntry,
    folders: ReadonlyMap<string, DisplayLine>
  ): PickerEntry {
    const shown = shownStatusOf(entry);
    return {
      windowId: entry.windowId,
      isSeen: seen.has(entry.windowId),
      name: entry.displayName,
      place: entry.room?.displayName ?? formatPathLeafForDisplay(entry.cwd),
      folder: folders.get(entry.cwd) ?? entry.displayCwd,
      shownId: entry.displayWindowId,
      cwd: entry.displayCwd,
      cli: cliNames.get(entry.windowId) ?? null,
      vendor: entry.displayVendor,
      said: saidBy(entry),
      plans: ownedPlans.get(entry.windowId) ?? [],
      shown,
      statusWords: describeStatus(shown),
      detected: entry.detected,
      ...(entry.taskReport === undefined ? {} : { taskReport: entry.taskReport }),
      entry,
    };
  }

  // The Keyboard section's rows name each action's section, so the palette's
  // sections are the section's own; the defaults only feed what it marks changed.
  function actionsNow(): PickerEntryAction[] {
    return keyboardRows(keys, defaultKeysFor(platform)).map((row) => ({
      id: row.action,
      name: settings.keyboardActionName(row.action),
      keywords: picker.actionKeywords(row.action),
      section: settings.keyboardGroupHeading(row.group),
      verdict: actionVerdict(row.action),
    }));
  }

  function sourceNow(): PickerSource<PickerEntry, PickerEntryAction> {
    const folders = folderNames([...new Set(windows.map(({ cwd }) => cwd))]);
    return {
      windows: windows.map((entry) => pickerWindowOf(entry, folders)),
      isWindowListRead,
      currentId,
      actions: actionsNow(),
    };
  }

  function followOpen(open: boolean): void {
    if (open === wasOpen) {
      return;
    }
    wasOpen = open;
    stopAnnouncing();
    if (!open) {
      state = null;
      return;
    }
    state = openPicker(mode, sourceNow());
    void showInput(mode);
  }

  $: followOpen(isOpen);

  // Takes every source of the rows as an argument, so a pushed change reaches the
  // open picker and the picker's own state is not one of the `$:`'s dependencies.
  function refreshFor(
    _windows: readonly WindowEntry[],
    _isWindowListRead: boolean,
    _seen: ReadonlySet<string>,
    _currentId: string | null,
    _ownedPlans: ReadonlyMap<string, readonly DisplayLine[]>,
    _cliNames: ReadonlyMap<string, DisplayLine | null>
  ): void {
    if (state !== null) {
      state = refreshPicker(state, sourceNow());
    }
  }

  $: refreshFor(windows, isWindowListRead, seen, currentId, ownedPlans, cliNames);

  /** Writes the input a mode opens with and puts the caret where that mode wants it. */
  async function showInput(shownMode: PickerMode): Promise<void> {
    const { input, caret } = openingInput(shownMode);
    // After the flush that shows the dialog, so the caret is set on the focused field.
    await tick();
    if (inputElement !== null) {
      inputElement.value = input;
      inputElement.setSelectionRange(caret, caret);
    }
    await revealSelected();
  }

  /**
   * Shows `shownMode` as its open key does while the picker is open; the key of
   * the mode already shown does nothing.
   */
  export function showMode(shownMode: PickerMode): void {
    if (state === null) {
      return;
    }
    const next = pressOpenKey(state, shownMode, sourceNow());
    if (next === null) {
      return;
    }
    state = next;
    void showInput(shownMode);
    announceLater();
  }

  function rebuild(input: string): void {
    if (state === null) {
      return;
    }
    state = typeInput(state, input, sourceNow());
    void revealSelected();
    announceLater();
  }

  function handleInput(event: Event & { currentTarget: HTMLInputElement }): void {
    // An input method's text is matched once it is committed, not as it is composed.
    if (event instanceof InputEvent && event.isComposing) {
      return;
    }
    rebuild(event.currentTarget.value);
  }

  function handleCompositionEnd(
    event: CompositionEvent & { currentTarget: HTMLInputElement }
  ): void {
    rebuild(event.currentTarget.value);
  }

  function openModeOf(event: KeyboardEvent): PickerMode | null {
    const chord = chordOfEvent(event);
    if (chord === null) {
      return null;
    }
    if (chord === keys['open-window-picker']) {
      return 'windows';
    }
    return chord === keys['open-command-palette'] ? 'commands' : null;
  }

  function move(direction: 'down' | 'up', distance: number): void {
    if (state === null) {
      return;
    }
    state = moveSelection(state, direction, distance);
    void revealSelected();
  }

  function choose(): void {
    const row = state === null ? null : chosenRow(state);
    if (row === null) {
      return;
    }
    if (row.kind === 'window') {
      onChooseWindow(row.window.entry);
    } else {
      onChooseAction(row.action.id);
    }
  }

  function handleKeydown(event: KeyboardEvent): void {
    if (state === null || isImeKey(event)) {
      return;
    }
    const openMode = openModeOf(event);
    if (openMode !== null) {
      event.preventDefault();
      showMode(openMode);
      return;
    }
    if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) {
      return;
    }
    switch (event.key) {
      case 'ArrowDown':
        event.preventDefault();
        move('down', 1);
        break;
      case 'ArrowUp':
        event.preventDefault();
        move('up', 1);
        break;
      case 'PageDown':
        event.preventDefault();
        move('down', PAGE_ROWS);
        break;
      case 'PageUp':
        event.preventDefault();
        move('up', PAGE_ROWS);
        break;
      case 'Enter':
        event.preventDefault();
        choose();
        break;
    }
  }

  function point(key: string): void {
    if (state !== null && state.selected !== key) {
      state = pointAt(state, key);
    }
  }

  function chooseByPointer(key: string): void {
    point(key);
    choose();
  }

  async function revealSelected(): Promise<void> {
    await tick();
    listElement?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }

  function announceLater(): void {
    stopAnnouncing();
    announceTimer = setTimeout(() => {
      announceTimer = null;
      if (state !== null) {
        announcement = describePickerResults(state.mode, rowCount, state.empty);
      }
    }, ANNOUNCE_DELAY_MS);
  }

  function stopAnnouncing(): void {
    if (announceTimer !== null) {
      clearTimeout(announceTimer);
      announceTimer = null;
    }
    announcement = null;
  }

  onDestroy(stopAnnouncing);

  /**
   * Cuts a shown text into the runs a row draws: what a row could not show for
   * its width, `room` narrow letters, is left out in front of a match, and the matches are marked.
   * `cut` takes the part of the text between two UTF-16 offsets.
   */
  function piecesOf(
    text: string,
    marks: readonly MarkSpan[],
    room: number,
    cut: (from: number, to: number) => DisplayLine | UiText
  ): TextPiece[] {
    const points = Array.from(text);
    const offset = (point: number): number => points.slice(0, point).join('').length;
    const pieces: TextPiece[] = [];
    let shownTo = 0;
    for (const part of excerptOf(text, marks, room)) {
      let at = part.start;
      const add = (to: number, marked: boolean): void => {
        if (to > at) {
          pieces.push({ text: cut(offset(at), offset(to)), marked, isCut: at > shownTo });
          at = to;
          shownTo = to;
        }
      };
      for (const mark of marks) {
        if (mark.start >= part.start && mark.end <= part.end) {
          add(mark.start, false);
          add(mark.end, true);
        }
      }
      add(part.end, false);
    }
    return pieces;
  }

  function markedText(
    text: DisplayLine,
    marks: readonly MarkSpan[],
    room = WIDE_ROOM
  ): TextPiece[] {
    return piecesOf(text, marks, room, (from, to) => sliceDisplayText(text, from, to));
  }

  function markedUiText(text: UiText, marks: readonly MarkSpan[], room = WIDE_ROOM): TextPiece[] {
    return piecesOf(text, marks, room, (from, to) => sliceUiText(text, from, to));
  }

  /** The runs of one of a window's texts, any of which a long name and place can leave little room. */
  function markedPart(w: PickerEntry, part: PickerText): TextPiece[] {
    if (part.field === 'statusWords') {
      return markedUiText(w.statusWords, part.marks, NARROW_ROOM);
    }
    const text = part.field === 'plan' ? (w.plans[part.index] ?? null) : w[part.field];
    return text === null ? [] : markedText(text, part.marks, NARROW_ROOM);
  }

  /** What the row's accessible name leaves out: since when, what the window does, and the rest. */
  function detailsOf(row: PickerWindowRow<PickerEntry>, lasted: UiText | null): UiText | null {
    const w = row.window;
    const { queuedCount } = w.entry;
    const parts = [row.doing, ...row.elsewhere, ...row.apart];
    const shows = (field: PickerText['field']): boolean =>
      parts.some((part) => part.field === field);
    return describePickerWindowDetails({
      told: [
        lasted,
        queuedCount === undefined ? null : describeQueuedMessages(queuedCount),
        shows('shownId') ? workArea.windowMark(w.shownId) : null,
        shows('cli') ? w.cli : null,
        shows('vendor') ? w.vendor : null,
      ].filter((line) => line !== null),
      folders: [...(shows('cwd') ? [w.cwd] : []), ...(shows('folder') ? [w.folder] : [])],
      plans: parts.flatMap((part) =>
        part.field === 'plan' ? w.plans.slice(part.index, part.index + 1) : []
      ),
      said: shows('said') ? w.said : null,
    });
  }

  function keyLabelOf(currentKeys: Keys, action: ActionId): UiText | null {
    const chord = currentKeys[action];
    return chord === null ? null : chordText(chord, platform);
  }

  function optionId(key: string): string {
    return `command-picker-${instance}-option-${key}`;
  }

  function headingText(heading: NonNullable<PickerHeading<PickerEntryAction>>): UiText {
    switch (heading.kind) {
      case 'needs-you':
        return picker.needsYouHeading;
      case 'other-windows':
        return picker.otherWindowsHeading;
      case 'actions':
        return heading.name;
    }
  }

  $: shownMode = state?.mode ?? mode;
  $: dialogName = shownMode === 'commands' ? picker.commandsTitle : picker.windowsTitle;
  $: rowCount = state === null ? 0 : state.sections.reduce((sum, s) => sum + s.rows.length, 0);
  $: activeId = state?.selected == null ? undefined : optionId(state.selected);
  $: empty = state?.empty == null ? null : describePickerEmpty(state.empty);
</script>

{#snippet marked(
  pieces: TextPiece[]
)}{#each pieces as piece, index (index)}{#if piece.isCut}…{/if}{#if piece.marked}<mark
        >{piece.text}</mark
      >{:else}{piece.text}{/if}{/each}{/snippet}

<ModalDialog {isOpen} {onCancel} label={dialogName} size="search">
  <div slot="heading" class="command-picker__search">
    <Icon name="search" size="md" />
    <!-- The dialog focusing steps pick the autofocus element, so typing starts at once. -->
    <!-- svelte-ignore a11y_autofocus -->
    <input
      bind:this={inputElement}
      class="command-picker__input"
      type="text"
      role="combobox"
      aria-expanded={rowCount > 0 ? 'true' : 'false'}
      aria-controls={listId}
      aria-autocomplete="list"
      aria-activedescendant={activeId}
      aria-label={dialogName}
      placeholder={picker.placeholder}
      spellcheck="false"
      autocomplete="off"
      autofocus
      on:input={handleInput}
      on:compositionend={handleCompositionEnd}
      on:keydown={handleKeydown}
    />
  </div>

  {#if empty !== null}
    <div class="command-picker__empty">
      <p class="command-picker__empty-title">{empty.title}</p>
      {#if empty.hint !== null}
        <p>{empty.hint}</p>
      {/if}
    </div>
  {/if}

  <div
    bind:this={listElement}
    id={listId}
    class="command-picker__list"
    style:--picker-page-rows={PAGE_ROWS}
    role="listbox"
    aria-label={dialogName}
  >
    {#if state !== null}
      {#each state.sections as section, sectionIndex (sectionIndex)}
        {@const headingId = `command-picker-${instance}-heading-${sectionIndex}`}
        <div role="group" aria-labelledby={section.heading === null ? undefined : headingId}>
          {#if section.heading !== null}
            <div id={headingId} class="command-picker__heading" role="presentation">
              {headingText(section.heading)}
            </div>
          {/if}
          {#each section.rows as row (row.key)}
            {@const isSelected = row.key === state.selected}
            {#if row.kind === 'window'}
              {@const w = row.window}
              {@const isAwaitingPermission = awaitingPermission.has(w.windowId)}
              {@const wait = lasting.get(w.windowId) ?? { minutes: null, lamp: 'outline' as const }}
              {@const lasted = wait.minutes === null ? null : describeWaited(wait.minutes)}
              {@const details = detailsOf(row, lasted)}
              <!-- The combobox's input takes the keys; an option is only pointed at, never focused. -->
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div
                id={optionId(row.key)}
                class="command-picker__option"
                role="option"
                tabindex="-1"
                aria-selected={isSelected}
                aria-labelledby="{optionId(row.key)}-name"
                aria-describedby={details === null ? undefined : `${optionId(row.key)}-details`}
                on:mousedown|preventDefault
                on:pointermove={() => point(row.key)}
                on:click={() => chooseByPointer(row.key)}
              >
                <span id="{optionId(row.key)}-name" hidden
                  >{describePickerWindowRow({
                    name: w.name,
                    status: w.shown,
                    isAwaitingPermission,
                    isSeen: w.isSeen,
                    place: w.place,
                    isCurrent: row.isCurrent,
                  })}</span
                >
                {#if details !== null}
                  <span id="{optionId(row.key)}-details" hidden>{details}</span>
                {/if}
                <span class="command-picker__mark">
                  <StatusBadge
                    status={w.shown}
                    variant="icon"
                    needsYou={callsYou(w, seen)}
                    lamp={wait.lamp}
                  />
                </span>
                <span class="command-picker__name"
                  >{@render marked(markedText(w.name, row.marks.name))}</span
                >
                <!-- What a window or its CLI wrote is kept apart, so it cannot pass for the rest of the row. -->
                <span
                  class="command-picker__doing"
                  data-from={row.doing.field}
                  data-marked={row.doing.marks.length > 0}
                >
                  {#if row.doing.field === 'plan'}
                    <Icon name="square-kanban" size="xs" />
                  {/if}
                  <bdi class="command-picker__cut">{@render marked(markedPart(w, row.doing))}</bdi>
                </span>
                {#each row.elsewhere as part, index (index)}
                  <span class="command-picker__elsewhere" data-from={part.field}>
                    {#if part.field === 'plan'}
                      <Icon name="square-kanban" size="xs" />
                    {:else if part.field === 'cwd'}
                      <Icon name="folder" size="xs" />
                    {/if}
                    <bdi class="command-picker__cut">{@render marked(markedPart(w, part))}</bdi>
                  </span>
                {/each}
                {#each row.apart as part (part.field)}
                  <span class="command-picker__elsewhere" data-from={part.field}>
                    {#if part.field === 'shownId'}
                      <WindowMark mark={w.entry.mark} windowId={w.shownId} />
                    {:else}
                      <Icon name="folder" size="xs" />
                      <bdi class="command-picker__cut">{w.folder}</bdi>
                    {/if}
                  </span>
                {/each}
                <span class="command-picker__place">
                  <Icon name={w.entry.room === null ? 'folder' : 'messages-square'} size="xs" />
                  <span class="command-picker__cut"
                    >{@render marked(markedText(w.place, row.marks.place, NARROW_ROOM))}</span
                  >
                </span>
                <span class="command-picker__end">
                  {#if isAwaitingPermission}
                    <span class="command-picker__permission">
                      <Icon name="shield-exclamation-point" size="xs" />
                    </span>
                  {/if}
                  <QueuedMark count={w.entry.queuedCount} />
                  {#if row.isCurrent}
                    <span>{picker.current}</span>
                  {/if}
                  {#if lasted !== null}
                    <span class="command-picker__lasted">{lasted}</span>
                  {/if}
                </span>
              </div>
            {:else if row.kind === 'action'}
              {@const keyLabel = keyLabelOf(keys, row.action.id)}
              <!-- The combobox's input takes the keys; an option is only pointed at, never focused. -->
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div
                id={optionId(row.key)}
                class="command-picker__option"
                role="option"
                tabindex="-1"
                aria-selected={isSelected}
                aria-labelledby="{optionId(row.key)}-name"
                aria-describedby={row.blocked === null ? undefined : `${optionId(row.key)}-why`}
                aria-disabled={row.blocked === null ? undefined : 'true'}
                data-blocked={row.blocked !== null}
                on:mousedown|preventDefault
                on:pointermove={() => point(row.key)}
                on:click={() => chooseByPointer(row.key)}
              >
                <span id="{optionId(row.key)}-name" hidden
                  >{describePickerActionRow(
                    settings.keyboardActionName(row.action.id),
                    keyLabel
                  )}</span
                >
                <span class="command-picker__name"
                  >{@render marked(markedUiText(row.action.name, row.marks.name))}</span
                >
                {#if row.blocked !== null}
                  <span id="{optionId(row.key)}-why" class="command-picker__why"
                    >{describeActionBlock(row.blocked)}</span
                  >
                {/if}
                {#if row.showsSection}
                  <span class="command-picker__section">{row.action.section}</span>
                {/if}
                <span class="command-picker__end">
                  {#if keyLabel !== null}
                    <kbd class="key-hint">{keyLabel}</kbd>
                  {/if}
                </span>
              </div>
            {/if}
          {/each}
        </div>
      {/each}
    {/if}
  </div>
  <div class="command-picker__announcement" role="status">{announcement}</div>

  <span slot="actions" class="command-picker__footer">
    {shownMode === 'commands' ? picker.commandsFooter : picker.windowsFooter}
  </span>
</ModalDialog>

<style>
  .command-picker__search {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: var(--button-height);
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-sm);
    background-color: var(--bg-chrome);
    color: var(--fg-muted);
  }

  /* The whole field takes the ring, as the icon is part of it. */
  .command-picker__search:focus-within {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .command-picker__input {
    flex: 1 1 auto;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: none;
    background-color: transparent;
    color: var(--fg-default);
    font-family: inherit;
    font-size: var(--text-md);
  }

  /* The field around it draws the ring. */
  .command-picker__input:focus-visible {
    outline: var(--ring-width) solid transparent;
    outline-offset: calc(-1 * var(--ring-width));
  }

  .command-picker__input::placeholder {
    color: var(--fg-muted);
  }

  .command-picker__empty {
    padding: var(--space-4) var(--space-4) var(--space-2);
    color: var(--fg-muted);
    font-size: var(--text-sm);
    text-align: center;
    overflow-wrap: anywhere;
  }

  .command-picker__empty p {
    margin: 0;
  }

  .command-picker__empty-title {
    color: var(--fg-default);
    font-weight: var(--weight-medium);
  }

  .command-picker__list {
    max-height: calc(var(--row-height) * var(--picker-page-rows));
    overflow-y: auto;
  }

  .command-picker__heading {
    display: flex;
    align-items: center;
    height: var(--row-height);
    padding: 0 var(--space-2);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .command-picker__option {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    height: var(--row-height);
    padding: 0 var(--space-2);
    border-radius: var(--radius-sm);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    white-space: nowrap;
    cursor: pointer;
  }

  .command-picker__option[aria-selected='true'] {
    background-color: var(--bg-control-strong);
  }

  /* The lit mark's frame is drawn around it. */
  .command-picker__mark {
    display: inline-flex;
    flex: 0 0 auto;
    margin-inline: var(--space-1);
  }

  .command-picker__name {
    flex: 0 1 auto;
    min-width: 0;
    max-width: var(--search-name-max-width);
    overflow: hidden;
    color: var(--fg-default);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    text-overflow: ellipsis;
  }

  .command-picker__option[data-blocked='true'] .command-picker__name {
    color: var(--fg-muted);
    font-weight: var(--weight-regular);
  }

  /* An action's name is all there is to its row. */
  .command-picker__option[data-blocked] .command-picker__name {
    max-width: none;
  }

  .command-picker__doing,
  .command-picker__elsewhere,
  .command-picker__place {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
  }

  /* It takes what the others leave, so the places of all rows end in one line. */
  .command-picker__doing {
    flex: 1 1 0;
  }

  /* A match stays in view: the name, the place and the rest give up their width before it does. */
  .command-picker__doing[data-marked='true'] {
    min-width: var(--search-match-min-width);
  }

  /* Told by the CLI, not by yagura: its status in words is not drawn like it. */
  .command-picker__doing:not([data-from='statusWords']) {
    color: var(--fg-default);
  }

  .command-picker__elsewhere {
    flex: 0 1 auto;
    max-width: var(--search-elsewhere-max-width);
  }

  /* An ID that is cut tells nothing. */
  .command-picker__elsewhere[data-from='shownId'] {
    flex-shrink: 0;
  }

  .command-picker__place {
    flex: 0 1 auto;
    max-width: var(--search-place-max-width);
  }

  .command-picker__cut {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .command-picker__why {
    flex: 0 0 auto;
  }

  .command-picker__section {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .command-picker__end {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-2);
    margin-left: auto;
  }

  .command-picker__lasted {
    font-variant-numeric: tabular-nums;
  }

  .command-picker__permission {
    display: inline-flex;
    color: var(--on-lamp-weak);
  }

  /* Weight alone fails in an already-bold name, and a light tint alone is too faint against
     its row, so a match carries all three. */
  mark {
    border-radius: var(--radius-full);
    background-color: var(--bg-mark);
    color: var(--fg-default);
    text-decoration: underline;
    text-decoration-thickness: var(--line-width);
    text-underline-offset: var(--match-line-offset);
    font-weight: var(--weight-semibold);
  }

  .command-picker__footer {
    flex: 1 1 auto;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  /* Read by a screen reader, not drawn. */
  .command-picker__announcement {
    position: absolute;
    width: var(--line-width);
    height: var(--line-width);
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  @media (forced-colors: active) {
    /* Forced colors drop the fill, leaving MarkText on Canvas, which can hide the text. */
    mark {
      background-color: Mark;
      color: MarkText;
    }

    .command-picker__option[aria-selected='true'] {
      outline: var(--line-width-strong) solid Highlight;
      outline-offset: calc(-1 * var(--ring-width));
    }
  }
</style>
