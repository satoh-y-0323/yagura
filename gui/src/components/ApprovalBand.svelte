<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The band over a window's terminal in which yagura asks whether the window may do
   * what it asked for. It says what the approval dialog says, except who asks, as that
   * is the window it stands in. It never takes the focus, so a key meant for the
   * terminal answers nothing.
   */
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { ApprovalRequest } from '../ipc/session-boundary';
  import { isWithinGuard } from '../session/approval-queue';
  import { approvalFactsOf } from '../session/approval-target';
  import { buttons, dialogs } from '../ui-messages';
  import ApprovalHeadline from './ApprovalHeadline.svelte';
  import Icon from './Icon.svelte';
  import WindowMark from './WindowMark.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let request: ApprovalRequest;
  /** How many requests of this window await the user's answer, this one included. */
  export let awaitingCount: number;
  /** When the request was first shown here, for the click guard. */
  export let openedAt: number;
  export let onDecide: (requestId: string, approved: boolean) => void;
  /** The line for the decision on this request that could not be sent, `null` when it did not fail. */
  export let decisionFailure: UiText | DisplayLine | null;

  const instance = instanceCount++;
  const headlineId = `approval-band-headline-${instance}`;
  const factsId = `approval-band-facts-${instance}`;
  const failureId = `approval-band-failure-${instance}`;
  const bodyId = `approval-band-body-${instance}`;

  $: facts = approvalFactsOf(request, true);
  $: hasBody = request.text !== null && request.text !== '';
  // The body comes last, as in the dialog, so a long one does not bury the rest.
  $: describedBy = [
    headlineId,
    factsId,
    ...(decisionFailure !== null ? [failureId] : []),
    ...(hasBody ? [bodyId] : []),
  ].join(' ');

  function decide(approved: boolean): void {
    if (!isWithinGuard(openedAt, Date.now())) {
      onDecide(request.request_id, approved);
    }
  }
</script>

<section class="approval-band" aria-labelledby={headlineId}>
  <div class="approval-band__row">
    <span class="approval-band__icon"><Icon name="shield-exclamation-point" size="md" /></span>
    <div class="approval-band__said">
      <!-- Read out when it comes, as nothing else tells a screen reader that it is there. -->
      <div role="alert">
        <p class="approval-band__headline" id={headlineId}>
          <ApprovalHeadline headline={facts.headline} />
        </p>
      </div>
      <p class="approval-band__facts" id={factsId}>
        {#if facts.to.kind === 'window'}
          <WindowMark mark={facts.to.window.mark} windowId={facts.to.window.id} size="header" />
          {#if facts.to.profile !== null}<span>{facts.to.profile}</span>{/if}
          {#if facts.to.status !== null}<span>{facts.to.status}</span>{/if}
        {/if}
        <span
          >{dialogs.approvalToolLabel} <code class="approval-band__tool">{facts.tool}</code></span
        >
        {#if awaitingCount > 1}<span>{dialogs.approvalQueuePosition(awaitingCount)}</span>{/if}
      </p>
    </div>
    <div class="approval-band__actions">
      <button
        type="button"
        class="btn btn-secondary"
        data-band-first
        aria-describedby={describedBy}
        on:click={() => decide(false)}
      >
        {buttons.deny}
      </button>
      <button
        type="button"
        class="btn {facts.isDestructive ? 'btn-danger' : 'btn-primary'}"
        aria-describedby={describedBy}
        on:click={() => decide(true)}
      >
        {buttons.approve}
      </button>
    </div>
  </div>
  {#if hasBody}
    <!-- A stop for Tab, so that a long one can be scrolled with the keys. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div
      class="approval-band__body"
      role="group"
      aria-label={facts.bodyHeading ?? dialogs.approvalTitle}
      tabindex="0"
    >
      {#if facts.bodyHeading !== null}
        <span class="approval-band__body-heading">{facts.bodyHeading}</span>
      {/if}
      <pre class="approval-band__text" id={bodyId}>{request.text}</pre>
    </div>
  {/if}
  {#if decisionFailure !== null}
    <p class="approval-band__failure" id={failureId} role="alert">
      <Icon name="circle-exclamation-point" size="sm" />
      {decisionFailure}
    </p>
  {/if}
</section>

<style>
  .approval-band {
    display: flex;
    flex: 0 0 auto;
    flex-direction: column;
    gap: var(--space-2);
    container-type: inline-size;
    min-width: 0;
    padding: var(--space-3) var(--space-4);
    border-bottom: var(--line-width) solid var(--lamp-weak-line);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
    font-size: var(--text-sm);
  }

  .approval-band p {
    margin: 0;
  }

  .approval-band__row {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    gap: var(--space-2);
    align-items: start;
  }

  .approval-band__icon {
    display: inline-flex;
    padding-top: 2px;
  }

  .approval-band__headline {
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .approval-band__facts {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--space-3);
    align-items: center;
    font-size: var(--text-xs);
    line-height: var(--leading-long);
    overflow-wrap: anywhere;
  }

  .approval-band__tool {
    font-family: var(--font-mono);
  }

  /* On the lamp every text takes the one color that is read on it; a name's chip has its own ground. */
  .approval-band__facts :global(.window-mark__id),
  .approval-band__headline :global(.approval-tool-name) {
    color: inherit;
  }

  .approval-band__headline :global(.approval-name) {
    color: var(--fg-default);
  }

  .approval-band__actions {
    display: flex;
    gap: var(--space-2);
  }

  .approval-band__body {
    max-height: 8em;
    overflow: auto;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
  }

  .approval-band__body:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .approval-band__body-heading {
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .approval-band__text {
    margin: 0;
    font-family: var(--font-mono);
    line-height: var(--leading);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .approval-band__failure {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    padding: var(--space-1) var(--space-2);
    border-left: 3px solid var(--danger);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
  }

  .approval-band__failure :global(.icon) {
    color: var(--danger);
  }

  @container (inline-size < 480px) {
    .approval-band__row {
      grid-template-columns: auto minmax(0, 1fr);
    }

    .approval-band__actions {
      grid-column: 2;
    }
  }

  @media (forced-colors: active) {
    .approval-band__failure {
      border-left-color: CanvasText;
    }
  }
</style>
