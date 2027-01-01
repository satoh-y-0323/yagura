<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The Folder field of a form that opens a window, with the button of the
   * native folder picker and why the folder was refused. It holds no value of
   * its own; what goes under it, such as a drop target, is the slot's.
   */
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import { hostKeyboardPlatform } from '../keymap/keyboard-platform';
  import { forms } from '../ui-messages';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let value: string;
  export let onChange: (value: string) => void;
  /** Asks the caller to run the native folder picker. */
  export let onBrowse: () => void;
  /** How the field is filled in, under it. */
  export let help: UiText;
  /** Why the folder was refused, `null` while it was not. */
  export let failure: UiText | DisplayLine | null = null;

  instanceCount += 1;
  const fieldId = `folder-field-${String(instanceCount)}`;
  const errorId = `${fieldId}-error`;
  const helpId = `${fieldId}-help`;

  let field: HTMLInputElement | null = null;

  export function focus(): void {
    field?.focus();
  }
</script>

<div class="dialog-field">
  <label class="dialog-label" for={fieldId}>{forms.cwdLabel}</label>
  <div class="folder-field__row">
    <input
      id={fieldId}
      type="text"
      class="dialog-input folder-field__input"
      placeholder={forms.cwdPlaceholder[hostKeyboardPlatform()]}
      bind:this={field}
      {value}
      on:input={(event) => onChange(event.currentTarget.value)}
      aria-invalid={failure !== null ? 'true' : undefined}
      aria-describedby={failure !== null ? `${errorId} ${helpId}` : helpId}
      spellcheck="false"
    />
    <button type="button" class="btn btn-secondary" on:click={() => onBrowse()}>
      {forms.browseButton}
    </button>
  </div>
  {#if failure !== null}
    <span class="field-error" id={errorId} role="alert">
      <Icon name="circle-exclamation-point" size="sm" />
      <span>{failure}</span>
    </span>
  {/if}
  <span class="form-help" id={helpId}>{help}</span>
  <slot />
</div>

<style>
  .folder-field__row {
    display: flex;
    gap: var(--space-2);
  }

  .folder-field__input {
    flex: 1 1 auto;
    min-width: 0;
    font-family: var(--font-mono);
  }
</style>
