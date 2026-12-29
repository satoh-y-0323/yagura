<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The work area while no window is open: the offer to reopen the last
   * session's windows, the CLI and the folder to open one with, and the main
   * keys. Its values are the caller's. Showing it moves no focus, and the shell
   * puts focus that fell with a window on the whole of it, where no key opens
   * anything, rather than on a control.
   */
  import { tick } from 'svelte';

  import { commandFailureOf } from '../command-failure-model';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import type { Keys } from '../keymap/keymap-model';
  import type { ReopenOffer as Offer } from '../notices/notice-model';
  import { launchSubmission, type LaunchValues } from '../profile/launch-form';
  import { setOptions } from '../profile/more-options';
  import { workArea } from '../ui-messages';
  import {
    isFailureOver,
    missingCommand,
    openRefusal,
    type OpenRefusal,
  } from '../window-open-failure-model';
  import type { OpenWindowSubmission, ProfileOption } from './add-window-dialog-types';
  import FormNotice from './FormNotice.svelte';
  import HeldOptions from './HeldOptions.svelte';
  import LaunchChoice from './LaunchChoice.svelte';
  import MainKeys from './MainKeys.svelte';
  import ReopenOffer from './ReopenOffer.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** The effective keys, so every key shown is the one that works. */
  export let keys: Keys;
  export let platform: KeyboardPlatform;
  /** The last session's windows on offer, `null` while none are offered here. */
  export let reopen: Offer | null;
  /** Opens the dialog that picks which of the last session's windows to reopen. */
  export let onChooseWindows: () => void;
  /** Whether the launch profiles were asked for; until then there is no CLI to choose from. */
  export let isProfileListRead: boolean;
  /** Why the launch profiles could not be enumerated, `null` when nothing is wrong. */
  export let profileWarning: UiText | DisplayLine | null;
  /** The launch profiles to offer, in the order they are shown. */
  export let profileOptions: ProfileOption[];
  /** What the form holds; what has no field here is told beside More options. */
  export let values: LaunchValues;
  export let onProfileChange: (value: string) => void;
  export let onEdit: (entered: Partial<LaunchValues>) => void;
  /** Asks the caller to run the native folder picker. */
  export let onBrowse: () => void;
  /** Whether a folder is being dragged over the window right now, to be dropped here. */
  export let isDropTarget: boolean;
  /** Reports that the user submitted, before any check. */
  export let onSubmitAttempt: () => void;
  /** Opens the window. Rejects with the reason the attempt was refused. */
  export let onSubmit: (input: OpenWindowSubmission) => Promise<void>;
  /** Whether the user is still at this form, asked when a refusal comes. */
  export let isUserHere: () => boolean;
  /** Opens the New window dialog on what is chosen here. */
  export let onMoreOptions: () => void;

  instanceCount += 1;
  const idPrefix = `start-form-${String(instanceCount)}-`;
  const heldId = `${idPrefix}held`;
  const failureId = `${idPrefix}failure`;

  let isSubmitting = false;
  let refusal: OpenRefusal | null = null;
  let launchChoice: { focusField: (field: 'command' | 'cwd') => void } | undefined;
  let moreOptionsButton: HTMLButtonElement | null = null;
  let form: HTMLFormElement | null = null;
  let screen: HTMLDivElement | null = null;

  // A reason that is about the CLI it was refused for goes when another one is chosen.
  $: if (refusal !== null && isFailureOver(refusal, values.profile)) {
    refusal = null;
  }
  // A reason that has no field here is told under the buttons, one of which leads to its field.
  $: elsewhere = refusal !== null && refusal.field === null ? refusal : null;
  $: held = setOptions(values, profileOptions);
  $: moreOptionsNotes = [
    held.length > 0 ? heldId : null,
    elsewhere !== null && elsewhere.about !== null ? failureId : null,
  ].filter((id) => id !== null);

  // The only guard against a second submission, as an implicit submit from a field lands here too.
  async function handleSubmit(event: SubmitEvent): Promise<void> {
    if (isSubmitting) {
      return;
    }
    // Not every web view focuses the button that is pressed, and focus tells whether the user is
    // still here when the answer comes.
    if (screen !== null && !screen.contains(document.activeElement)) {
      event.submitter?.focus();
    }
    onSubmitAttempt();
    refusal = null;
    const submission = launchSubmission(values, profileOptions);
    if (submission === null) {
      refusal = missingCommand();
      await showRefusal(refusal);
      return;
    }
    isSubmitting = true;
    try {
      await onSubmit(submission);
    } catch (error) {
      const refused = commandFailureOf(error);
      // Another CLI can be chosen while the answer is awaited, so the form is asked as it is now.
      await tick();
      refusal = openRefusal(refused, values.profile, (about) => (about === 'cwd' ? 'cwd' : null));
    } finally {
      isSubmitting = false;
    }
    if (refusal !== null) {
      await showRefusal(refusal);
    }
  }

  /**
   * Moves focus to the field the reason is told under, or to More options when it is about a
   * value in there, and shows why; with neither, focus stays where the user submitted from.
   * A user who has gone elsewhere meanwhile keeps the focus there.
   */
  async function showRefusal({ field, about }: OpenRefusal): Promise<void> {
    await tick();
    if (isUserHere()) {
      if (field === 'cwd' || field === 'command') {
        launchChoice?.focusField(field);
      } else if (about !== null) {
        moreOptionsButton?.focus();
      }
    }
    // The focus scrolls only the field into view, and the reason is below it.
    form?.querySelector('.field-error, .form-error')?.scrollIntoView({ block: 'nearest' });
  }
</script>

<div
  class="start-form"
  bind:this={screen}
  role="region"
  aria-label={workArea.newWindow}
  tabindex="-1"
>
  {#if reopen !== null}
    <ReopenOffer offer={reopen} {onChooseWindows} />
  {/if}
  {#if isProfileListRead}
    <form class="start-form__fields" bind:this={form} on:submit|preventDefault={handleSubmit}>
      {#if profileWarning !== null}
        <FormNotice text={profileWarning} />
      {/if}
      <LaunchChoice
        bind:this={launchChoice}
        {profileOptions}
        profileValue={values.profile}
        {onProfileChange}
        commandValue={values.command}
        onCommandChange={(command: string) => onEdit({ command })}
        cwdValue={values.cwd}
        onCwdChange={(cwd: string) => onEdit({ cwd })}
        {onBrowse}
        {isDropTarget}
        {refusal}
      />
      <div class="start-form__actions">
        <!-- Not disabled while sending: a button keeps the focus that pressed it. -->
        <button
          type="submit"
          class="btn btn-primary"
          aria-disabled={isSubmitting ? 'true' : undefined}
        >
          {workArea.openWindow}
        </button>
        <button
          type="button"
          class="btn btn-secondary"
          bind:this={moreOptionsButton}
          aria-haspopup="dialog"
          aria-describedby={moreOptionsNotes.length > 0 ? moreOptionsNotes.join(' ') : undefined}
          aria-disabled={isSubmitting ? 'true' : undefined}
          on:click={onMoreOptions}
        >
          {workArea.moreOptions}
        </button>
        {#if held.length > 0}
          <span class="start-form__held" id={heldId}><HeldOptions options={held} /></span>
        {/if}
      </div>
      {#if elsewhere !== null}
        <div class="form-error" id={failureId} role="alert">{elsewhere.line}</div>
      {/if}
    </form>
    <MainKeys {keys} {platform} />
  {/if}
</div>

<style>
  .start-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }

  /* The app's ring, not the engine's own (WebKitGTK draws a wide glow). */
  .start-form:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--space-2);
  }

  .start-form__fields {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .start-form__actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .start-form__held {
    min-width: 0;
    margin-left: var(--space-2);
  }
</style>
