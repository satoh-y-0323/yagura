<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * What stands in the place of a request for permission that ended while the keyboard was on it:
   * what was asked, how it ended, and a button to leave it. It waits for nobody, so no lamp is lit.
   */
  import { afterUpdate, onDestroy } from 'svelte';

  import type { UiText } from '../display/ui-text';
  import { isImeKey } from '../keymap/key-chord';
  import type { ApprovalCardPlace, CardNeeds, CardWidths } from '../session/approval-card-place';
  import type { EndedRequest } from '../session/approval-ended';
  import { dialogs } from '../ui-messages';
  import ApprovalHeadline from './ApprovalHeadline.svelte';
  import Icon from './Icon.svelte';
  import { createButtonGuard } from './answer-guard';
  import { reportsFit, type BandFit } from './band-fit';
  import { reportsNeeds } from './card-need';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let ended: EndedRequest;
  /** Where the card is drawn; `null` for a band, which stands in its window. */
  export let card: ApprovalCardPlace | null = null;
  /** What its button says: where the keyboard goes from here. */
  export let closeLabel: UiText;
  /** How many requests come up once it is closed. */
  export let waitingCount: number;
  /** What the user sees here and where, for the guard of the button; see `ApprovalDisplay`. */
  export let seenAs: string | null;
  /** Whether a modal dialog is open, which nothing outside it is read out through. */
  export let isBehindModal: boolean;
  /** The user closed it. */
  export let onClose: () => void;
  /** The focus went from it to nothing on the page. */
  export let onLeave: () => void;
  export let onFit: ((requestId: string, fit: BandFit) => void) | null = null;
  export let cardWidths: CardWidths | null = null;
  export let onNeeds: ((requestId: string, needs: CardNeeds) => void) | null = null;

  // A press meant for the request that was here a moment ago does not close it unread.
  const guard = createButtonGuard();
  afterUpdate(guard.look);

  const instance = instanceCount++;
  const titleId = `approval-ended-${instance}`;
  const saidId = `approval-ended-said-${instance}`;
  const waitingId = `approval-ended-waiting-${instance}`;

  let isGone = false;
  onDestroy(() => {
    isGone = true;
  });

  function close(event: Event): void {
    if (guard.accepts(event)) {
      onClose();
    }
  }

  function handleKeydown(event: KeyboardEvent): void {
    if (isImeKey(event)) {
      // The Enter that confirms a conversion would press the button.
      event.preventDefault();
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) {
        close(event);
      }
    }
  }

  function handleFocusOut({ relatedTarget }: FocusEvent): void {
    if (relatedTarget !== null) {
      return;
    }
    // Where the focus went is only known after this event; in another application it is still here.
    setTimeout(() => {
      if (!isGone && document.hasFocus() && document.activeElement === document.body) {
        onLeave();
      }
    });
  }

  /** A press leaves the keyboard where it is. */
  function keepKeyboard(event: MouseEvent): void {
    event.preventDefault();
  }
</script>

<!-- The press is only kept from moving the focus, and the keys act for the button inside. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  class="ended"
  class:ended--card={card !== null}
  style:top={card === null ? undefined : `${card.top}px`}
  style:width={card === null ? undefined : `${card.width}px`}
  style:max-height={card === null ? undefined : `${card.maxHeight}px`}
  data-approval={ended.requestId}
  aria-labelledby={titleId}
  use:reportsFit={onFit === null ? null : (fit) => onFit?.(ended.requestId, fit)}
  use:reportsNeeds={cardWidths === null
    ? null
    : { widths: cardWidths, onNeeds: (needs) => onNeeds?.(ended.requestId, needs) }}
  on:mousedown={keepKeyboard}
  on:keydown={handleKeydown}
  on:focusout={handleFocusOut}
>
  <div class="ended__row">
    <span class="ended__icon"><Icon name="shield-exclamation-point" size="md" /></span>
    <div class="ended__said">
      <!-- Read out as a request is; see `ApprovalDialog`. -->
      <div role="alert">
        {#key isBehindModal}
          <p class="ended__title" id={titleId}>{dialogs.approvalEndedTitle}</p>
          <p class="ended__text" id={saidId}>
            <span><ApprovalHeadline headline={ended.headline} />{dialogs.approvalEndedStop}</span>
            <span>{dialogs.approvalEndedReasons[ended.reason]}</span>
          </p>
        {/key}
      </div>
      {#if waitingCount > 0}
        <p class="ended__waiting" id={waitingId}>{dialogs.approvalEndedWaiting(waitingCount)}</p>
      {/if}
    </div>
    <div class="ended__actions" use:guard.watch={seenAs}>
      <button
        type="button"
        class="btn btn-secondary"
        data-approval-first
        aria-describedby={waitingCount > 0
          ? `${titleId} ${saidId} ${waitingId}`
          : `${titleId} ${saidId}`}
        on:click={close}
      >
        {closeLabel}
      </button>
    </div>
  </div>
</section>

<style>
  .ended {
    flex: 0 0 auto;
    container-type: inline-size;
    min-width: 0;
    padding: var(--space-3) var(--space-4);
    /* Heavier than any divider: what the terminal draws under it must not pass for a part of it. */
    border-bottom: var(--line-width-strong) solid var(--line-strong);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
    font-size: var(--text-sm);
    line-height: var(--leading);
  }

  .ended--card {
    position: absolute;
    right: var(--space-4);
    left: auto;
    z-index: var(--z-popover);
    box-sizing: border-box;
    overflow: auto;
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-overlay);
  }

  .ended p {
    margin: 0;
  }

  .ended__row {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--space-2);
    align-items: start;
  }

  .ended__icon {
    display: inline-flex;
    padding-top: 2px;
    color: var(--fg-muted);
  }

  .ended__title {
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
  }

  .ended__text {
    color: var(--fg-muted);
    overflow-wrap: anywhere;
  }

  .ended__text :global(.approval-name) {
    color: var(--fg-default);
  }

  .ended__waiting {
    font-size: var(--text-xs);
    line-height: var(--leading-long);
  }

  .ended__actions {
    display: flex;
    grid-column: 2;
  }

  @container (inline-size >= 480px) {
    .ended:not(.ended--card) .ended__row {
      grid-template-columns: auto minmax(0, 1fr) auto;
    }

    .ended:not(.ended--card) .ended__actions {
      grid-column: 3;
    }
  }

  @media (forced-colors: active) {
    .ended--card {
      border-color: CanvasText;
    }
  }
</style>
