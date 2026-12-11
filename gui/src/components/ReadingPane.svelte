<script lang="ts">
  /**
   * The Board's reading pane: one task's full report or instruction, read from
   * its attachment part by part. It owns no IPC: `onRead` reads and `onCopy`
   * writes the clipboard. It is a side pane beside the waves and a non-modal
   * dialog over them (`isOverlaid`).
   *
   * The text an agent wrote is drawn as text only, in the prepared form; what
   * is copied is the text as sent.
   */
  import { onDestroy, onMount, tick } from 'svelte';

  import type { UiText } from '../display/ui-text';
  import type { AttachmentPart, PlanTaskInfo } from '../ipc/plan-boundary';
  import {
    clampStoredWidth,
    createStoredWidth,
    stepStoredWidth,
    storedWidthRange,
  } from '../layout/stored-width';
  import {
    READING_PANE_WIDTH,
    newerSource,
    openReading,
    pendingRead,
    readBytes,
    receiveFailure,
    receivePart,
    requestMore,
    wholeText,
    type Reading,
    type ReadingKind,
    type ReadingSource,
  } from '../plans/reading-pane-model';
  import { buttons, describeRecordedTime, plans } from '../ui-messages';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import { keepFocus } from './focus-keeper';
  import { pointerDrag, type PointerDragOptions } from './pointer-drag';

  keepFocus();

  export let task: PlanTaskInfo;
  export let kind: ReadingKind;
  /** The text the pane was opened on; a newer one is offered, never swapped in. */
  export let source: ReadingSource;
  export let isOverlaid: boolean;
  /** The width the waves and the pane share, `null` until measured. */
  export let workWidth: number | null;
  export let onRead: (attachmentId: string, offset: number) => Promise<AttachmentPart>;
  export let onCopy: (text: string) => Promise<void>;
  export let onClose: () => void;
  /** Told whether the text shown can no longer be read, for the card's button. */
  export let onGoneChange: (isGone: boolean) => void;

  const HEADING_ID = 'reading-pane-heading';
  const COUNT_ID = 'reading-pane-count';
  /** How long the copy feedback stays. */
  const COPY_FEEDBACK_MS = 2000;
  /** A live region is filled after it exists, so assistive technology sees the change. */
  const ANNOUNCE_DELAY_MS = 100;

  const widthStorage = createStoredWidth(READING_PANE_WIDTH);
  let storedWidth = widthStorage.load();
  let isResizing = false;

  let serial = 0;
  let reading: Reading = openReading(task, kind, source, serial);

  let paneElement: HTMLElement | undefined;
  let headingElement: HTMLElement | undefined;
  let textElement: HTMLElement | undefined;

  let copyState: 'idle' | 'copied' | 'failed' = 'idle';
  let copyTimer: ReturnType<typeof setTimeout> | undefined;
  let announcement: UiText | null = null;
  let announceTimer: ReturnType<typeof setTimeout> | undefined;

  $: newer = newerSource(reading, task);
  $: text = wholeText(reading);
  $: note = reading.source.kind === 'attachment' ? reading.source.note : null;
  $: widthRange = storedWidthRange(READING_PANE_WIDTH, workWidth ?? undefined);
  $: shownWidth = isOverlaid
    ? storedWidth
    : clampStoredWidth(READING_PANE_WIDTH, storedWidth, workWidth ?? undefined);
  $: onGoneChange(reading.phase === 'gone');

  $: isReport = kind === 'report';
  $: goneTitle = isReport ? plans.reportGoneTitle : plans.instructionGoneTitle;
  $: failedTitle = isReport ? plans.reportReadFailed : plans.instructionReadFailed;
  $: reportedAt = reading.report === null ? null : describeRecordedTime(reading.report.reported_at);
  $: copyLabel = isReport ? plans.copyReportButton : plans.copyInstructionButton;

  $: announcePhase(reading.phase);

  function announcePhase(phase: Reading['phase']): void {
    if (phase === 'loading') {
      announce(isReport ? plans.readingReport : plans.readingInstruction);
    } else if (phase === 'gone') {
      announce(goneTitle);
    } else if (phase === 'failed') {
      announce(failedTitle);
    }
  }

  function announce(message: UiText): void {
    clearTimeout(announceTimer);
    // Emptied first, so a message said again is a change and is read.
    announcement = null;
    announceTimer = setTimeout(() => {
      announcement = message;
    }, ANNOUNCE_DELAY_MS);
  }

  function start(next: ReadingSource): void {
    serial += 1;
    reading = openReading(task, kind, next, serial);
    void read();
  }

  async function read(): Promise<void> {
    const wanted = pendingRead(reading);
    if (wanted === null) {
      return;
    }
    const asked = reading.serial;
    const isMore = reading.phase === 'ready';
    try {
      reading = receivePart(reading, asked, await onRead(wanted.attachmentId, wanted.offset));
    } catch (error) {
      console.error('failed to read an attachment:', error);
      reading = receiveFailure(reading, asked, error);
      return;
    }
    if (isMore && asked === reading.serial) {
      await showLastPart();
    }
  }

  // Keyboard and screen-reader users go on from where the new part starts, unless they left.
  async function showLastPart(): Promise<void> {
    await tick();
    const active = document.activeElement;
    if (active !== null && active !== document.body && paneElement?.contains(active) !== true) {
      return;
    }
    const last = textElement?.lastElementChild;
    if (last instanceof HTMLElement) {
      last.focus({ preventScroll: true });
      last.scrollIntoView({ block: 'start' });
    }
  }

  function loadMore(): void {
    const next = requestMore(reading);
    if (next !== reading) {
      reading = next;
      void read();
    }
  }

  async function showNewer(): Promise<void> {
    if (newer === null) {
      return;
    }
    await restart(newer);
    // Said after the update, which would otherwise replace it with the loading message.
    announce(isReport ? plans.showingNewerReport : plans.showingNewerInstruction);
  }

  // The button that asked is gone with the old text, so focus goes to the heading.
  async function restart(next: ReadingSource): Promise<void> {
    start(next);
    await tick();
    headingElement?.focus();
  }

  async function copy(): Promise<void> {
    if (text === null) {
      return;
    }
    clearTimeout(copyTimer);
    copyState = 'idle';
    try {
      await onCopy(text);
      copyState = 'copied';
    } catch (error) {
      console.error('failed to copy to the clipboard:', error);
      copyState = 'failed';
    }
    copyTimer = setTimeout(() => {
      copyState = 'idle';
    }, COPY_FEEDBACK_MS);
  }

  // The handle is on the pane's left edge, so moving left widens it.
  const widthDrag: PointerDragOptions<number> = {
    start: () => {
      isResizing = true;
      return shownWidth;
    },
    move: (startWidth, { dx }) => {
      storedWidth = clampStoredWidth(READING_PANE_WIDTH, startWidth - dx, workWidth ?? undefined);
    },
    end: () => {
      isResizing = false;
      widthStorage.save(storedWidth);
    },
  };

  function handleHandleKeydown(event: KeyboardEvent): void {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') {
      return;
    }
    event.preventDefault();
    storedWidth = stepStoredWidth(
      READING_PANE_WIDTH,
      shownWidth,
      event.key === 'ArrowLeft' ? 'wider' : 'narrower',
      workWidth ?? undefined
    );
    widthStorage.save(storedWidth);
  }

  onMount(() => {
    headingElement?.focus();
    void read();
  });

  onDestroy(() => {
    clearTimeout(copyTimer);
    clearTimeout(announceTimer);
    // A reply arriving after this belongs to no reading.
    serial += 1;
  });
</script>

<aside
  bind:this={paneElement}
  id="reading-pane"
  class="reader"
  class:reader--overlaid={isOverlaid}
  role={isOverlaid ? 'dialog' : undefined}
  tabindex="-1"
  aria-labelledby={HEADING_ID}
  data-focus-scope="reading"
  style:--reader-width="{shownWidth}px"
>
  {#if !isOverlaid}
    <!-- A focusable separator is a widget (WAI-ARIA window splitter); the check reads the role as static. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex a11y_no_noninteractive_element_interactions -->
    <div
      class="reader__handle"
      class:reader__handle--active={isResizing}
      role="separator"
      aria-orientation="vertical"
      aria-label={plans.readerWidth}
      aria-valuenow={shownWidth}
      aria-valuemin={widthRange.min}
      aria-valuemax={Number.isFinite(widthRange.max) ? widthRange.max : undefined}
      tabindex="0"
      use:pointerDrag={widthDrag}
      on:keydown={handleHandleKeydown}
    ></div>
  {/if}

  <div class="reader__head">
    <div class="reader__titles">
      <h3
        bind:this={headingElement}
        id={HEADING_ID}
        class="reader__heading"
        tabindex="-1"
        data-focus-heading
        data-focus-home
      >
        <Icon name={isReport ? 'file-text' : 'scroll-text'} size="sm" />
        <span>{isReport ? plans.readerReportHeading : plans.readerInstructionHeading}</span>
      </h3>
      <div class="reader__meta">
        {#if reading.report !== null}
          <span class="reader__outcome" data-outcome={reading.report.outcome}>
            <Icon
              name={reading.report.outcome === 'succeeded' ? 'circle-check' : 'circle-x'}
              size="sm"
            />
            <span
              >{reading.report.outcome === 'succeeded'
                ? plans.reportSucceeded
                : plans.reportFailed}</span
            >
          </span>
        {/if}
        <span class="reader__task">{task.title}</span>
        {#if reportedAt !== null}
          <span>{reportedAt}</span>
        {/if}
      </div>
    </div>
    <div class="reader__actions">
      {#if reading.phase === 'ready'}
        <span class="reader__copy">
          <IconButton
            class="reader__icon reader__icon--{copyState}"
            label={copyLabel}
            disabledReason={text === null ? plans.copyNeedsAll : undefined}
            on:click={copy}
          >
            <Icon
              name={copyState === 'copied'
                ? 'check'
                : copyState === 'failed'
                  ? 'triangle-exclamation-point'
                  : 'copy'}
            />
          </IconButton>
          <span class="reader__bubble" role="status"
            >{#if copyState === 'copied'}{plans.copiedBubble}{:else if copyState === 'failed'}{plans.copyFailedBubble}{/if}</span
          >
        </span>
      {/if}
      <IconButton class="reader__icon" label={buttons.close} on:click={onClose}>
        <Icon name="x" />
      </IconButton>
    </div>
  </div>

  <p class="reader__announcer" role="status">
    {#if announcement !== null}{announcement}{/if}
  </p>

  {#snippet content()}
    {#if reading.phase === 'loading'}
      <pre class="reader__text" aria-busy="true" inert aria-hidden="true"></pre>
    {:else if reading.phase === 'gone'}
      <div class="reader__state" data-kind="gone">
        <Icon name="file-x" size="xl" />
        <p class="reader__state-title">{goneTitle}</p>
        <p class="reader__state-detail">
          {isReport ? plans.reportGoneDetail : plans.instructionGoneDetail}
        </p>
      </div>
    {:else if reading.phase === 'failed'}
      <div class="reader__state" data-kind="error">
        <Icon name="triangle-exclamation-point" size="xl" />
        <p class="reader__state-title">{failedTitle}</p>
        <p class="reader__state-detail">{plans.readFailedDetail}</p>
        <button
          type="button"
          class="btn btn-secondary"
          on:click={() => void restart(reading.source)}>{buttons.retry}</button
        >
      </div>
    {:else}
      <!-- Parts take focus from code only (-1); the check reads the expression as possibly 0. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <pre
        class="reader__text"
        bind:this={textElement}>{#each reading.parts as part, index (index)}<span
            class="reader__chunk"
            tabindex={index > 0 ? -1 : undefined}>{part.shown}</span
          >{/each}</pre>
    {/if}
  {/snippet}

  <div class="reader__body">
    <!-- A note scrolls with its attachment, and stays up while that is not shown. -->
    {#if reading.phase === 'ready' || note !== null}
      <!-- A scrolling region must be reachable by keyboard. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div
        class="reader__scroller"
        tabindex="0"
        role="region"
        aria-label={isReport ? plans.readerReportRegion : plans.readerInstructionRegion}
      >
        {#if note !== null}
          <pre class="reader__text">{note.shown}</pre>
          <hr class="reader__divider" />
        {/if}
        {@render content()}
      </div>
    {:else}
      {@render content()}
    {/if}
  </div>

  {#if newer !== null}
    <div class="reader__newer">
      <Icon name="info" />
      <span class="reader__newer-text">{isReport ? plans.newerReport : plans.newerInstruction}</span
      >
      <button type="button" class="btn btn-secondary" on:click={showNewer}
        >{isReport ? plans.showNewerReport : plans.showNewerInstruction}</button
      >
    </div>
  {/if}

  {#if reading.phase === 'ready'}
    <div class="reader__foot">
      <progress
        class="reader__progress"
        max={reading.totalBytes}
        value={readBytes(reading)}
        aria-labelledby={COUNT_ID}
      ></progress>
      <div class="reader__foot-row">
        {#if reading.nextOffset === null}
          <span class="reader__end">
            <Icon name="circle-check" size="sm" />
            <span>{isReport ? plans.reportEnd : plans.instructionEnd}</span>
          </span>
          <span id={COUNT_ID} class="reader__count">{plans.textSize(reading.totalBytes)}</span>
        {:else}
          <span id={COUNT_ID} class="reader__count"
            >{plans.readerProgress(
              plans.textSize(readBytes(reading)),
              plans.textSize(reading.totalBytes)
            )}</span
          >
          <button
            type="button"
            class="btn btn-secondary reader__more"
            aria-disabled={reading.isLoadingMore ? 'true' : undefined}
            on:click={loadMore}
          >
            {#if reading.isLoadingMore}
              <span class="reader__spinner" aria-hidden="true"></span>
              {plans.loadingMoreButton}
            {:else}
              <Icon name="chevron-down" size="sm" />
              {plans.loadMoreButton}
            {/if}
          </button>
        {/if}
      </div>
    </div>
  {/if}
</aside>

<style>
  .reader {
    flex: 0 0 var(--reader-width);
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-raised);
    font-size: var(--text-sm);
    /* Entry only: leaving is immediate, as not every engine can transition `display`. */
    transition: opacity var(--dur-base) var(--ease-out);
  }

  @starting-style {
    .reader {
      opacity: 0;
    }
  }

  /* Over the waves, never over the plan list. */
  .reader--overlaid {
    position: absolute;
    top: 0;
    bottom: 0;
    right: 0;
    width: min(var(--reader-width), 100%);
    z-index: 5;
    box-shadow: var(--shadow-popover);
  }

  @media (prefers-reduced-motion: no-preference) {
    .reader--overlaid {
      transition:
        opacity var(--dur-base) var(--ease-out),
        translate 220ms var(--ease-out);
    }

    @starting-style {
      .reader--overlaid {
        translate: 24px 0;
      }
    }
  }

  .reader__handle {
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(-1 * var(--space-2) - 2px);
    z-index: 1;
    width: 12px;
    cursor: ew-resize;
    touch-action: pan-y;
  }

  .reader__handle:hover,
  .reader__handle--active {
    background-image: linear-gradient(var(--accent), var(--accent));
    background-repeat: no-repeat;
    background-position: center;
    background-size: var(--line-width-strong) 100%;
  }

  .reader__handle:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: -2px;
  }

  .reader__head {
    flex: 0 0 auto;
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
    border-bottom: var(--line-width) solid var(--line);
  }

  .reader__titles {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .reader__heading {
    margin: 0;
    display: flex;
    align-items: center;
    gap: var(--space-1_5);
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    border-radius: var(--radius-xs);
  }

  .reader__heading:focus-visible,
  .reader__scroller:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: -2px;
  }

  .reader__meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-0_5) var(--space-2);
    min-width: 0;
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  /* The title wraps rather than truncates: the pane is where the whole of it is read. */
  .reader__task {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .reader__outcome {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  .reader__outcome[data-outcome='succeeded'] :global(.icon) {
    color: var(--fg-success);
  }

  .reader__outcome[data-outcome='failed'] :global(.icon) {
    color: var(--danger);
  }

  .reader__actions {
    flex: 0 0 auto;
    display: flex;
    gap: var(--space-0_5);
  }

  :global(.reader__icon) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: var(--icon-button-size);
    min-height: var(--icon-button-size);
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-muted);
    cursor: pointer;
  }

  :global(.reader__icon--copied) {
    color: var(--fg-success);
  }

  :global(.reader__icon--failed) {
    color: var(--danger);
  }

  .reader__copy {
    position: relative;
    display: inline-flex;
  }

  /* One bubble that is both the visible feedback and the live region. */
  .reader__bubble {
    position: absolute;
    top: calc(100% + 4px);
    right: 0;
    z-index: 6;
    white-space: nowrap;
    padding: var(--space-0_5) var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-raised);
    box-shadow: var(--shadow-popover);
    font-size: var(--text-xs);
    color: var(--fg-default);
    pointer-events: none;
    opacity: 0;
    transition: opacity var(--dur-base) var(--ease-out);
  }

  .reader__bubble:not(:empty) {
    opacity: 1;
  }

  .reader__announcer {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .reader__body {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  /* Shadows rather than fades: the text stays legible to the edge. */
  .reader__scroller {
    flex: 1 1 auto;
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
    background:
      linear-gradient(var(--bg-raised) 30%, transparent) top / 100% 2.5rem no-repeat local,
      linear-gradient(transparent, var(--bg-raised) 70%) bottom / 100% 2.5rem no-repeat local,
      radial-gradient(farthest-side at 50% 0, var(--bg-pressed), transparent) top / 100% 12px
        no-repeat,
      radial-gradient(farthest-side at 50% 100%, var(--bg-pressed), transparent) bottom / 100% 12px
        no-repeat;
  }

  @media (prefers-reduced-motion: no-preference) {
    .reader__scroller {
      scroll-behavior: smooth;
    }
  }

  /* AI-written text, wrapped: no sideways scrolling, at the cost of table alignment. */
  .reader__text {
    margin: 0;
    padding: var(--space-3);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    line-height: 1.6;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    tab-size: 4;
    color: var(--fg-default);
  }

  /* Solid and stronger than the dashed lines between the parts of one attachment. */
  .reader__divider {
    margin: 0 var(--space-3);
    border: 0;
    border-top: var(--line-width-strong) solid var(--line);
  }

  .reader__chunk {
    display: block;
    border-radius: var(--radius-xs);
  }

  .reader__chunk:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: -2px;
  }

  /* Parts past the first are laid out only near the view. */
  .reader__chunk + .reader__chunk {
    margin-top: var(--space-1);
    padding-top: var(--space-1);
    border-top: 1px dashed var(--line);
    content-visibility: auto;
    contain-intrinsic-size: auto none auto 400px;
  }

  /* Loading: the bars come from a mask on the real element. */
  .reader__text[aria-busy='true'] {
    --lines: 9;
    --bar: 0.75em;
    --pad: calc((1lh - var(--bar)) / 2);
    min-height: calc(var(--lines) * 1lh + 2 * var(--space-3));
    max-height: calc(var(--lines) * 1lh + 2 * var(--space-3));
    overflow: hidden;
    user-select: none;
    /* Tokens only: color-mix() is avoided for webview support. */
    background-color: var(--bg-selected);
    background-clip: content-box;
    mask-image:
      repeating-linear-gradient(
        to bottom,
        transparent 0 var(--pad),
        var(--fg-default) var(--pad) calc(1lh - var(--pad)),
        transparent calc(1lh - var(--pad)) 1lh
      ),
      linear-gradient(to right, var(--fg-default) 0 88%, transparent 88%);
    mask-composite: intersect;
    mask-clip: content-box;
    mask-origin: content-box;
  }

  @media (prefers-reduced-motion: no-preference) {
    .reader__text[aria-busy='true'] {
      background-image: linear-gradient(
        110deg,
        transparent 35%,
        var(--bg-raised) 50%,
        transparent 65%
      );
      background-size: 200% 100%;
      background-attachment: fixed;
      animation: reader-shimmer 1.2s linear infinite;
    }
  }

  @keyframes reader-shimmer {
    from {
      background-position: 150% 0;
    }

    to {
      background-position: -50% 0;
    }
  }

  /* At the foot, so nothing moves above the line being read. */
  .reader__newer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-2);
    min-height: 36px;
    padding: var(--space-1) var(--space-2);
    border-top: var(--line-width) solid var(--line);
    border-left: 3px solid var(--accent);
    background-color: var(--bg-mark);
  }

  .reader__newer > :global(.icon) {
    color: var(--accent);
  }

  .reader__newer-text {
    flex: 1 1 12em;
    min-width: 0;
  }

  .reader__foot {
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-1_5);
    padding: var(--space-2) var(--space-3);
    border-top: var(--line-width) solid var(--line);
  }

  .reader__progress {
    appearance: none;
    display: block;
    width: 100%;
    height: 3px;
    overflow: clip;
    border: 0 solid;
    border-radius: 2px;
    background: var(--line);
  }

  .reader__progress::-webkit-progress-bar {
    background: transparent;
  }

  .reader__progress::-webkit-progress-value {
    background: var(--accent);
    border-radius: 2px;
  }

  .reader__progress::-moz-progress-bar {
    background: var(--accent);
    border-radius: 2px;
  }

  .reader__foot-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-height: var(--button-height);
  }

  .reader__count {
    font-size: var(--text-xs);
    color: var(--fg-muted);
    font-variant-numeric: tabular-nums;
  }

  .reader__end {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .reader__end > :global(.icon) {
    color: var(--fg-success);
  }

  .reader__more {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  /* The button's own label says what it means; the ring only shows it is working. */
  .reader__spinner {
    flex: 0 0 auto;
    width: var(--icon-sm);
    height: var(--icon-sm);
    border-radius: 50%;
    background: conic-gradient(from 90deg, currentcolor 0 150deg, transparent 0 360deg) var(--line);
    mask-image: radial-gradient(
      farthest-side,
      transparent calc(100% - 2px),
      var(--fg-default) calc(100% - 2px)
    );
    animation: reader-spin 1.2s linear infinite;
  }

  @media (prefers-reduced-motion: reduce) {
    .reader__spinner {
      animation-duration: 6s;
    }
  }

  @keyframes reader-spin {
    to {
      rotate: 1turn;
    }
  }

  .reader__state {
    flex: 1 1 auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    padding: var(--space-6) var(--space-4);
    text-align: center;
  }

  .reader__state > :global(.icon) {
    color: var(--fg-faint);
  }

  .reader__state[data-kind='error'] > :global(.icon) {
    color: var(--fg-warning);
  }

  .reader__state-title {
    margin: 0;
    font-weight: var(--weight-semibold);
    text-wrap: balance;
  }

  .reader__state-detail {
    margin: 0;
    max-width: 32ch;
    font-size: var(--text-xs);
    color: var(--fg-muted);
    text-wrap: pretty;
  }

  @media (forced-colors: active) {
    .reader__progress {
      forced-color-adjust: none;
      background: Canvas;
      outline: 1px solid CanvasText;
    }

    .reader__progress::-webkit-progress-value {
      background: Highlight;
    }

    .reader__progress::-moz-progress-bar {
      background: Highlight;
    }

    .reader__text[aria-busy='true'] {
      forced-color-adjust: none;
      background-color: GrayText;
    }

    .reader__spinner {
      forced-color-adjust: none;
      background: conic-gradient(from 90deg, CanvasText 0 150deg, transparent 0 360deg) Canvas;
    }

    .reader__newer {
      border-left-color: Highlight;
    }
  }
</style>
