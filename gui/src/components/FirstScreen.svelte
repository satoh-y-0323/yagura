<script lang="ts">
  /**
   * The frame of everything the work area shows in place of a window: one
   * column on the left, under the one sentence of yagura where that is told,
   * with the watchtower in what is free at the bottom right. Each of these
   * screens starts at the same spot, so going from one to the next moves nothing.
   */
  import { workArea } from '../ui-messages';
  import Watchtower from './Watchtower.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** Whether the sentence and what yagura is for stand on top. */
  export let hasLead: boolean;
  /** Whether the lamp of the watchtower is on. */
  export let isLit: boolean;
</script>

<div class="first-screen">
  <div class="first-screen__page">
    {#if hasLead}
      <div class="first-screen__lead">
        <h2 class="first-screen__sentence">{workArea.leadSentence}</h2>
        <p class="first-screen__purpose">{workArea.leadPurpose}</p>
      </div>
    {/if}
    <div class="first-screen__column"><slot /></div>
    <div class="first-screen__ground"><Watchtower {isLit} /></div>
  </div>
</div>

<style>
  .first-screen {
    position: absolute;
    inset: 0;
    overflow: hidden auto;
    container-type: inline-size;
    isolation: isolate;
    background-color: var(--bg-canvas);
  }

  /* Cuts the light off at the edges of the screen, where it would otherwise be scrolled to. */
  .first-screen__page {
    display: grid;
    grid-template:
      'lead lead' auto
      'column ground' 1fr / minmax(0, var(--first-screen-column)) minmax(0, 1fr);
    column-gap: var(--space-10);
    min-height: 100%;
    padding: var(--first-screen-inset);
    overflow: clip;
  }

  /* Over the ground, whose light reaches further than its box. */
  .first-screen__lead,
  .first-screen__column {
    position: relative;
    z-index: 1;
    min-width: 0;
  }

  .first-screen__lead {
    grid-area: lead;
    margin-bottom: var(--space-6);
  }

  .first-screen__sentence {
    margin: 0;
    font-size: var(--text-display-fit);
    font-weight: var(--weight-semibold);
    line-height: var(--leading-display);
  }

  .first-screen__purpose {
    max-width: var(--first-screen-column);
    margin: var(--space-2) 0 0;
    color: var(--fg-muted);
    line-height: var(--leading-long);
  }

  .first-screen__column {
    grid-area: column;
  }

  /* Its size comes from what is free beside the column, never the other way round. */
  .first-screen__ground {
    grid-area: ground;
    justify-self: end;
    width: min(100%, var(--first-screen-tower));
    height: 100%;
    contain: size;
  }

  /* What is free beside the column is too narrow for a tower that can be told as one. */
  @container (inline-size < 860px) {
    .first-screen__page {
      column-gap: 0;
    }

    .first-screen__ground {
      display: none;
    }
  }
</style>
