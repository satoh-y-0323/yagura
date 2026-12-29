<script lang="ts">
  /** A line on top of a form that opens a window: why something it offers could not be read. */
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let text: UiText | DisplayLine;
</script>

<div class="form-notice" role="alert">
  <Icon name="triangle-exclamation-point" size="sm" />
  <span>{text}</span>
</div>

<style>
  .form-notice {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    background-color: var(--bg-control);
    color: var(--fg-default);
    font-size: var(--text-sm);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .form-notice :global(.icon) {
    margin-top: calc((1lh - var(--icon-md)) / 2);
    color: var(--fg-default);
  }
</style>
