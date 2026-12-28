<script lang="ts">
  /**
   * One task on the Board: its name, its state and its window. A press goes to the window of
   * a task under way and opens the details of any other; a small button beside it opens the
   * details of one under way. It is lit only while its window waits for the user.
   */
  import type { UiText } from '../display/ui-text';
  import type { LampLevel } from '../sidebar/lamp';
  import { taskStateFace, type StagedTask } from '../plans/task-stages';
  import { describeGoToWindow, plans } from '../ui-messages';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import { keepFocus } from './focus-keeper';
  import { tooltip } from './tooltip';

  keepFocus();

  export let entry: StagedTask;
  /** What an unstarted task waits for, `null` for any other. */
  export let startsLine: UiText | null;
  /** How bright the card is lit, `null` while its window does not wait for the user. */
  export let lamp: LampLevel | null;
  export let isUnapplied: boolean;
  /** Whether the pane shows this task, and the id of that pane. */
  export let isOpen: boolean;
  export let paneId: string;
  export let onGoToWindow: (windowId: string) => void;
  export let onToggleDetails: (taskId: string) => void;

  $: task = entry.task;
  $: face = taskStateFace(entry.state);
  $: window = entry.window;
  /** The window a press goes to. */
  $: goal = entry.stage === 'now' && window.kind === 'live' ? window : null;

  function press(): void {
    if (goal === null) {
      onToggleDetails(task.task_id);
    } else {
      onGoToWindow(goal.windowId);
    }
  }
</script>

<li
  class="task-card"
  data-task-card={task.task_id}
  data-focus-scope="task:{task.task_id}"
  data-stage={entry.stage}
  data-state={entry.state.kind}
  data-lamp={lamp ?? undefined}
  data-open={isOpen ? 'true' : undefined}
>
  <button
    type="button"
    class="task-card__face"
    class:task-card__face--beside={goal !== null}
    data-focus-home
    data-focus-part="card"
    data-opens-details={goal === null ? '' : undefined}
    aria-expanded={goal === null ? isOpen : undefined}
    aria-controls={goal === null && isOpen ? paneId : undefined}
    use:tooltip={goal === null ? undefined : { text: describeGoToWindow(goal.displayName) }}
    on:click={press}
  >
    <span class="task-card__title">{task.title}</span>
    <span class="task-card__state">
      {#if startsLine !== null}
        <span class="task-card__words">{startsLine}</span>
      {:else if face !== null}
        <Icon name={face.icon} size="sm" />
        <span class="task-card__words">{face.text}</span>
      {/if}
      {#if window.kind === 'live'}
        <span aria-hidden="true">·</span>
        <span class="task-card__window">{window.displayName}</span>
      {/if}
    </span>
    {#if task.review_mark !== null || isUnapplied}
      <span class="task-card__tags">
        {#if task.review_mark !== null}
          <span class="task-card__tag"
            >{task.review_mark === 'new' ? plans.reviewMarkNew : plans.reviewMarkChanged}</span
          >
        {/if}
        {#if isUnapplied}
          <span class="task-card__tag">{plans.planUnappliedTag}</span>
        {/if}
      </span>
    {/if}
  </button>
  {#if goal !== null}
    <IconButton
      class="task-card__details"
      label={plans.taskDetails(task.title)}
      data-focus-part="details"
      data-opens-details=""
      aria-expanded={isOpen}
      on:click={() => onToggleDetails(task.task_id)}
    >
      <Icon name="info" size="sm" />
    </IconButton>
  {/if}
</li>

<style>
  .task-card {
    position: relative;
    z-index: 1;
    display: flex;
    flex: 0 0 auto;
    min-width: 0;
    border-radius: var(--radius-md);
    color: var(--fg-default);
  }

  .task-card__face {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-canvas);
    color: inherit;
    font-family: inherit;
    font-size: var(--text-xs);
    line-height: var(--leading);
    text-align: left;
    cursor: pointer;
    transition:
      background-color var(--dur-color) var(--ease-out),
      border-color var(--dur-color) var(--ease-out),
      color var(--dur-color) var(--ease-out);
  }

  /* Room for the button beside the words. */
  .task-card__face--beside {
    padding-right: calc(var(--icon-button-size) + var(--space-2));
  }

  .task-card[data-stage='now'] .task-card__face {
    border-color: transparent;
    background-color: var(--bg-control-strong);
  }

  /* Neither works on: the task needs a look at some time, but nothing waits for the user. */
  .task-card[data-state='failed'] .task-card__face,
  .task-card[data-state='closed'] .task-card__face {
    border-color: var(--line-strong);
    background-color: var(--bg-canvas);
  }

  .task-card[data-stage='done'] .task-card__face {
    border-color: transparent;
    background-color: transparent;
  }

  /* The same three strengths as the rows of the sidebar. */
  .task-card[data-lamp] .task-card__face {
    border-color: var(--lamp-weak-line);
    background-color: var(--bg-canvas);
  }

  .task-card[data-lamp='weak'] {
    color: var(--on-lamp-weak);
  }

  .task-card[data-lamp='weak'] .task-card__face {
    background-color: var(--lamp-weak);
  }

  /* Under the other cards, whose words its glow would else lie on. */
  .task-card[data-lamp='strong'] {
    z-index: 0;
    color: var(--on-lamp);
  }

  .task-card[data-lamp='strong'] .task-card__face {
    border-color: var(--lamp);
    background-color: var(--lamp);
    box-shadow: var(--lamp-glow);
  }

  .task-card .task-card__face:hover {
    border-color: currentColor;
  }

  .task-card[data-open='true'] .task-card__face {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 var(--line-width) var(--accent);
  }

  .task-card__face:focus-visible,
  .task-card > :global(.task-card__details:focus-visible) {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .task-card__title {
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    overflow-wrap: anywhere;
  }

  .task-card__state {
    display: flex;
    align-items: baseline;
    gap: var(--space-1);
    min-width: 0;
    color: var(--fg-muted);
  }

  .task-card__state > :global(.icon) {
    align-self: center;
  }

  .task-card[data-stage='now'] .task-card__state {
    color: inherit;
  }

  .task-card[data-lamp='outline'] .task-card__state {
    color: var(--on-lamp-weak);
  }

  /* Beside a window the state stays whole and the window's name gives way. */
  .task-card__words {
    flex: 0 1 auto;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .task-card__window {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .task-card__words:not(:last-child) {
    flex-shrink: 0;
  }

  .task-card__tags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .task-card__tag {
    padding: 0 var(--space-1);
    border: var(--line-width) solid currentColor;
    border-radius: var(--radius-sm);
    font-weight: var(--weight-semibold);
  }

  .task-card > :global(.task-card__details) {
    position: absolute;
    top: var(--space-1);
    right: var(--space-1);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--icon-button-size);
    height: var(--icon-button-size);
    padding: 0;
    border: var(--line-width) solid transparent;
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    cursor: pointer;
  }

  .task-card > :global(.task-card__details:hover) {
    border-color: currentColor;
  }

  /* System colors drop the fills, so a wider edge tells a task that waits for the user. */
  @media (forced-colors: active) {
    .task-card[data-lamp] .task-card__face {
      border-width: var(--line-width-strong);
      border-color: Highlight;
    }
  }
</style>
