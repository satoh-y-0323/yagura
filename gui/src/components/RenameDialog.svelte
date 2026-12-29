<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  import { tick } from 'svelte';

  import { commandFailureLine } from '../command-failure-model';
  import type { UiText } from '../display/ui-text';
  import { buttons, describeOperationFailure, errors } from '../ui-messages';
  import ModalDialog from './ModalDialog.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let title: UiText;
  export let label: UiText;
  export let initialValue: string = '';
  export let isOpen: boolean = false;
  /** The window being renamed. */
  export let subject: string | null = null;
  /**
   * Renames to `value` and closes the dialog; rejects with the daemon's reason
   * when it refuses the name, leaving the dialog open.
   */
  export let onConfirm: (value: string) => Promise<void>;
  /** The parent closes the dialog. */
  export let onCancel: () => void;

  instanceCount += 1;
  const formId = `rename-dialog-${instanceCount}`;
  const errorId = `${formId}-error`;
  let field: HTMLInputElement | null = null;
  let value = initialValue;
  let formError: UiText | null = null;
  let isSubmitting = false;
  // Bumped on cancel, so a rename still in flight from a cancelled dialog
  // cannot annotate the dialog opened after it.
  let attempt = 0;

  // Reopening the dialog for another window must not show the previous entry.
  // `value` is not a dependency here, so typing does not reset the field.
  $: if (isOpen) {
    value = initialValue;
    formError = null;
  }

  // The dialog stays open on a refusal, so the name can be corrected in place.
  // The guard is the only stop on a second submission: no control is disabled
  // while one is in flight, so focus stays where the user pressed.
  async function handleConfirm(): Promise<void> {
    if (isSubmitting) {
      return;
    }
    const current = attempt;
    formError = null;
    isSubmitting = true;
    try {
      // Trimmed as the new-window dialog trims; the daemon still owns the name's rules.
      await onConfirm(value.trim());
    } catch (error) {
      if (current === attempt) {
        formError = commandFailureLine(error, () =>
          describeOperationFailure(errors.renameWindowFailed, error)
        );
      }
    } finally {
      if (current === attempt) {
        isSubmitting = false;
      }
    }
    if (current === attempt && formError !== null) {
      await tick();
      field?.focus();
    }
  }

  // The whole name is selected, so typing replaces it.
  function selectName(): void {
    field?.select();
  }

  function handleCancel(): void {
    attempt += 1;
    isSubmitting = false;
    onCancel();
  }
</script>

<ModalDialog {isOpen} {subject} {title} onCancel={handleCancel} onOpened={selectName}>
  <form id={formId} class="dialog-content" on:submit|preventDefault={handleConfirm}>
    <label class="dialog-field">
      <span class="dialog-label">{label}</span>
      <!-- The name is what the dialog is for, so it takes the opening focus. -->
      <!-- svelte-ignore a11y_autofocus -->
      <input
        type="text"
        class="dialog-input"
        spellcheck="false"
        autofocus
        aria-invalid={formError ? 'true' : undefined}
        aria-describedby={formError ? errorId : undefined}
        bind:this={field}
        bind:value
      />
    </label>
    {#if formError}
      <div class="form-error" id={errorId} role="alert">{formError}</div>
    {/if}
  </form>
  <svelte:fragment slot="actions">
    <button type="button" class="btn btn-secondary" on:click={handleCancel}>
      {buttons.cancel}
    </button>
    <button
      type="submit"
      form={formId}
      class="btn btn-primary"
      aria-disabled={isSubmitting ? 'true' : undefined}
    >
      {buttons.rename}
    </button>
  </svelte:fragment>
</ModalDialog>
