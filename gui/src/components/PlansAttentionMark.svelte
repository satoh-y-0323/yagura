<script lang="ts">
  /** The mark that flags plans needing the user, and how many; shared by the rail and the Board page heading. */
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
  data-tone="attention"
  role="img"
  aria-label={text}
  use:tooltip={{ text, announcedElsewhere: true }}>{attention.count}</span
>

<style>
  .plans-attention-mark {
    display: inline-block;
    flex: 0 0 auto;
    min-width: 16px;
    height: 16px;
    padding: 0 var(--space-1);
    border-radius: var(--radius-full);
    background-color: var(--st-approval-tint);
    color: var(--fg-default);
    box-shadow: inset 0 0 0 var(--line-width) var(--st-approval);
    font-size: var(--text-2xs);
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
    line-height: var(--leading-2xs);
    text-align: center;
    vertical-align: middle;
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
