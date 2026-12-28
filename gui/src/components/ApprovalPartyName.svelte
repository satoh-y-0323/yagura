<script lang="ts">
  /**
   * How an approval heading and a card name one party: a name in its own
   * element rather than in quotes, which a name may hold, and words as they are.
   * The one place the name's chip is drawn, so a heading and a card set a name
   * apart alike. Draws runs only, so it sits inside the caller's own element.
   */
  import { partyRuns } from '../session/approval-party-runs';
  import type { HeadlineParty } from '../session/approval-types';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let party: HeadlineParty;
  /**
   * How a window's name is drawn: `chip` in a heading, where words surround it;
   * `plain` on a card, where the name stands alone.
   */
  export let windowName: 'chip' | 'plain' = 'chip';

  $: runs = partyRuns(party, windowName);
</script>

{#each runs as run, index (index)}{#if run.chip}<strong class="approval-name">{run.text}</strong
    >{:else}{run.text}{/if}{/each}

<style>
  /* A name stands apart from the words by weight and ground, neither of which its characters can draw. */
  .approval-name {
    padding: 0 var(--space-1);
    border-radius: var(--radius-sm);
    background-color: var(--bg-control-strong);
    font-weight: var(--weight-semibold);
    white-space: pre-wrap;
  }

  @media (forced-colors: active) {
    .approval-name {
      border: var(--line-width) solid CanvasText;
    }
  }
</style>
