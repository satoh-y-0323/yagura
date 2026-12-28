<script lang="ts">
  /** The mark that flags plans needing the user, and how many; shared by the sidebar and the Board page heading. */
  import type { PlansAttention } from '../plans/plan-board-model';
  import { plans } from '../ui-messages';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let attention: NonNullable<PlansAttention>;

  $: text = plans.plansAttentionBadge(attention.kind === 'pending', attention.count);
</script>

<span
  class="plans-attention-mark"
  class:plans-attention-mark--pending={attention.kind === 'pending'}
  role="img"
  aria-label={text}
  use:tooltip={{ text, announcedElsewhere: true }}>{attention.count}</span
>

<style>
  .plans-attention-mark {
    display: inline-block;
    flex: 0 0 auto;
    min-width: 18px;
    height: 18px;
    padding: 0 var(--space-1);
    border-radius: var(--radius-full);
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
    box-shadow: inset 0 0 0 var(--line-width) var(--line-strong);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
    line-height: var(--leading);
    text-align: center;
    vertical-align: middle;
  }

  /* A plan waits for the user's word; one that only changed does not. */
  .plans-attention-mark--pending {
    background-color: var(--lamp);
    color: var(--on-lamp);
    box-shadow: inset 0 0 0 var(--line-width) var(--lamp-weak-line);
  }

  /* Forced colours drop the fill and the ring, so the mark draws itself in system colours. */
  @media (forced-colors: active) {
    .plans-attention-mark {
      forced-color-adjust: none;
      background-color: Canvas;
      color: CanvasText;
      box-shadow: inset 0 0 0 var(--line-width-strong) CanvasText;
    }
  }
</style>
