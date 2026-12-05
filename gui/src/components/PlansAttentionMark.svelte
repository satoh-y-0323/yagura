<script lang="ts">
  /** The mark that flags plans needing the user; shared by the rail and the Board page heading. */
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
  use:tooltip={{ text, announcedElsewhere: true }}
></span>

<style>
  .plans-attention-mark {
    display: inline-block;
    min-width: 16px;
    height: 16px;
    padding: 0 3px;
    border-radius: 999px;
    background-color: var(--st-approval-tint);
    color: var(--fg-default);
    box-shadow: inset 0 0 0 var(--line-width) var(--st-approval);
    font-size: 10px;
    line-height: 16px;
    text-align: center;
    vertical-align: middle;
  }

  /* Forced colours drop the fill and the ring, so the mark draws its own in system colours. */
  @media (forced-colors: active) {
    .plans-attention-mark {
      forced-color-adjust: none;
      background-color: Canvas;
      box-shadow: inset 0 0 0 var(--line-width-strong) CanvasText;
    }
  }
</style>
