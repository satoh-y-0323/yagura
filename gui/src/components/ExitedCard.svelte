<script lang="ts">
  /**
   * What Focus shows in place of a window that ended without this GUI closing
   * it. Its buttons never take the keyboard focus on their own: a key being
   * typed must not press one. The shell places focus on the card itself when
   * focus fell with the window, so the next Tab reaches its first button rather
   * than the start of the page. Without a next window it offers the windows of
   * the last session and the main keys, as the first screen does.
   */
  import { chordText } from '../keymap/key-chord';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import type { Keys } from '../keymap/keymap-model';
  import type { ReopenOffer } from '../notices/notice-model';
  import type { ExitedCard } from '../session/shell-state';
  import { describeExitedWindow, describeGoToWindow, workArea } from '../ui-messages';
  import Icon from './Icon.svelte';
  import MainKeys from './MainKeys.svelte';
  import ReopenOfferRow from './ReopenOffer.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let card: ExitedCard;
  export let keys: Keys;
  export let platform: KeyboardPlatform;
  /** The last session's windows on offer, `null` while none are offered here. */
  export let reopen: ReopenOffer | null;
  /** Goes to the window the card names; the shell's reducer decides which. */
  export let onGoTo: () => void;
  export let onNewWindow: () => void;
  export let onChooseWindows: () => void;

  // Next window goes where the button does, so the button shows its key; a key switched off shows none.
  $: goToChord = keys['focus-next-window'];
  $: goToKey = goToChord === null ? null : chordText(goToChord, platform);
  $: newWindowChord = keys['open-window-form'];
  $: newWindowKey = newWindowChord === null ? null : chordText(newWindowChord, platform);
</script>

<div class="work-state exited-card" role="region" aria-labelledby="exited-card-title" tabindex="-1">
  <span class="work-state__icon"><Icon name="circle-x" size="xl" /></span>
  <h2 class="work-state__title" id="exited-card-title">
    {describeExitedWindow(card.name, card.exitCode)}
  </h2>
  <p class="work-state__body">{workArea.exitedBody}</p>
  {#if card.next !== null && card.nextWindowId !== null}
    <div class="exited-card__actions">
      <button type="button" class="btn btn-secondary exited-card__go-to" on:click={onGoTo}>
        {describeGoToWindow(card.next)}
        {#if goToKey !== null}<kbd class="key-hint">{goToKey}</kbd>{/if}
      </button>
      <button type="button" class="btn btn-ghost" on:click={onNewWindow}>
        {workArea.newWindow}
      </button>
    </div>
  {:else}
    <button type="button" class="btn btn-primary exited-card__new-window" on:click={onNewWindow}>
      <Icon name="plus" size="sm" />
      {workArea.newWindow}
      {#if newWindowKey !== null}
        <kbd class="key-hint key-hint--on-accent">{newWindowKey}</kbd>
      {/if}
    </button>
    {#if reopen !== null}
      <ReopenOfferRow offer={reopen} {onChooseWindows} />
    {/if}
    <MainKeys {keys} {platform} />
  {/if}
</div>

<style>
  /* The app's ring, not the engine's own (WebKitGTK draws a wide glow). */
  .exited-card:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--space-2);
  }

  .exited-card__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .exited-card__go-to,
  .exited-card__new-window {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
