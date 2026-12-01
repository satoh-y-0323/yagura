<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * Tells, above a Settings editor, that it holds a draft not saved yet, beside
   * the two ways to end it. A button that cannot act now stays focusable and
   * says why.
   */
  import type { UiText } from '../display/ui-text';
  import { settings } from '../ui-messages';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let text: UiText;
  /** Why Save cannot act now, `null` when it can. */
  export let saveBlock: UiText | null;
  /** Why Discard cannot act now, `null` when it can. */
  export let discardBlock: UiText | null;
  export let onSave: () => void;
  export let onDiscard: () => void;

  const idPrefix = `unsaved-notice-${++instanceCount}`;
  const saveBlockId = `${idPrefix}-save-block`;
  const discardBlockId = `${idPrefix}-discard-block`;
</script>

<div class="unsaved-notice" data-focus-scope="unsaved">
  <span>{text}</span>
  <span class="unsaved-notice__actions">
    <button
      type="button"
      class="btn btn-primary"
      data-focus-part="save"
      aria-disabled={saveBlock === null ? undefined : 'true'}
      aria-describedby={saveBlock === null ? undefined : saveBlockId}
      use:tooltip={saveBlock === null ? undefined : { text: saveBlock, announcedElsewhere: true }}
      on:click={onSave}>{settings.saveDraft}</button
    >
    <button
      type="button"
      class="btn btn-secondary"
      data-focus-part="discard"
      aria-disabled={discardBlock === null ? undefined : 'true'}
      aria-describedby={discardBlock === null ? undefined : discardBlockId}
      use:tooltip={discardBlock === null
        ? undefined
        : { text: discardBlock, announcedElsewhere: true }}
      on:click={onDiscard}>{settings.discardDraft}</button
    >
    {#if saveBlock !== null}
      <span id={saveBlockId} hidden>{saveBlock}</span>
    {/if}
    {#if discardBlock !== null}
      <span id={discardBlockId} hidden>{discardBlock}</span>
    {/if}
  </span>
</div>

<style>
  .unsaved-notice {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-3);
    align-items: center;
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-left: var(--line-width-strong) solid var(--st-approval);
    border-radius: var(--radius-sm);
    background-color: var(--st-approval-tint);
    color: var(--fg-default);
    font-size: var(--text-sm);
  }

  .unsaved-notice__actions {
    display: flex;
    gap: var(--space-2);
    margin-left: auto;
  }
</style>
