<script lang="ts">
  import { buttons } from '../ui-messages';
  import ModalDialog from './ModalDialog.svelte';
  import type { ConfirmOperation } from '../session/confirm-target';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let title: UiText | DisplayLine;
  export let message: UiText | DisplayLine;
  export let operation: ConfirmOperation;
  export let confirmLabel: UiText | DisplayLine;
  export let isOpen: boolean = false;
  /** The window the operation is about, or null for a room, a broadcast or a plan. */
  export let subject: string | null = null;
  export let onConfirm: () => void;
  export let onCancel: () => void;

  function handleConfirm(): void {
    onConfirm();
    isOpen = false;
  }

  function handleCancel(): void {
    onCancel();
    isOpen = false;
  }
</script>

<ModalDialog {isOpen} {subject} {title} onCancel={handleCancel}>
  <div class="dialog-content">
    <p class="dialog-message">{message}</p>
    <div class="dialog-actions">
      <!-- Every operation behind this dialog is destructive, so the opening
           focus is on Cancel and a reflexive Enter does not carry one out. -->
      <!-- svelte-ignore a11y_autofocus -->
      <button type="button" class="btn btn-secondary" autofocus on:click={handleCancel}>
        {buttons.cancel}
      </button>
      <button
        type="button"
        class="btn btn-danger"
        data-operation={operation}
        on:click={handleConfirm}
      >
        {confirmLabel}
      </button>
    </div>
  </div>
</ModalDialog>
