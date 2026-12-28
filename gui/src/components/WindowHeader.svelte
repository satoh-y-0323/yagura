<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The header of one window, the same in Focus and on the Canvas: where the
   * window belongs, its name, its status, its marks and its operations.
   * Display only; every operation goes through `WindowControls`, and the
   * reference badge through the callback it is handed.
   *
   * The marks are icons, so what each means -- with the vendor and the
   * working directory, which are not shown as text -- is the header's
   * accessible description rather than a tooltip alone.
   *
   * A header too narrow for everything drops its parts in one fixed order: the ID,
   * the place, the marks and the badge, the status word, then the buttons the
   * window menu repeats. The name, the status icon and close never go.
   */
  import type { WindowActions } from '../session/window-actions';
  import type { WindowEntry } from '../stores/window-registry';
  import { roomNameOf } from '../sidebar/room-groups';
  import { needsYou } from '../status-tone';
  import type { ThemeStore } from '../theme/theme-store';
  import {
    describeUnknownExplanation,
    describeUnknownReasonSuffix,
    describeWindowHeader,
    hints,
    plans,
  } from '../ui-messages';
  import { badgeReference, type WindowTicketChip } from '../plans/owner-ticket-chip';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import { mcpMarkOf } from './mcp-mark';
  import McpMark from './McpMark.svelte';
  import QueuedMark from './QueuedMark.svelte';
  import StatusBadge from './StatusBadge.svelte';
  import { statusReportMarkOf } from './status-report-mark';
  import StatusReportMark from './StatusReportMark.svelte';
  import { tooltip } from './tooltip';
  import WindowControls from './WindowControls.svelte';
  import WindowMark from './WindowMark.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let entry: WindowEntry;
  export let actions: WindowActions;
  /** The application theme store; the window menu reads and overrides it. */
  export let themeStore: ThemeStore;
  /** `canvas` adds minimize and maximize; Focus has no window size to change. */
  export let variant: 'focus' | 'canvas';
  /** Callback to open the rename dialog for this window. */
  export let onRename: (() => void) | undefined = undefined;
  /** The reference of a plan this window owns, `null` when it owns none with one. */
  export let ticketChip: WindowTicketChip | null = null;
  /** Opens the chip's plan in the Board. */
  export let onOpenTicketChip: ((chip: WindowTicketChip) => void) | undefined = undefined;

  const instance = instanceCount++;
  const titleId = `window-header-title-${instance}`;
  const descriptionId = `window-header-description-${instance}`;

  // The same name the sidebar's room heading shows for this window.
  $: placeName = roomNameOf(entry);
  $: unknownExplanation = describeUnknownExplanation(entry.detected, entry.displayDetectionWarning);
  $: description = describeWindowHeader({
    vendor: entry.displayVendor,
    cwd: entry.displayCwd,
    showsMcpMark: mcpMarkOf(entry.mcpConnected) !== null,
    showsStatusReportMark: statusReportMarkOf(entry.statusReportsMissing) !== null,
    queuedCount: entry.queuedCount,
  });
</script>

<div
  class="window-header window-header--{variant}"
  role="group"
  aria-labelledby={titleId}
  aria-describedby={descriptionId}
>
  <div class="window-header__row">
    <span class="window-header__place">
      <Icon name={entry.room === null ? 'folder' : 'messages-square'} size="xs" />
      <span
        class="window-header__place-name"
        use:tooltip={{ text: placeName, announcedElsewhere: true }}>{placeName}</span
      >
      <Icon name="chevron-right" size="xs" />
    </span>
    <h2
      id={titleId}
      class="window-header__title"
      use:tooltip={{ text: entry.displayName, announcedElsewhere: true }}
    >
      {entry.displayName}
    </h2>
    <StatusBadge
      status={entry.detected.status}
      needsYou={needsYou(entry)}
      variant="label"
      reason={describeUnknownReasonSuffix(entry.detected)}
    />
    {#if unknownExplanation !== null}
      <IconButton
        data-window-control
        class="window-header__why"
        label={hints.whyUnknown}
        toggletip={unknownExplanation}
      >
        <Icon name="info" size="sm" />
      </IconButton>
    {/if}
    <span class="window-header__marks">
      <McpMark mcpConnected={entry.mcpConnected} />
      <StatusReportMark statusReportsMissing={entry.statusReportsMissing} />
      <QueuedMark count={entry.queuedCount} />
    </span>
    {#if ticketChip !== null && onOpenTicketChip !== undefined}
      {@const chip = ticketChip}
      {@const open = onOpenTicketChip}
      {@const ref = badgeReference(chip.ref)}
      <!-- A window control: pressing it leaves the keyboard where it was rather than in the terminal. -->
      <button
        type="button"
        class="window-header__ticket"
        data-window-control
        use:tooltip={{ text: plans.windowBadgeDescription(chip.others) }}
        on:click={() => open(chip)}
      >
        <span class="window-header__ticket-ref"
          >{ref.text}{#if ref.cut}…{/if}</span
        >
        <span class="window-header__ticket-title">{plans.windowBadgeTitle(chip.planTitle)}</span>
        {#if chip.others > 0}
          <span class="window-header__ticket-others">{plans.windowBadgeOthers(chip.others)}</span>
        {/if}
      </button>
    {/if}
    <span class="window-header__spacer"></span>
    <span class="window-header__mark">
      <WindowMark mark={entry.mark} windowId={entry.displayWindowId} size="header" />
    </span>
    <WindowControls
      {entry}
      {actions}
      {themeStore}
      {onRename}
      {ticketChip}
      {onOpenTicketChip}
      offersSizeControls={variant === 'canvas'}
    />
    <span id={descriptionId} hidden>{description}</span>
  </div>
</div>

<style>
  .window-header {
    flex: 0 0 auto;
    container-type: inline-size;
    min-width: 0;
    border-bottom: var(--line-width) solid var(--line);
    background-color: var(--bg-chrome);
    color: var(--fg-default);
  }

  /* The padding sits here, inside the container, so that a narrow header can give it up. */
  .window-header__row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 100%;
  }

  .window-header--focus {
    container-name: focus-header;
    height: 36px;
  }

  .window-header--focus .window-header__row {
    padding: 0 var(--space-2) 0 var(--space-3);
  }

  .window-header--canvas {
    container-name: canvas-header;
    height: 32px;
  }

  .window-header--canvas .window-header__row {
    padding: 0 var(--space-1) 0 var(--space-2);
  }

  /* The place, the name and the badge give way before the status word does; the
     floors leave the place and the badge the start of their text. */
  .window-header__place {
    display: inline-flex;
    flex: 0 100 auto;
    align-items: center;
    gap: var(--space-1);
    min-width: 48px;
    max-width: 30%;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .window-header__place-name,
  .window-header__title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .window-header__title {
    flex: 0 100 auto;
    min-width: 0;
    margin: 0;
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
  }

  .window-header__row :global(.status-badge--label) {
    flex-shrink: 1;
    min-width: 26px;
  }

  /* A ghost icon button: no frame, the hover and focus layers come from the tokens. */
  :global(.window-header__why) {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: center;
    min-width: var(--icon-button-hit-min);
    min-height: var(--icon-button-hit-min);
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background-color: transparent;
    color: var(--fg-muted);
    cursor: pointer;
  }

  :global(.window-header__why:hover) {
    background-color: var(--bg-control-strong);
  }

  :global(.window-header__why:focus-visible) {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  /* The marks recede behind the status pill: one muted colour for all of them. */
  .window-header__marks {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-2);
    color: var(--fg-muted);
  }

  .window-header__marks :global(svg) {
    color: var(--fg-muted);
  }

  /* The plan's title gives way first, then the end of the reference; "+N" stays whole. */
  .window-header__ticket {
    display: inline-flex;
    flex: 0 100 auto;
    align-items: center;
    min-width: 40px;
    max-width: 40%;
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: transparent;
    color: var(--fg-muted);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .window-header__ticket:hover {
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
  }

  .window-header__ticket:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .window-header__ticket-ref {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .window-header__ticket-title {
    flex: 0 1000 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: pre;
  }

  .window-header__ticket-others {
    flex: 0 0 auto;
    margin-inline-start: var(--space-1);
    font-variant-numeric: tabular-nums;
  }

  .window-header__spacer {
    flex: 1 1 auto;
  }

  /* The mark and its ID are drawn whole or not at all: a cut ID could pass for the start of another. */
  .window-header__mark {
    display: inline-flex;
    flex: 0 0 auto;
  }

  /* A badge can crowd a header of any width; below this one it may be gone. */
  @container (inline-size >= 448px) {
    .window-header__row:has(.window-header__ticket) .window-header__title {
      min-width: 5em;
    }
  }

  /* The name's floor: a few letters, whatever stands beside it. The status word stays
     whole and the reason after it is cut, so a long reason does not push out the place. */
  @container (inline-size < 700px) {
    .window-header__title {
      min-width: 5em;
    }

    .window-header__row :global(.status-badge--label) {
      max-width: 130px;
    }
  }

  /* What goes as the header narrows, in this order. Each width is where the parts still
     shown, at their widest, would leave the name less than its floor. Canvas needs more
     because of its two size buttons; Focus never gets narrow enough to lose a button
     (MIN_WINDOW_SIZE in float-layout.ts). */
  @container canvas-header (inline-size < 576px) {
    .window-header__mark :global(.window-mark__id) {
      display: none;
    }
  }

  @container canvas-header (inline-size < 508px) {
    .window-header__place {
      display: none;
    }
  }

  @container canvas-header (inline-size < 448px) {
    .window-header__marks,
    .window-header__ticket,
    .window-header__mark {
      display: none;
    }
  }

  @container canvas-header (inline-size < 384px) {
    /* Hidden from sight only: the word stays the status's name for assistive technology. */
    .window-header__row :global(.status-badge__text) {
      position: absolute;
      width: 1px;
      height: 1px;
      clip-path: inset(50%);
    }

    .window-header__row :global(.status-badge--label) {
      min-width: 22px;
      padding: 0 var(--space-1);
    }
  }

  @container canvas-header (inline-size < 288px) {
    .window-header__row {
      gap: var(--space-1);
    }

    .window-header__title {
      min-width: 4em;
    }

    .window-header__row :global(.window-header__why),
    .window-header__row :global(.window-controls__extra) {
      display: none;
    }
  }

  @container focus-header (inline-size < 528px) {
    .window-header__mark :global(.window-mark__id) {
      display: none;
    }
  }

  @container focus-header (inline-size < 464px) {
    .window-header__place {
      display: none;
    }
  }

  @container focus-header (inline-size < 404px) {
    .window-header__marks,
    .window-header__ticket,
    .window-header__mark {
      display: none;
    }
  }

  @container focus-header (inline-size < 340px) {
    /* Hidden from sight only: the word stays the status's name for assistive technology. */
    .window-header__row :global(.status-badge__text) {
      position: absolute;
      width: 1px;
      height: 1px;
      clip-path: inset(50%);
    }

    .window-header__row :global(.status-badge--label) {
      min-width: 22px;
      padding: 0 var(--space-1);
    }
  }

  /* Only a tiled window is this narrow. The sidebar row's menu still has every operation. */
  @container canvas-header (inline-size < 160px) {
    .window-header--canvas .window-header__row {
      gap: var(--space-1);
      padding: 0 var(--space-1) 0 var(--space-1);
    }

    .window-header__title {
      flex: 1 1 auto;
      min-width: 0;
    }

    .window-header__row :global(.status-badge--label) {
      min-width: 0;
      height: auto;
      padding: 0;
      box-shadow: none;
    }

    .window-header__spacer,
    .window-header__row :global(.window-controls__menu) {
      display: none;
    }
  }

  /* An ellipsis would take the room of the few letters that fit. */
  @container canvas-header (inline-size < 100px) {
    .window-header--canvas .window-header__row {
      gap: var(--space-1);
      padding: 0 var(--space-1);
    }

    .window-header__title {
      text-overflow: clip;
    }
  }
</style>
