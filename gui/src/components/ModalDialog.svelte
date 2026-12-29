<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  import { onDestroy, tick } from 'svelte';

  import { forms } from '../ui-messages';
  import { isImeKey } from '../keymap/key-chord';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import { modalFocusPort, type ModalFocusToken } from '../session/modal-focus-port';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import { renewModalPlace } from './modal-place';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let isOpen: boolean = false;
  export let onCancel: () => void;
  /** How wide the dialog is: a question, a form with several fields, or the search. */
  export let size: 'default' | 'form' | 'search' = 'default';
  /**
   * The heading the frame draws and names the dialog by. The search puts its
   * field there instead (the `heading` slot) and gives a `label`.
   */
  export let title: UiText | DisplayLine | null = null;
  /** The dialog's accessible name when it has no `title`. */
  export let label: UiText | DisplayLine | null = null;
  /**
   * Called once per opening, after the slot shows the values it was opened
   * with; for what autofocus cannot do, such as selecting a field's text.
   */
  export let onOpened: (() => void) | null = null;
  /** The window the dialog is about, or null; decides where focus goes once it closes. */
  export let subject: string | null = null;

  let dialogElement: HTMLDialogElement | null = null;

  const titleId = `modal-dialog-title-${instanceCount++}`;

  const focusPort = modalFocusPort();
  let focusToken: ModalFocusToken | null = null;

  // Reached from close() and from a teardown while open (a dialog shown under an
  // `{#if}`), which neither restores focus nor fires `close`; the token keeps it
  // to one report per opening.
  function reportClosed(): void {
    const token = focusToken;
    focusToken = null;
    if (token !== null) {
      focusPort?.closed(token);
    }
  }

  onDestroy(reportClosed);

  // showModal() rather than the `open` attribute: the browser then traps Tab
  // inside the dialog, makes the rest of the page inert and turns Escape into
  // a `cancel` event, so none of that has to be hand-written here. showModal()
  // on an already-open dialog throws InvalidStateError, hence the `open` guards.
  $: if (dialogElement !== null) {
    if (isOpen && !dialogElement.open) {
      // Before showModal(), which moves focus into the dialog.
      focusToken = focusPort?.opened(subject) ?? null;
      renewModalPlace(dialogElement);
      dialogElement.showModal();
      void announceOpened(dialogElement);
    } else if (!isOpen && dialogElement.open) {
      dialogElement.close();
      reportClosed();
    }
  }

  let opening = 0;

  // The slot's bindings are written after showModal() in the same flush, so the
  // callback waits for them; a close or a reopening in between drops this call.
  async function announceOpened(element: HTMLDialogElement): Promise<void> {
    opening += 1;
    const current = opening;
    await tick();
    if (element.open && current === opening) {
      onOpened?.();
    }
  }

  // The browser turns an Escape into `cancel` even when the input method owns
  // it (the Esc cancelling a composition), so the keydown before it decides.
  let imeOwnsKey = false;

  function handleKeydown(event: KeyboardEvent): void {
    imeOwnsKey = isImeKey(event);
  }

  function handleCancel(): void {
    if (imeOwnsKey) {
      imeOwnsKey = false;
      return;
    }
    onCancel();
  }

  /**
   * The backdrop has no node of its own, so it reports the dialog as the target,
   * as do the dialog's own padding and gaps; a portalled tooltip or menu drawn
   * outside the frame is a descendant. Only a point that targets the dialog and
   * lies outside its box is the backdrop.
   */
  function isOnBackdrop(event: PointerEvent): boolean {
    const element = event.currentTarget;
    if (!(element instanceof HTMLDialogElement) || event.target !== element) {
      return false;
    }
    const box = element.getBoundingClientRect();
    return (
      event.clientX < box.left ||
      event.clientX > box.right ||
      event.clientY < box.top ||
      event.clientY > box.bottom
    );
  }

  // Both the press and the release must be on the backdrop, so a text-selection
  // drag that ends there does not dismiss. `click` is not used: a button pressed
  // from the keyboard clicks at (0, 0), which the box test reads as outside.
  let pressedOnBackdrop = false;

  function handlePointerdown(event: PointerEvent): void {
    pressedOnBackdrop = isOnBackdrop(event);
  }

  function handlePointerup(event: PointerEvent): void {
    const pressed = pressedOnBackdrop;
    pressedOnBackdrop = false;
    if (pressed && isOnBackdrop(event)) {
      onCancel();
    }
  }

  function handlePointercancel(): void {
    pressedOnBackdrop = false;
  }
</script>

<dialog
  class="modal-dialog"
  data-size={size}
  aria-label={title === null ? (label ?? undefined) : undefined}
  aria-labelledby={title === null ? undefined : titleId}
  bind:this={dialogElement}
  on:keydown={handleKeydown}
  on:cancel|preventDefault={handleCancel}
  on:pointerdown={handlePointerdown}
  on:pointerup={handlePointerup}
  on:pointercancel={handlePointercancel}
>
  <div class="modal-body">
    <div class="modal-dialog__head">
      {#if title !== null}
        <h2 class="modal-dialog__title" id={titleId}>{title}</h2>
      {:else}
        <slot name="heading" />
      {/if}
    </div>
    <div class="modal-dialog__content">
      <slot />
    </div>
    {#if $$slots.actions}
      <div class="dialog-actions">
        <slot name="actions" />
      </div>
    {/if}
    <!-- After the body in the DOM, so it is last in Tab order and never the
         first focusable element; the grid draws it in the top corner. -->
    <IconButton class="modal-dialog__close" label={forms.closeDialog} on:click={onCancel}>
      <Icon name="x" />
    </IconButton>
  </div>
  <!-- Where tooltips and menus opened from inside this dialog are drawn: the dialog
       makes everything outside it inert, so they cannot live anywhere else. -->
  <div class="modal-overlay-host"></div>
</dialog>

<style>
  /* No transform, filter, backdrop-filter, contain or will-change: transform on
     the dialog: each makes it the containing block of the position: fixed
     tooltips and menus in .modal-overlay-host, which are placed in viewport
     coordinates. */
  .modal-dialog {
    --modal-pad: var(--space-6);
    --modal-width: var(--dialog-width);
    --modal-top: var(--space-4);
    width: min(var(--modal-width), 100vw - 2 * var(--space-4));
    max-width: none;
    max-height: calc(100vh - var(--modal-top) - var(--space-4));
    padding: 0;
    overflow: hidden;
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-lg);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
    box-shadow: var(--shadow-overlay);
  }

  .modal-dialog[open] {
    display: flex;
    flex-direction: column;
  }

  .modal-dialog[data-size='form'] {
    --modal-width: var(--dialog-width-form);
  }

  /* The top margin is fixed and the bottom one is not, so the frame stays put
     while the rows below the field are filtered. */
  .modal-dialog[data-size='search'] {
    --modal-width: var(--dialog-width-search);
    --modal-top: var(--dialog-search-top);
    margin-top: var(--modal-top);
  }

  .modal-dialog:modal {
    overscroll-behavior: contain;
  }

  .modal-dialog::backdrop {
    overflow: hidden;
    overscroll-behavior: contain;
    background-color: var(--backdrop);
  }

  /* The middle row takes what the application leaves and scrolls, so the title
     and the buttons stay in view however long the content is. */
  .modal-body {
    display: grid;
    flex: 0 1 auto;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: auto minmax(0, 1fr) auto;
    grid-template-areas:
      'head close'
      'content content'
      'actions actions';
    min-height: 0;
  }

  .modal-dialog__head {
    grid-area: head;
    min-width: 0;
    padding: var(--space-4) 0 var(--space-2) var(--modal-pad);
  }

  .modal-dialog__title {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
    line-height: var(--leading);
    overflow-wrap: anywhere;
    text-wrap: balance;
  }

  /* The room above and below is a focus ring's reach at least: a scrolling box clips it. */
  .modal-dialog__content {
    grid-area: content;
    min-width: 0;
    padding: var(--space-2) var(--modal-pad) var(--space-4);
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  /* The rows of the search are drawn wider than the texts in them, which line up with the field. */
  .modal-dialog[data-size='search'] .modal-dialog__content {
    padding-inline: calc(var(--modal-pad) - var(--space-2));
    padding-bottom: var(--space-2);
  }

  .modal-body > .dialog-actions {
    grid-area: actions;
  }

  .modal-body :global(.modal-dialog__close) {
    grid-area: close;
    align-self: start;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--button-height);
    height: var(--button-height);
    margin: var(--space-4) var(--space-4) 0 var(--space-2);
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background-color: transparent;
    color: var(--fg-muted);
    cursor: pointer;
  }

  .modal-body :global(.modal-dialog__close:hover) {
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
  }

  .modal-body :global(.modal-dialog__close:focus-visible) {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }
</style>
