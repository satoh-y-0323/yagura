<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * Asks the user whether what an agent asked for may be done. Every request looks and works the
   * same in both places: a band over the terminal of the window that asks, and a card over the top
   * right of the work area for all that is not asked in a band. It never takes the focus, so a key
   * meant for a terminal answers nothing.
   *
   * One that waits for room is drawn hidden, so that it can tell when there is room again.
   */
  import { afterUpdate } from 'svelte';

  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { ApprovalRequest } from '../ipc/session-boundary';
  import { approvalFactsOf } from '../session/approval-target';
  import type { ApprovalParty } from '../session/approval-types';
  import type { ApprovalCardPlace, CardNeeds, CardWidths } from '../session/approval-card-place';
  import { buttons, dialogs } from '../ui-messages';
  import ApprovalHeadline from './ApprovalHeadline.svelte';
  import ApprovalPartyName from './ApprovalPartyName.svelte';
  import Icon from './Icon.svelte';
  import WindowMark from './WindowMark.svelte';
  import { createButtonGuard } from './answer-guard';
  import { entersAtDeny } from './approval-entry';
  import { reportsFit, type BandFit } from './band-fit';
  import { reportsNeeds } from './card-need';
  import { keepFocus } from './focus-keeper';
  import { tellsMoreBelow, type MoreBelow } from './more-below';

  keepFocus();

  export let request: ApprovalRequest;
  /** Where the card is drawn; `null` for a band, which stands in its window. */
  export let card: ApprovalCardPlace | null = null;
  /** Whether the requesting window is still in the window list. */
  export let isRequesterOpen: boolean = true;
  /** How many requests this one stands for: those that come up here in turn, itself included. */
  export let awaitingCount: number;
  /**
   * How many await an answer in all. It keeps the room for this count, so that what is counted
   * here does not change how high it is.
   */
  export let totalCount: number;
  /** How long until the request is denied by itself, `null` when the daemon did not say. */
  export let remainingMs: number | null;
  /** What the user sees here and where, for the guard of the buttons; see `ApprovalDisplay`. */
  export let seenAs: string | null;
  export let onDecide: (requestId: string, approved: boolean) => void;
  /** The line for the decision on this request that could not be sent, `null` when it did not fail. */
  export let decisionFailure: UiText | DisplayLine | null;
  /** Whether a modal dialog is open, which nothing outside it is read out through. */
  export let isBehindModal: boolean;
  /** Whether the user sees it; it is only measured while they do not. */
  export let isShown: boolean = true;
  /** Told whether a band fits its window, at once and whenever that changes. */
  export let onFit: ((requestId: string, fit: BandFit) => void) | null = null;
  /** The widths a card can have. */
  export let cardWidths: CardWidths | null = null;
  /** Told how high a card has to be at each of them, at once and whenever that changes. */
  export let onNeeds: ((requestId: string, needs: CardNeeds) => void) | null = null;

  const guard = createButtonGuard();
  // A row that has moved is another one to press: words above it may have come or gone.
  afterUpdate(guard.look);

  const instance = instanceCount++;
  const headlineId = `approval-headline-${instance}`;
  const factsId = `approval-facts-${instance}`;
  const failureId = `approval-failure-${instance}`;
  const bodyId = `approval-body-${instance}`;
  const noRoomId = `approval-no-room-${instance}`;

  let more: MoreBelow = 'none';
  let isWholeOpen = false;
  /** What was below before all that is sent was opened. */
  let moreBefore: MoreBelow = 'none';

  $: facts = approvalFactsOf(request, isRequesterOpen);
  let parties: readonly { heading: UiText; party: ApprovalParty }[];
  $: parties = [
    { heading: dialogs.approvalFrom, party: facts.from },
    { heading: dialogs.approvalTo, party: facts.to },
  ];
  $: hasBody = request.text !== null && request.text !== '';
  // A band is only shown where it has room for all it says.
  $: isAllShown = card === null || card.showsAll;
  // What is sent decides the answer more than who sends it, so it describes the buttons too; it
  // comes last, so that a long one does not bury the rest. The time left is no part of it, as a
  // screen reader would read each change of it.
  $: describedBy = [
    headlineId,
    factsId,
    ...(decisionFailure !== null ? [failureId] : []),
    ...(hasBody ? [bodyId] : []),
  ].join(' ');

  function decide(event: Event, approved: boolean): void {
    if (guard.accepts(event) && (isAllShown || !approved)) {
      onDecide(request.request_id, approved);
    }
  }

  function keepMore(): void {
    if (!isWholeOpen) {
      moreBefore = more;
    }
  }

  /** What was opened comes into view: it may lie below what the body shows. */
  function showWhole({ currentTarget }: { currentTarget: HTMLDetailsElement }): void {
    isWholeOpen = currentTarget.open;
    if (isWholeOpen) {
      currentTarget.lastElementChild?.scrollIntoView({ block: 'nearest' });
    }
  }

  /** A press leaves the keyboard where it is; only the body takes it, to be scrolled and selected. */
  function keepKeyboard(event: MouseEvent): void {
    if (!(event.target instanceof Element && event.target.closest('[data-approval-body]'))) {
      event.preventDefault();
    }
  }
</script>

<!-- The press is only kept from moving the focus; the buttons inside act. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  class="approval"
  class:approval--hidden={!isShown}
  class:approval--card={card !== null}
  class:approval--cramped={!isAllShown}
  style:top={card === null ? undefined : `${card.top}px`}
  style:width={card === null ? undefined : `${card.width}px`}
  style:max-height={card === null ? undefined : `${card.maxHeight}px`}
  data-approval={request.request_id}
  aria-labelledby={headlineId}
  use:reportsFit={onFit === null ? null : (fit) => onFit?.(request.request_id, fit)}
  use:reportsNeeds={cardWidths === null
    ? null
    : { widths: cardWidths, onNeeds: (needs) => onNeeds?.(request.request_id, needs) }}
  use:entersAtDeny
  on:mousedown={keepKeyboard}
  on:scroll={guard.look}
>
  <div class="approval__row">
    <span class="approval__icon"><Icon name="shield-exclamation-point" size="md" /></span>
    <div class="approval__said">
      <!-- Read out when it comes, as nothing else tells a screen reader that it is there; one that
           came behind a modal dialog, once that closes. -->
      <div role="alert">
        {#key isBehindModal}
          <p class="approval__headline" id={headlineId}>
            <ApprovalHeadline headline={facts.headline} />
          </p>
        {/key}
      </div>
      <p class="approval__facts" id={factsId}>
        {#each parties as { heading, party } (heading)}
          <span class="approval__party">
            <span>{heading}</span>
            {#if party.kind === 'window'}
              <WindowMark mark={party.window.mark} windowId={party.window.id} />
            {:else}
              <span><ApprovalPartyName party={party.label} windowName="plain" /></span>
            {/if}
            {#if party.profile !== null}<span>{party.profile}</span>{/if}
            {#if party.status !== null}<span>{party.status}</span>{/if}
          </span>
        {/each}
        <span>{dialogs.approvalToolLabel} <code class="approval__tool">{facts.tool}</code></span>
        {#if totalCount > 1}
          <span class="approval__count">
            <span class="approval__count-room" aria-hidden="true"
              >{dialogs.approvalQueuePosition(totalCount)}</span
            >
            {#if awaitingCount > 1}
              <span>{dialogs.approvalQueuePosition(awaitingCount)}</span>
            {/if}
          </span>
        {/if}
      </p>
    </div>
    <div class="approval__actions">
      <div class="approval__buttons" use:guard.watch={seenAs}>
        <button
          type="button"
          class="btn btn-secondary"
          data-approval-first={isShown ? '' : undefined}
          aria-describedby={describedBy}
          on:click={(event) => decide(event, false)}
        >
          {buttons.deny}
        </button>
        <button
          type="button"
          class="btn {facts.isDestructive ? 'btn-danger' : 'btn-primary'}"
          aria-disabled={isAllShown ? undefined : 'true'}
          aria-describedby={isAllShown ? describedBy : `${noRoomId} ${describedBy}`}
          on:click={(event) => decide(event, true)}
        >
          {buttons.approve}
        </button>
      </div>
      {#if remainingMs !== null}
        <p class="approval__time" role="timer">
          {dialogs.approvalTimeLeft(Math.ceil(remainingMs / 1000))}
        </p>
      {/if}
      {#if !isAllShown}
        <p class="approval__no-room" id={noRoomId} data-approval-no-room>
          {dialogs.approvalNoRoom}
        </p>
      {/if}
    </div>
  </div>
  {#if decisionFailure !== null}
    <p class="approval__failure" id={failureId} role="alert">
      <Icon name="circle-exclamation-point" size="sm" />
      {decisionFailure}
    </p>
  {/if}
  {#if hasBody}
    <div class="approval__sent">
      <!-- A stop for Tab, so that a long one can be scrolled with the keys. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div
        class="approval__body"
        data-approval-body
        data-approval-scrolls
        role="group"
        aria-label={facts.bodyHeading ?? dialogs.approvalTitle}
        tabindex="0"
        use:tellsMoreBelow={(next) => {
          more = next;
        }}
      >
        {#if request.passages === undefined}
          {#if facts.bodyHeading !== null}
            <span class="approval__body-heading">{facts.bodyHeading}</span>
          {/if}
          <pre class="approval__text" id={bodyId} data-approval-text>{request.text}</pre>
        {:else}
          <div data-approval-text>
            <div id={bodyId}>
              {#each request.passages as { kind, text } (kind)}
                {#if kind === 'mentions' && text === ''}
                  <p class="approval__body-heading approval__none">
                    {dialogs.approvalHandedToNone}
                  </p>
                {:else}
                  <div class="approval__passage">
                    <span class="approval__body-heading"
                      >{dialogs.approvalPassageHeadings[kind]}</span
                    >
                    <!-- The line beside it tells what would be sent or opened from the headings, which it could imitate. -->
                    <pre class="approval__text approval__text--quoted">{text}</pre>
                  </div>
                {/if}
              {/each}
            </div>
            <details class="approval__whole" on:toggle={showWhole}>
              <summary class="approval__whole-summary" on:click={keepMore}>
                <Icon name="chevron-right" size="sm" />
                {dialogs.approvalWhole}
              </summary>
              <pre
                class="approval__text approval__text--quoted approval__whole-text">{request.text}</pre>
            </details>
          </div>
        {/if}
      </div>
      <!-- Keeps its line at the end, so that nothing moves. A screen reader reads all of the text. -->
      <p
        class="approval__more"
        class:approval__more--end={more === 'end'}
        data-approval-more
        hidden={(isWholeOpen ? moreBefore : more) === 'none'}
        aria-hidden="true"
      >
        {dialogs.approvalMoreBelow}
      </p>
    </div>
  {/if}
</section>

<style>
  .approval {
    display: flex;
    flex: 0 0 auto;
    flex-direction: column;
    gap: var(--space-2);
    container-type: inline-size;
    min-width: 0;
    padding: var(--space-3) var(--space-4);
    /* Heavier than any divider: what the terminal draws under it must not pass for a part of it. */
    border-bottom: var(--line-width-strong) solid var(--on-lamp-weak);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
    font-size: var(--text-sm);
    line-height: var(--leading);
  }

  /* As wide as when it is shown, so that it measures the same, but it takes no room. */
  .approval--hidden {
    position: absolute;
    inset-inline: 0;
    visibility: hidden;
  }

  /* A layer over the work area, lit as a band is, and told from what is under it by its shadow. */
  .approval--card {
    position: absolute;
    right: var(--space-4);
    left: auto;
    z-index: var(--z-popover);
    box-sizing: border-box;
    border: var(--line-width) solid var(--lamp-weak-line);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-overlay);
  }

  .approval p {
    margin: 0;
  }

  .approval__row {
    display: grid;
    flex: 0 0 auto;
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--space-2);
    align-items: start;
  }

  .approval__icon {
    display: inline-flex;
    padding-top: 2px;
  }

  .approval__headline {
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .approval__facts {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--space-3);
    align-items: center;
    font-size: var(--text-xs);
    line-height: var(--leading-long);
    overflow-wrap: anywhere;
  }

  .approval__party {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 0 var(--space-2);
    align-items: center;
    min-width: 0;
  }

  .approval__tool {
    font-family: var(--font-mono);
  }

  .approval__count {
    display: inline-grid;
  }

  .approval__count > span {
    grid-area: 1 / 1;
  }

  .approval__count-room {
    visibility: hidden;
  }

  /* On the lamp every text takes the one color that is read on it; a name's chip has its own ground. */
  .approval__facts :global(.window-mark__id),
  .approval__headline :global(.approval-tool-name) {
    color: inherit;
  }

  .approval__headline :global(.approval-name) {
    color: var(--fg-default);
  }

  .approval__actions {
    display: flex;
    flex-flow: row wrap;
    grid-column: 2;
    gap: var(--space-1) var(--space-3);
    align-items: center;
  }

  .approval__buttons {
    display: flex;
    gap: var(--space-2);
  }

  .approval__time {
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }

  .approval__sent {
    display: flex;
    flex: 0 1 auto;
    flex-direction: column;
    min-height: 0;
  }

  .approval__body {
    flex: 0 1 auto;
    min-height: 0;
    /* More of the text in a high window: in a lower one, a card has its room below the band. */
    max-height: clamp(8em, calc(var(--window-height, 100vh) - 35em), 14.5em);
    overflow: auto;
    /* So that no line breaks anew, which could make it higher, when opening something needs the bar. */
    scrollbar-gutter: stable;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
  }

  .approval__body:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .approval__body-heading {
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .approval__text {
    margin: 0;
    font-family: var(--font-mono);
    line-height: var(--leading);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .approval__text--quoted {
    padding-left: var(--space-2);
    border-left: var(--line-width-strong) solid var(--line-strong);
  }

  .approval__passage {
    display: grid;
    gap: 0 var(--space-3);
    padding-bottom: var(--space-2);
  }

  .approval .approval__none {
    margin-bottom: var(--space-2);
  }

  .approval__whole {
    position: relative;
  }

  /*
   * It lies under the rest without making anything higher: a band that grew could lose its room
   * and be drawn anew as a card, on which this is closed.
   */
  .approval__whole-text {
    position: absolute;
    inset-inline: 0;
    padding-bottom: var(--space-2);
  }

  .approval__whole-summary {
    display: inline-flex;
    gap: var(--space-1);
    align-items: center;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    cursor: pointer;
    list-style: none;
  }

  .approval__whole-summary::-webkit-details-marker {
    display: none;
  }

  .approval__whole-summary:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
    border-radius: var(--radius-sm);
  }

  .approval__whole[open] :global(.icon) {
    rotate: 90deg;
  }

  .approval__more {
    flex: 0 0 auto;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    text-align: center;
  }

  .approval__more--end {
    visibility: hidden;
  }

  .approval__failure {
    display: flex;
    flex: 0 0 auto;
    gap: var(--space-2);
    align-items: center;
    padding: var(--space-1) var(--space-2);
    border-left: 3px solid var(--danger);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
  }

  .approval__failure :global(.icon) {
    color: var(--danger);
  }

  /* A card keeps its words above its buttons, for which a wide one has more room than beside them. */
  @container (inline-size >= 480px) {
    /* The headings stand in a column of their own, so that more of the text is in view. */
    .approval__passage {
      grid-template-columns: 12ch minmax(0, 1fr);
      align-items: baseline;
    }

    .approval:not(.approval--card) .approval__row {
      grid-template-columns: auto minmax(0, 1fr) auto;
    }

    .approval:not(.approval--card) .approval__actions {
      flex-flow: column;
      grid-column: 3;
      gap: var(--space-1);
      align-items: flex-end;
    }

    /* As wide with one digit as with two, so that nothing beside it moves as it counts. */
    .approval:not(.approval--card) .approval__time {
      min-width: 28ch;
      text-align: end;
    }
  }

  .approval--card .approval__body {
    max-height: none;
  }

  /* With too little room for what has to be read, all of it scrolls, from the buttons down. */
  .approval--cramped {
    overflow: auto;
  }

  .approval--cramped .approval__actions {
    grid-row: 1;
  }

  .approval--cramped .approval__said {
    grid-column: 2;
    grid-row: 2;
  }

  .approval--cramped .approval__sent,
  .approval--cramped .approval__body {
    flex-shrink: 0;
  }

  .approval__no-room {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  @media (forced-colors: active) {
    .approval--card {
      border-color: CanvasText;
    }

    .approval__failure {
      border-left-color: CanvasText;
    }
  }
</style>
