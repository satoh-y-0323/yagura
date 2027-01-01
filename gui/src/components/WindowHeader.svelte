<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The header of one window, the same in Focus and on the Canvas: its name, the
   * folder and the CLI it runs, its status and since when, the button that shows
   * every window, and `⋯`, whose menu has everything else about the window.
   * Display only; every operation goes through `WindowControls`.
   *
   * The name is what must be read, so a narrow header first gives the status a place
   * under it, then drops the rest in one fixed order: the word of the button, the
   * folder and the CLI, the time, the status word, the button. The name, the status
   * icon and `⋯` never go, and what went is in the menu.
   */
  import type { DisplayLine } from '../display/untrusted-text';
  import { formatPathLeafForDisplay } from '../display/untrusted-text';
  import type { WindowActions } from '../session/window-actions';
  import type { Wait } from '../sidebar/lamp';
  import type { WindowEntry } from '../stores/window-registry';
  import { shownStatusOf } from '../shown-status';
  import { callsYou } from '../status-tone';
  import type { ThemeStore } from '../theme/theme-store';
  import {
    describeUnknownReasonSuffix,
    describeWaited,
    describeWindowLocation,
    workArea,
  } from '../ui-messages';
  import type { WindowTicketChip } from '../plans/owner-ticket-chip';
  import StatusBadge from './StatusBadge.svelte';
  import { tooltip } from './tooltip';
  import WindowControls from './WindowControls.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let entry: WindowEntry;
  export let actions: WindowActions;
  /** The application theme store; the window menu reads and overrides it. */
  export let themeStore: ThemeStore;
  /** `canvas` is more compact, and its menu adds minimize and maximize. */
  export let variant: 'focus' | 'canvas';
  /** What the window's CLI is called, `null` when it has none. */
  export let cliName: DisplayLine | null;
  /** The windows the user has seen and put off, which no lamp is lit for. */
  export let seen: ReadonlySet<string>;
  /** How long the status has lasted, and how bright its lamp is if it calls for the user. */
  export let elapsed: Wait;
  /** Shows every window on the map. */
  export let onSeeAll: () => void;
  /** Shows this window alone; `null` where the windows are not shown together. */
  export let onShowOnly: (() => void) | null;
  /** Callback to open the rename dialog for this window. */
  export let onRename: (() => void) | undefined = undefined;
  /** Begins continuing this window's work in another CLI. */
  export let onContinue: (() => void) | undefined = undefined;
  /** The reference of a plan this window owns, `null` when it owns none with one. */
  export let ticketChip: WindowTicketChip | null = null;
  /** Opens the chip's plan in the Board. */
  export let onOpenTicketChip: ((chip: WindowTicketChip) => void) | undefined = undefined;

  const instance = instanceCount++;
  const titleId = `window-header-title-${instance}`;
  const descriptionId = `window-header-description-${instance}`;

  $: place = workArea.windowPlace(formatPathLeafForDisplay(entry.cwd), cliName);
</script>

<div
  class="window-header window-header--{variant}"
  role="group"
  aria-labelledby={titleId}
  aria-describedby={descriptionId}
>
  <div class="window-header__row">
    <h2
      id={titleId}
      class="window-header__title"
      use:tooltip={{ text: entry.displayName, announcedElsewhere: true }}
    >
      {entry.displayName}
    </h2>
    <span
      class="window-header__place"
      use:tooltip={{ text: entry.displayCwd, announcedElsewhere: true }}>{place}</span
    >
    <span class="window-header__status">
      <StatusBadge
        status={shownStatusOf(entry)}
        needsYou={callsYou(entry, seen)}
        variant="label"
        reason={describeUnknownReasonSuffix(entry.detected)}
        lasted={elapsed.minutes === null ? null : describeWaited(elapsed.minutes)}
        lamp={elapsed.lamp}
      />
    </span>
    <span class="window-header__controls">
      <WindowControls
        {entry}
        {actions}
        {themeStore}
        {cliName}
        {onSeeAll}
        {onRename}
        {onContinue}
        {ticketChip}
        {onOpenTicketChip}
        {onShowOnly}
        offersSizeControls={variant === 'canvas'}
      />
    </span>
    <span id={descriptionId} hidden
      >{describeWindowLocation({ vendor: cliName, cwd: entry.displayCwd })}</span
    >
  </div>
</div>

<style>
  .window-header {
    flex: 0 0 auto;
    container-type: inline-size;
    min-width: 0;
    border-bottom: var(--line-width) solid var(--line);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
  }

  /* The padding sits here, inside the container, so that a narrow header can give it up. */
  .window-header__row {
    display: grid;
    grid-template:
      'title status controls' auto
      'place status controls' auto / minmax(0, 1fr) auto auto;
    align-items: center;
    column-gap: var(--space-3);
    padding: var(--space-2) var(--space-3) var(--space-2) var(--space-4);
  }

  .window-header--canvas .window-header__row {
    padding: var(--space-1) var(--space-2) var(--space-1) var(--space-3);
  }

  .window-header__title,
  .window-header__place {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .window-header__title {
    grid-area: title;
    margin: 0;
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
    line-height: var(--leading);
  }

  .window-header--canvas .window-header__title {
    font-size: var(--text-md);
  }

  /* As wide as its words, so that its tooltip is not told beside them. */
  .window-header__place {
    grid-area: place;
    justify-self: start;
    max-width: 100%;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    line-height: var(--leading);
  }

  .window-header__status {
    grid-area: status;
    display: inline-flex;
    min-width: 0;
  }

  .window-header__controls {
    grid-area: controls;
    display: inline-flex;
  }

  /* From here down each width is where the parts still shown would leave the name too little. */
  @container (inline-size < 480px) {
    .window-header__row {
      grid-template:
        'title title controls' auto
        'status place controls' auto / auto minmax(0, 1fr) auto;
      column-gap: var(--space-2);
    }

    .window-header__row :global(.window-controls__view-word) {
      display: none;
    }
  }

  @container (inline-size < 300px) {
    .window-header__place {
      display: none;
    }
  }

  @container (inline-size < 260px) {
    .window-header__row :global(.status-badge__lasted) {
      display: none;
    }
  }

  /* One line: the windows this narrow are low as well. */
  @container (inline-size < 220px) {
    .window-header__row {
      grid-template: 'status title controls' auto / auto minmax(0, 1fr) auto;
      column-gap: var(--space-1);
    }

    /* Hidden from sight only: the word stays the status's name for assistive technology. */
    .window-header__row :global(.status-badge__text) {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }

    .window-header__row :global(.status-badge--label[data-lamp]) {
      padding: 0 var(--space-1);
    }
  }

  @container (inline-size < 200px) {
    .window-header--canvas .window-header__row {
      padding: 0 var(--space-1);
    }

    .window-header__row :global(.window-controls__view) {
      display: none;
    }
  }

  /* An ellipsis would take the room of the few letters that fit. */
  @container (inline-size < 100px) {
    .window-header__title {
      text-overflow: clip;
    }
  }
</style>
