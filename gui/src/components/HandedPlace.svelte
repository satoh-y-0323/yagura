<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * What is handed to another CLI so that it goes on with a window's work: the
   * place of the transcript, in full, what there is to know before handing it
   * over, and why it cannot be when it cannot.
   */
  import type { UiText } from '../display/ui-text';
  import type { TranscriptPlace } from '../ipc/session-boundary';
  import { placeLines } from '../session/continue-model';
  import { formatWholePathForDisplay } from '../display/untrusted-text';
  import { continuing } from '../ui-messages';
  import FormNotice from './FormNotice.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** The place, `null` while it is not known here. */
  export let place: TranscriptPlace | null;
  /** Why it cannot be handed over now, `null` when it can. */
  export let block: UiText | null;
  /** Whether that is only because the daemon has not answered yet. */
  export let isAsking: boolean;
  /** Whether the place is shown anew after it turned out not to be the one shown before. */
  export let hasChanged: boolean;
  /** The id of `block`'s element, for the button it keeps from acting. */
  export let blockId: string;
  /** Asks for the place anew. */
  export let onCheckAgain: () => void;

  instanceCount += 1;
  const headingId = `handed-place-${instanceCount}`;
  const detailsId = `${headingId}-details`;

  let region: HTMLElement | null = null;

  export function focus(): void {
    region?.focus();
  }

  /** The button goes while the answer is awaited, so the focus goes to what it is about. */
  function checkAgain(): void {
    focus();
    onCheckAgain();
  }

  $: linkedTo =
    place?.usual_leads_to === undefined ? null : formatWholePathForDisplay(place.usual_leads_to);
</script>

<!-- A stop for Tab, so that it is read before the button and a long place can be scrolled to. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class="handed-place"
  role="group"
  aria-labelledby={headingId}
  aria-describedby={detailsId}
  tabindex="0"
  bind:this={region}
>
  <h3 class="handed-place__heading" id={headingId}>{continuing.placeHeading}</h3>
  <div class="handed-place__details" id={detailsId}>
    {#if hasChanged}
      <FormNotice text={continuing.changed} />
    {/if}
    {#if place !== null}
      <dl class="handed-place__lines">
        {#each placeLines(place) as line (line.key)}
          <div>
            <dt>{line.label}</dt>
            <dd data-place={line.key}>{line.value}</dd>
          </div>
        {/each}
      </dl>
      <p>{continuing.mayBePrevious}</p>
      {#if place.usual === 'outside'}
        <FormNotice text={continuing.outsideUsual} />
      {:else if place.usual === 'linked'}
        <FormNotice text={continuing.linkedUsual(linkedTo)} />
      {/if}
    {/if}
    {#if block !== null}
      <div id={blockId}>
        {#if isAsking}
          <p role="status">{block}</p>
        {:else}
          <FormNotice text={block} />
        {/if}
      </div>
      {#if !isAsking}
        <button
          type="button"
          class="btn btn-secondary handed-place__again"
          aria-describedby={blockId}
          on:click={checkAgain}
        >
          {continuing.checkAgain}
        </button>
      {/if}
    {/if}
    <ul class="handed-place__disclosures">
      <li>{continuing.disclosures.readsAll}</li>
      <li>{continuing.disclosures.mayBeSent}</li>
      <li>{continuing.disclosures.placeOnly}</li>
    </ul>
  </div>
</div>

<style>
  .handed-place {
    padding: var(--space-3);
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-md);
  }

  .handed-place:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .handed-place__heading {
    margin: 0 0 var(--space-2);
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
  }

  .handed-place__details p {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .handed-place__details {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .handed-place__lines {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
  }

  .handed-place__lines dt {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  /* Each space as it stands, so that two in a row do not read as one. */
  .handed-place__lines dd {
    margin: 0;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    line-height: var(--leading);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .handed-place__again {
    align-self: flex-start;
  }

  .handed-place__disclosures {
    margin: 0;
    padding-inline-start: var(--space-4);
    font-size: var(--text-sm);
    line-height: var(--leading);
  }
</style>
