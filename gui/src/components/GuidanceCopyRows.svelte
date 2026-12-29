<script lang="ts">
  /**
   * A guidance's command and page as copyable rows, each with its own copy
   * button. Renders nothing for a part that is `null`. Each row shows the
   * display form and copies the text as it arrived.
   */
  import type { DisplayLine } from '../display/untrusted-text';
  import type { UiText } from '../display/ui-text';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let command: string | null;
  export let displayCommand: DisplayLine | null;
  export let url: string | null;
  export let displayUrl: DisplayLine | null;
  export let urlLabel: UiText;
  export let copyCommandLabel: UiText;
  export let copyUrlLabel: UiText;
  export let onCopy: (text: string) => void;
</script>

{#if command !== null && displayCommand !== null}
  {@const value = command}
  <div class="guidance-copy">
    <code class="settings-mono guidance-copy__value">{displayCommand}</code>
    <button type="button" class="btn btn-secondary" on:click={() => onCopy(value)}
      >{copyCommandLabel}</button
    >
  </div>
{/if}
{#if url !== null && displayUrl !== null}
  {@const value = url}
  <span class="guidance-copy__label">{urlLabel}</span>
  <div class="guidance-copy">
    <code class="settings-mono guidance-copy__value">{displayUrl}</code>
    <button type="button" class="btn btn-secondary" on:click={() => onCopy(value)}
      >{copyUrlLabel}</button
    >
  </div>
{/if}

<style>
  .guidance-copy__label {
    color: var(--fg-muted);
  }

  .guidance-copy {
    display: flex;
    gap: var(--space-3);
    align-items: center;
  }

  .guidance-copy__value {
    flex: 1;
    min-width: 0;
    user-select: text;
  }

  .guidance-copy > .btn {
    flex-shrink: 0;
  }
</style>
