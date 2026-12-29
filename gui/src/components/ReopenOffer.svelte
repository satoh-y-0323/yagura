<script lang="ts">
  /** The offer to reopen the last session's windows, where the work area has no window. */
  import type { ReopenOffer } from '../notices/notice-model';
  import { buttons, describeReopenOffer } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let offer: ReopenOffer;
  /** Opens the dialog that picks which of the windows to reopen. */
  export let onChooseWindows: () => void;
</script>

<div class="reopen-offer">
  <span class="reopen-offer__text">{describeReopenOffer(offer.count, offer.savedAtEpochS)}</span>
  <button type="button" class="btn btn-secondary" on:click={onChooseWindows}>
    {buttons.chooseWindows}
  </button>
</div>

<style>
  .reopen-offer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    width: 100%;
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-chrome);
  }

  .reopen-offer__text {
    flex: 1 1 auto;
    min-width: 0;
    font-weight: var(--weight-semibold);
  }
</style>
