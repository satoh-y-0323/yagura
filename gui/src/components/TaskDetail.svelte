<script lang="ts">
  /**
   * The details of one task, in the Board's pane (`BoardPane.svelte`): what it starts after,
   * what it runs with and the fields to change that, the files it writes, its instruction and
   * its report. The unapplied edits belong to the shell and every change goes back out.
   */
  import { onMount } from 'svelte';

  import type { UiText } from '../display/ui-text';
  import {
    assignmentLine,
    assignmentSourceKey,
    taskOpenRefusal,
    type EditorFields,
  } from '../plans/plan-board-model';
  import type { ReadingKind } from '../plans/reading-pane-model';
  import {
    reportFace,
    taskStateFace,
    waitsForYou,
    type StagedTask,
    type TaskDependency,
  } from '../plans/task-stages';
  import { describeGoToWindow, plans } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import LaunchProfileFields from './LaunchProfileFields.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let entry: StagedTask;
  export let dependencies: readonly TaskDependency[];
  /** The id its heading carries, which the pane around it is named by. */
  export let headingId: string;
  /** The text the pane showed until now, whose button takes focus; `null` for the heading. */
  export let returnedFrom: ReadingKind | null;
  /** What the editor shows: the unapplied edit, else what the task runs with. */
  export let fields: EditorFields;
  export let isUnapplied: boolean;
  /** Whether its instruction is not the one the user has seen. */
  export let isInstructionChanged: boolean;
  export let profileOptions: ProfileOption[];
  export let onEdit: (fields: EditorFields) => void;
  export let onApply: () => void;
  export let onReset: () => void;
  export let onDiscard: () => void;
  export let onGoToWindow: (windowId: string) => void;
  export let onReadText: (kind: ReadingKind) => void;
  export let onClose: () => void;

  const INSTRUCTION_NOTE_ID = 'task-detail-instruction-note';

  let headingElement: HTMLElement | undefined;
  let bodyElement: HTMLElement | undefined;

  $: task = entry.task;
  $: face = taskStateFace(entry.state);
  $: window = entry.window;
  $: report = task.report;
  $: assignment = assignmentLine(task.resolved.assignment);
  $: source = sourceLabel(assignmentSourceKey(task.resolved.source));
  $: refusal = taskOpenRefusal(task, profileOptions);

  function isPlansKey(key: string): key is keyof typeof plans {
    return Object.prototype.hasOwnProperty.call(plans, key);
  }

  // `plans` also holds functions, so what a key names is not always a text.
  function sourceLabel(key: string): UiText | null {
    const value = isPlansKey(key) ? plans[key] : null;
    return typeof value === 'string' ? value : null;
  }

  onMount(() => {
    const opener =
      returnedFrom === null
        ? null
        : bodyElement?.querySelector<HTMLElement>(`[data-focus-part="${returnedFrom}"]`);
    (opener ?? headingElement)?.focus();
  });
</script>

<div class="task-detail">
  <div class="task-detail__head">
    <h2
      bind:this={headingElement}
      id={headingId}
      class="task-detail__title"
      tabindex="-1"
      data-focus-heading
      data-focus-home
    >
      {task.title}
    </h2>
    <IconButton class="task-detail__close" label={plans.closeDetails} on:click={onClose}>
      <Icon name="x" />
    </IconButton>
  </div>

  <!-- A scrolling region must be reachable by keyboard. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div
    bind:this={bodyElement}
    class="task-detail__body"
    tabindex="0"
    role="region"
    aria-label={plans.taskPaneRegion}
  >
    {#if face !== null || window.kind === 'live'}
      <div class="task-detail__state">
        {#if face !== null}
          <span class="task-detail__face" data-lit={waitsForYou(entry) ? 'true' : undefined}>
            <Icon name={face.icon} size="sm" />
            <span>{face.text}</span>
          </span>
        {/if}
        {#if window.kind === 'live'}
          {@const windowId = window.windowId}
          <button
            type="button"
            class="btn btn-secondary task-detail__window"
            data-focus-part="window"
            on:click={() => onGoToWindow(windowId)}>{describeGoToWindow(window.displayName)}</button
          >
        {/if}
      </div>
    {/if}

    {#if report !== null}
      <section class="task-detail__part">
        <h3 class="task-detail__term">{plans.detailReport}</h3>
        <p class="task-detail__face">
          <Icon name={reportFace(report.outcome).icon} size="sm" />
          <span>{reportFace(report.outcome).text}</span>
        </p>
        <p class="task-detail__summary">{report.summary}</p>
        {#if report.attachment_id !== null}
          <button
            type="button"
            class="btn btn-secondary task-detail__read"
            data-focus-part="report"
            on:click={() => onReadText('report')}
          >
            <Icon name="file-text" size="sm" />
            <span>{plans.openReportButton}</span>
          </button>
        {/if}
      </section>
    {/if}

    <section class="task-detail__part">
      <h3 class="task-detail__term">{plans.detailStartsAfter}</h3>
      {#if dependencies.length === 0}
        <p class="task-detail__text">{plans.detailStartsAfterNone}</p>
      {:else}
        <ul class="task-detail__list">
          {#each dependencies as { task: before, isDone } (before.task_id)}
            <li>
              <span>{before.title}</span>
              {#if isDone}
                <span class="task-detail__done">
                  <Icon name="check" size="sm" />
                  <span>{plans.stageDone}</span>
                </span>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </section>

    {#if task.role !== null}
      <section class="task-detail__part">
        <h3 class="task-detail__term">{plans.detailRole}</h3>
        <p class="task-detail__text">{task.role}</p>
      </section>
    {/if}

    <section class="task-detail__part">
      <h3 class="task-detail__term">{plans.detailAssignment}</h3>
      <p class="task-detail__text">
        {#if assignment !== null}<span>{assignment}</span>{/if}
        {#if source !== null}<span class="task-detail__source">{source}</span>{/if}
      </p>
      {#if refusal !== null}
        <p class="task-detail__text">{refusal}</p>
      {/if}
      <div class="task-detail__editor">
        <LaunchProfileFields
          {profileOptions}
          profileValue={fields.profile}
          onProfileChange={(value: string) => onEdit({ ...fields, profile: value })}
          modelValue={fields.model}
          onModelChange={(value: string) => onEdit({ ...fields, model: value })}
          effortValue={fields.effort}
          onEffortChange={(value: string) => onEdit({ ...fields, effort: value })}
          customOptionLabel={plans.sourceUnassigned}
        />
        <div class="task-detail__actions">
          <IconButton
            class="btn btn-secondary"
            label={plans.applyAssignmentButton}
            isLabelShown
            data-focus-part="assign"
            disabledReason={fields.profile === '' ? plans.applyNeedsProfile : undefined}
            on:click={onApply}>{plans.applyAssignmentButton}</IconButton
          >
          <IconButton
            class="btn btn-secondary"
            label={plans.discardAssignmentButton}
            isLabelShown
            data-focus-part="discard"
            disabledReason={isUnapplied ? undefined : plans.nothingToDiscard}
            on:click={onDiscard}>{plans.discardAssignmentButton}</IconButton
          >
          <IconButton
            class="btn btn-ghost"
            label={plans.clearAssignmentButton}
            isLabelShown
            data-focus-part="clear"
            disabledReason={task.user === null ? plans.nothingToReset : undefined}
            on:click={onReset}>{plans.clearAssignmentButton}</IconButton
          >
        </div>
      </div>
    </section>

    {#if task.writes.length > 0}
      <section class="task-detail__part">
        <h3 class="task-detail__term">{plans.detailWrites}</h3>
        <ul class="task-detail__list task-detail__list--files">
          {#each task.writes as path, index (index)}
            <li>{path}</li>
          {/each}
        </ul>
      </section>
    {/if}

    {#if task.has_instruction}
      <section class="task-detail__part">
        <button
          type="button"
          class="btn btn-secondary task-detail__read"
          data-focus-part="instruction"
          aria-describedby={isInstructionChanged ? INSTRUCTION_NOTE_ID : undefined}
          on:click={() => onReadText('instruction')}
        >
          <Icon name="scroll-text" size="sm" />
          <span>{plans.openInstructionButton}</span>
        </button>
        {#if isInstructionChanged}
          <p id={INSTRUCTION_NOTE_ID} class="task-detail__text">{plans.instructionChangedNote}</p>
        {/if}
      </section>
    {/if}
  </div>
</div>

<style>
  /* The pane around it lays out its head and its body. */
  .task-detail {
    display: contents;
  }

  .task-detail__head {
    display: flex;
    flex: 0 0 auto;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
    border-bottom: var(--line-width) solid var(--line);
  }

  .task-detail__title {
    flex: 1 1 auto;
    align-self: center;
    min-width: 0;
    margin: 0;
    border-radius: var(--radius-sm);
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
    overflow-wrap: anywhere;
  }

  .task-detail__title:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .task-detail__head > :global(.task-detail__close) {
    display: inline-flex;
    flex: 0 0 auto;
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

  .task-detail__head > :global(.task-detail__close:focus-visible),
  .task-detail__body:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .task-detail__body {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    align-items: stretch;
    gap: var(--space-4);
    min-height: 0;
    padding: var(--space-3);
    overflow: hidden auto;
    overscroll-behavior: contain;
  }

  .task-detail__state {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }

  .task-detail__face {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    margin: 0;
    font-weight: var(--weight-medium);
  }

  .task-detail__face[data-lit='true'] {
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--lamp-weak-line);
    border-radius: var(--radius-full);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .task-detail__window {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .task-detail__part {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .task-detail__term {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .task-detail__text {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--space-2);
    margin: 0;
    overflow-wrap: anywhere;
  }

  .task-detail__source {
    color: var(--fg-muted);
  }

  .task-detail__summary {
    margin: 0;
    line-height: var(--leading-long);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .task-detail__list {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .task-detail__list > li {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .task-detail__list--files {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }

  .task-detail__done {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-1);
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .task-detail__editor {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin-top: var(--space-1);
  }

  .task-detail__editor :global(.dialog-label) {
    font-size: var(--text-sm);
  }

  .task-detail__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .task-detail__read {
    display: inline-flex;
    align-self: flex-start;
    align-items: center;
    gap: var(--space-1);
  }
</style>
