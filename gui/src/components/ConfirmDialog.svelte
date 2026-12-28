<script lang="ts">
  import { buttons } from '../ui-messages';
  import ModalDialog from './ModalDialog.svelte';
  import { CANNOT_BE_UNDONE, type ConfirmOperation } from '../session/confirm-target';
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
  /** The parent closes the dialog on either answer. */
  export let onConfirm: () => void;
  export let onCancel: () => void;
</script>

<ModalDialog {isOpen} {subject} {title} {onCancel}>
  <div class="dialog-content">
    <p class="dialog-message">{message}</p>
    <div class="dialog-actions">
      <!-- The opening focus is on Cancel, so a reflexive Enter does not carry the
           operation out. -->
      <!-- svelte-ignore a11y_autofocus -->
      <button type="button" class="btn btn-secondary" autofocus on:click={() => onCancel()}>
        {buttons.cancel}
      </button>
      <button
        type="button"
        class="btn {CANNOT_BE_UNDONE[operation] ? 'btn-danger' : 'btn-primary'}"
        data-operation={operation}
        on:click={() => onConfirm()}
      >
        {confirmLabel}
      </button>
    </div>
  </div>
</ModalDialog>
