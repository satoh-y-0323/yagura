<script lang="ts">
  /**
   * How far a plan is, drawn: a small piece for each task, the done ones first. Drawing
   * only: the sentence under the plan's name says the same in words.
   */
  import { isProgressGrouped, progressPieces, type PlanProgress } from '../plans/task-stages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let progress: PlanProgress;
</script>

<div
  class="plan-progress"
  class:plan-progress--grouped={isProgressGrouped(progress)}
  aria-hidden="true"
>
  {#each progressPieces(progress) as { kind, count }, index (index)}
    <span class="plan-progress__piece" data-kind={kind} style:flex-grow={count}></span>
  {/each}
</div>

<style>
  .plan-progress {
    display: flex;
    flex: 0 1 240px;
    gap: 2px;
    min-width: 0;
    height: 6px;
  }

  .plan-progress__piece {
    flex: 1 1 0;
    box-sizing: border-box;
    min-width: 0;
    max-width: var(--space-4);
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-full);
    transition:
      background-color var(--dur-color) var(--ease-out),
      border-color var(--dur-color) var(--ease-out);
  }

  /* As wide as its share of the tasks, however wide that is. */
  .plan-progress--grouped .plan-progress__piece {
    max-width: none;
  }

  .plan-progress__piece[data-kind='done'] {
    border-color: var(--fg-default);
    background-color: var(--fg-default);
  }

  .plan-progress__piece[data-kind='working'] {
    border-color: var(--fg-muted);
    background-color: var(--fg-muted);
  }

  .plan-progress__piece[data-kind='waiting'] {
    border-color: var(--lamp-weak-line);
    background-color: var(--lamp);
  }

  @media (forced-colors: active) {
    .plan-progress__piece {
      forced-color-adjust: none;
      border-color: CanvasText;
      background-color: Canvas;
    }

    .plan-progress__piece[data-kind='done'],
    .plan-progress__piece[data-kind='working'] {
      background-color: CanvasText;
    }

    .plan-progress__piece[data-kind='waiting'] {
      border-color: Highlight;
      background-color: Highlight;
    }
  }
</style>
