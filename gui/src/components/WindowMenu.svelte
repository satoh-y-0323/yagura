<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The `⋯` menu of one window, the same in its header and on its row of the
   * sidebar, under the window's name: every operation on the window, its theme,
   * then what is worth knowing of it.
   */
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { WindowTicketChip } from '../plans/owner-ticket-chip';
  import { resolveConfirmTarget } from '../session/confirm-target';
  import type { WindowActions } from '../session/window-actions';
  import type { ThemeOption } from '../theme/window-theme-options';
  import {
    buttons,
    continuing,
    describeInterruptHint,
    describeQueuedMessages,
    describeUnknownExplanation,
    hints,
    menus,
    plans,
    themes,
    workArea,
  } from '../ui-messages';
  import { badgeReference } from '../plans/owner-ticket-chip';
  import type { IconName } from '../icons/icon-paths';
  import Icon from './Icon.svelte';
  import { mcpMarkOf } from './mcp-mark';
  import PopupMenu, { type CloseReason } from './PopupMenu.svelte';
  import { statusReportMarkOf } from './status-report-mark';
  import WindowMark from './WindowMark.svelte';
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
  /** Begins continuing the window's work in another CLI. */
  export let onContinue: () => void;
  /** What the window's CLI is called, `null` when it has none. */
  export let cliName: DisplayLine | null;
  /** Shows every window on the map; `null` while the map is shown. */
  export let onSeeAll: (() => void) | null;
  /** Shows this window alone; `null` where the windows are not shown together. */
  export let onShowOnly: (() => void) | null;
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
  const continueBlockId = `window-menu-${instance}-continue-block`;
  const sizeBlockId = `window-menu-${instance}-size-block`;
  const planId = `window-menu-${instance}-plan`;
  const factId = `window-menu-${instance}-fact`;

  $: anchorRect = isOpen && anchor ? (at ?? anchor.getBoundingClientRect()) : null;
  $: interruptTarget = resolveConfirmTarget(entry.detected.status, 'interrupt');
  $: unknownExplanation = describeUnknownExplanation(entry.detected, entry.displayDetectionWarning);

  /** Why the window's work cannot go on in another CLI now, `null` when it can. */
  let continueBlock: UiText | null;
  $: continueBlock =
    entry.transcript === 'known'
      ? null
      : entry.transcript === 'never'
        ? menus.transcriptNeverTold
        : menus.transcriptAwaited;

  /** One thing the menu only tells: `value` is what `label` names, `null` when the label says it all. */
  interface Fact {
    key: string;
    icon: IconName | null;
    label: UiText;
    value: UiText | DisplayLine | null;
  }

  $: mcpMark = mcpMarkOf(entry.mcpConnected);
  $: reportMark = statusReportMarkOf(entry.statusReportsMissing);
  let facts: readonly Fact[];
  $: facts = [
    ...(cliName === null ? [] : [{ key: 'cli', icon: null, label: menus.cli, value: cliName }]),
    ...(entry.continues === null
      ? []
      : [
          {
            key: 'continues',
            icon: null,
            label: menus.continues,
            value: entry.continues.started
              ? continuing.factReceived(entry.continues.displayName)
              : continuing.factUnconfirmed(entry.continues.displayName),
          },
        ]),
    { key: 'folder', icon: 'folder' as const, label: menus.folder, value: entry.displayCwd },
    ...(entry.room === null
      ? []
      : [
          {
            key: 'room',
            icon: 'messages-square' as const,
            label: menus.room,
            value: entry.room.displayName,
          },
        ]),
    ...(entry.queuedCount === undefined
      ? []
      : [
          {
            key: 'queued',
            icon: 'mail' as const,
            label: describeQueuedMessages(entry.queuedCount),
            value: null,
          },
        ]),
    ...(mcpMark === null
      ? []
      : [{ key: 'mcp', icon: 'plug' as const, label: hints[mcpMark.tooltipKey], value: null }]),
    ...(reportMark === null
      ? []
      : [
          {
            key: 'reports',
            icon: 'scan-text' as const,
            label: hints[reportMark.tooltipKey],
            value: null,
          },
        ]),
    ...(unknownExplanation === null
      ? []
      : [
          {
            key: 'why',
            icon: 'info' as const,
            label: hints.whyUnknown,
            value: unknownExplanation,
          },
        ]),
  ];
</script>

<PopupMenu {isOpen} label={entry.displayName} anchor={anchorRect} keepOpenWithin={anchor} {onClose}>
  <div class="window-menu__heading" aria-hidden="true">{entry.displayName}</div>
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
  <button
    type="button"
    class="popup-menu__item"
    class:window-menu__item--told={continueBlock !== null}
    role="menuitem"
    aria-disabled={continueBlock === null ? undefined : 'true'}
    aria-describedby={continueBlock === null ? undefined : continueBlockId}
    on:click={onContinue}
  >
    <span class="popup-menu__label">{menus.continueInAnotherCli}</span>
    {#if continueBlock !== null}<span
        id={continueBlockId}
        class="popup-menu__badge"
        aria-hidden="true">{continueBlock}</span
      >{/if}
  </button>
  {#if ticketChip !== null && onOpenTicketChip !== undefined}
    {@const chip = ticketChip}
    {@const open = onOpenTicketChip}
    {@const ref = badgeReference(chip.ref)}
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-describedby={planId}
      on:click={() => open(chip)}
    >
      <span class="popup-menu__label">{menus.openPlan}</span>
      <span id={planId} class="popup-menu__badge window-menu__plan" aria-hidden="true"
        ><span
          >{ref.text}{#if ref.cut}…{/if}{plans.windowBadgeTitle(chip.planTitle)}</span
        >{#if chip.others > 0}<span class="window-menu__plan-others"
            >{plans.windowBadgeOthers(chip.others)}</span
          >{/if}</span
      >
    </button>
  {/if}
  {#if onSeeAll !== null}
    <button type="button" class="popup-menu__item" role="menuitem" on:click={onSeeAll}>
      <span class="popup-menu__label">{workArea.seeAllWindows}</span>
    </button>
  {/if}
  {#if onShowOnly !== null}
    <button type="button" class="popup-menu__item" role="menuitem" on:click={onShowOnly}>
      <span class="popup-menu__label">{workArea.showOnlyThisWindow}</span>
    </button>
  {/if}
  <button
    type="button"
    class="popup-menu__item"
    role="menuitem"
    on:click={() => {
      void actions.close(entry);
    }}
  >
    <span class="popup-menu__label">{menus.closeWindow}</span>
  </button>
  <hr class="popup-menu__divider" />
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
  <hr class="popup-menu__divider" />
  <!-- Nothing to choose from here on: each item is a stop for the arrows, so its text can be read. -->
  <button
    type="button"
    class="popup-menu__item window-menu__fact"
    role="menuitem"
    aria-disabled="true"
    aria-describedby={`${factId}-id`}
  >
    <span class="popup-menu__label">{menus.windowId}</span>
    <span id={`${factId}-id`} class="popup-menu__badge window-menu__value" aria-hidden="true">
      <WindowMark mark={entry.mark} windowId={entry.displayWindowId} />
    </span>
  </button>
  {#each facts as fact (fact.key)}
    <button
      type="button"
      class="popup-menu__item window-menu__fact"
      class:window-menu__fact--whole={fact.value === null || fact.key === 'why'}
      role="menuitem"
      aria-disabled="true"
      aria-describedby={fact.value === null ? undefined : `${factId}-${fact.key}`}
    >
      {#if fact.icon !== null}
        <span class="popup-menu__icon"><Icon name={fact.icon} size="sm" /></span>
      {/if}
      <span class="popup-menu__label">{fact.label}</span>
      {#if fact.value !== null}
        <span
          id={`${factId}-${fact.key}`}
          class="popup-menu__badge window-menu__value"
          aria-hidden="true">{fact.value}</span
        >
      {/if}
    </button>
  {/each}
</PopupMenu>

<style>
  /* The menu is as wide as its operations: a long name goes on below. */
  .window-menu__heading {
    width: 0;
    min-width: 100%;
    padding: var(--space-1) var(--space-2);
    color: var(--fg-default);
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    overflow-wrap: anywhere;
  }

  .window-menu__theme-item {
    padding: var(--space-1) var(--space-2);
  }

  .window-menu__theme-label {
    color: var(--fg-default);
    font-size: var(--text-sm);
  }

  .window-menu__plan {
    display: flex;
    max-width: var(--menu-value-max-width);
  }

  /* The plan's title gives way; "+N" stays whole. */
  .window-menu__plan > :first-child {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .window-menu__plan-others {
    flex: 0 0 auto;
    margin-inline-start: var(--space-1);
  }

  .popup-menu__item.window-menu__fact {
    cursor: default;
  }

  .popup-menu__badge.window-menu__value {
    max-width: var(--menu-value-max-width);
    color: var(--fg-default);
    overflow-wrap: anywhere;
  }

  /* A sentence takes the width of the menu. */
  .window-menu__fact--whole .popup-menu__label,
  .window-menu__fact--whole .window-menu__value {
    grid-column: 2 / -1;
    max-width: var(--menu-sentence-max-width);
  }

  /* A reason too long to stand beside its item goes below it. */
  .window-menu__item--told .popup-menu__badge {
    grid-column: 2 / -1;
    max-width: var(--menu-sentence-max-width);
    white-space: normal;
  }

  .window-theme-select {
    flex: 1;
  }
</style>
