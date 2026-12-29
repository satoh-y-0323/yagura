<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  import { tick } from 'svelte';

  import { commandFailureOf } from '../command-failure-model';
  import type { UiText } from '../display/ui-text';
  import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
  import { launchOptionAxes, type RoleChoice } from '../profile/launch-profile-choices';
  import { launchSubmission, type LaunchValues } from '../profile/launch-form';
  import { setOptions } from '../profile/more-options';
  import { buttons, forms } from '../ui-messages';
  import {
    failureFieldOnForm,
    isFailureOver,
    missingCommand,
    openRefusal,
    type OpenRefusal,
  } from '../window-open-failure-model';
  import type {
    DetectionChoice,
    OpenFolderCard,
    OpenWindowSubmission,
    ProfileOption,
  } from './add-window-dialog-types';
  import FormNotice from './FormNotice.svelte';
  import HeldOptions from './HeldOptions.svelte';
  import Icon from './Icon.svelte';
  import LaunchChoice from './LaunchChoice.svelte';
  import LaunchOptionFields from './LaunchOptionFields.svelte';
  import ModalDialog from './ModalDialog.svelte';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** Whether the dialog is on screen. */
  export let isOpen: boolean = false;
  /** Called when the user dismisses the dialog without submitting; the parent closes it. */
  export let onCancel: () => void;
  /**
   * Why the detection definitions could not be enumerated, `null` when
   * nothing is wrong. Owned by the caller: a warning raised while this dialog
   * is closed must survive until it is opened again, so it is only displayed
   * here, never set or cleared.
   */
  export let warning: UiText | DisplayLine | null = null;
  /** The working directory currently entered, held by the caller. */
  export let cwdValue: string = '';
  /** Reports a new working directory back to the caller. */
  export let onCwdChange: (value: string) => void;
  /** Asks the caller to run the native folder picker. */
  export let onBrowse: () => void;
  /** Whether a folder is being dragged over the window right now. */
  export let isDropTarget: boolean = false;
  /** The folders of the open windows, offered as the new window's folder. */
  export let openFolders: OpenFolderCard[] = [];
  /** The detection definition currently picked, held by the caller. */
  export let detectionValue: string = '';
  /** Reports a new detection definition selection back to the caller. */
  export let onDetectionChange: (value: string) => void;
  /** The detection definition names to offer. */
  export let detectionOptions: DetectionChoice[] = [];
  /** Asks the caller to refresh `detectionOptions`. */
  export let onLoadDetections: () => void;
  /** The launch profiles to offer, in the order they are shown. */
  export let profileOptions: ProfileOption[] = [];
  /** The launch profile currently picked, held by the caller; `''` is Custom. */
  export let profileValue: string = '';
  /** Reports a new launch profile selection back to the caller. */
  export let onProfileChange: (value: string) => void;
  /** Why the role table could not be read, `null` when nothing is wrong; shown even with no Role picker. */
  export let roleWarning: UiText | DisplayLine | null = null;
  /** The roles to offer; none leaves the Role picker out. */
  export let roleOptions: RoleChoice[] = [];
  /** The role currently picked, held by the caller; `''` is none. */
  export let roleValue: string = '';
  /** Reports a new role selection back to the caller; with no roles to offer nothing calls it. */
  export let onRoleChange: (value: string) => void;
  /** The Custom command currently entered, one token per line, held by the caller. */
  export let commandValue: string = '';
  /** Reports a new Custom command back to the caller. */
  export let onCommandChange: (value: string) => void;
  /** The window name currently entered, held by the caller. */
  export let nameValue: string = '';
  /** Reports a new window name back to the caller. */
  export let onNameChange: (value: string) => void;
  /**
   * Why the launch profiles could not be enumerated, `null` when nothing is
   * wrong. A channel of its own, separate from `warning`: a profile list that
   * could not be read says nothing about the detection definitions, and the
   * Custom form stays usable either way.
   */
  export let profileWarning: UiText | DisplayLine | null = null;
  /** The `model` value currently entered, held by the caller. */
  export let modelValue: string = '';
  /** Reports a new `model` value back to the caller. */
  export let onModelChange: (value: string) => void;
  /** The `effort` value currently entered, held by the caller. */
  export let effortValue: string = '';
  /** Reports a new `effort` value back to the caller. */
  export let onEffortChange: (value: string) => void;
  /**
   * Reports that the user submitted in this opening, before this dialog's own
   * check or the daemon's answer, so a refusal counts as sent too: a reloaded
   * profile list must not replace what was sent, or the field a refusal names.
   */
  export let onSubmitAttempt: () => void;
  /** Opens the window and closes the dialog. Rejects with the reason the attempt was refused. */
  export let onSubmit: (input: OpenWindowSubmission) => Promise<void>;

  instanceCount += 1;
  const idPrefix = `add-window-${String(instanceCount)}-`;
  const formId = `${idPrefix}form`;
  const nameId = `${idPrefix}name`;
  const nameErrorId = `${idPrefix}name-error`;
  const roleId = `${idPrefix}role`;
  const roleErrorId = `${idPrefix}role-error`;
  const foldersLabelId = `${idPrefix}folders`;
  const roleHintId = `${idPrefix}role-hint`;
  const detectionId = `${idPrefix}detection`;
  const detectionErrorId = `${idPrefix}detection-error`;

  let isSubmitting = false;
  let moreOpen = false;
  /** Why the last submission was refused, and the field it is told under. */
  let failure: OpenRefusal | null = null;
  let launchChoice:
    { focusFirst: () => void; focusField: (field: 'command' | 'cwd') => void } | undefined;
  let launchOptions: { focusField: (key: 'model' | 'effort') => void } | undefined;
  let nameField: HTMLInputElement | null = null;
  let roleField: HTMLSelectElement | null = null;
  let detectionField: HTMLSelectElement | null = null;
  let form: HTMLFormElement | null = null;

  /** The profile the selection names, `null` while Custom is selected. */
  $: selectedProfile = profileOptions.find((entry) => entry.id === profileValue) ?? null;
  // A reason that is about the CLI it was refused for goes when another one is chosen.
  $: if (failure !== null && isFailureOver(failure, profileValue)) {
    failure = null;
  }
  $: nameFailure = failure?.field === 'name' ? failure.line : null;
  $: roleFailure = failure?.field === 'role' ? failure.line : null;
  $: detectionFailure = failure?.field === 'detection' ? failure.line : null;
  $: launchOptionFailure =
    failure?.field === 'model' || failure?.field === 'effort'
      ? { key: failure.field, line: failure.line }
      : null;
  $: formFailure = failure !== null && failure.field === null ? failure.line : null;
  // What the daemon names an unnamed window: the profile's own name, else nothing it can be told.
  $: namePlaceholder = selectedProfile?.displayName ?? forms.namePlaceholder;

  let values: LaunchValues;
  $: values = {
    profile: profileValue,
    command: commandValue,
    cwd: cwdValue,
    name: nameValue,
    role: roleValue,
    model: modelValue,
    effort: effortValue,
    detection: detectionValue,
  };
  $: held = setOptions(values, profileOptions);

  // Every opening starts with the folded section closed.
  $: if (isOpen) {
    moreOpen = false;
  }

  /**
   * The single route all three dismissals (✕, Cancel, Escape/backdrop via
   * ModalDialog) go through before `onCancel` asks the parent to close, so a
   * submission in flight can be guarded once instead of per
   * control: `onSubmit` already reached the daemon by the time
   * this could run, so closing early would abandon the window it opens
   * without telling the user, or a failure with nowhere left to show
   * it. Guarding here keeps the dialog open until that settles.
   * Dismissing has the caller discard what was typed; a failed submission keeps
   * the dialog open instead, leaving the input to be corrected.
   */
  function handleCancel(): void {
    if (isSubmitting) {
      return;
    }
    failure = null;
    onCancel();
  }

  // The only guard against a second submission: every control stays usable
  // while one is in flight, and an implicit submit from a field lands here too.
  async function handleSubmit(): Promise<void> {
    if (isSubmitting) {
      return;
    }
    onSubmitAttempt();
    failure = null;
    const submission = launchSubmission(values, profileOptions);
    if (submission === null) {
      failure = missingCommand();
      await focusFailedField(failure.field);
      return;
    }

    isSubmitting = true;
    try {
      await onSubmit(submission);
    } catch (error) {
      const refused = commandFailureOf(error);
      // Another CLI can be chosen while the answer is awaited, so the form is asked as it is now.
      await tick();
      failure = openRefusal(refused, profileValue, (about) =>
        failureFieldOnForm(about, {
          isCustom: profileValue === '',
          offersRoles: roleOptions.length > 0,
          axes: launchOptionAxes(profileOptions, profileValue).map(({ key }) => key),
        })
      );
    } finally {
      isSubmitting = false;
    }
    if (failure !== null) {
      await focusFailedField(failure.field);
    }
  }

  /**
   * Moves focus to the field a refusal is told under, opening More options when it is
   * in there, and shows why; with no field, focus stays where the user submitted from.
   */
  async function focusFailedField(field: OpenRefusal['field']): Promise<void> {
    if (field !== null && field !== 'cwd' && field !== 'command') {
      moreOpen = true;
    }
    await tick();
    if (field === 'model' || field === 'effort') {
      launchOptions?.focusField(field);
    } else if (field === 'cwd' || field === 'command') {
      launchChoice?.focusField(field);
    } else if (field !== null) {
      const fields = { name: nameField, role: roleField, detection: detectionField };
      fields[field]?.focus();
    }
    // The focus scrolls only the field into view, and the reason is below it.
    form?.querySelector('.field-error, .form-error')?.scrollIntoView({ block: 'nearest' });
  }

  /**
   * Follows a selection the caller replaced from `previous` without the user
   * choosing it, judged once the form shows the new selection. Focus moves to
   * the field the new selection opens on when it sits on the `previous` row or
   * was lost with a field the new selection removed (to the body, the dialog
   * itself or outside it); focus on a field still shown is the user's and stays.
   */
  export async function followReplacedChoice(previous: string): Promise<void> {
    await tick();
    const dialog = form?.closest('dialog') ?? null;
    if (dialog === null || !dialog.open) {
      return;
    }
    const active = document.activeElement;
    const lost =
      active === null || active === document.body || active === dialog || !dialog.contains(active);
    const onPrevious =
      active instanceof HTMLInputElement &&
      active.type === 'radio' &&
      active.value === previous &&
      form?.contains(active) === true;
    if (lost || onPrevious) {
      launchChoice?.focusFirst();
    }
  }

  /** The text the input now holds, `''` when the event has no input behind it. */
  function enteredText(event: Event): string {
    const target = event.currentTarget;
    return target instanceof HTMLInputElement ? target.value : '';
  }

  /** The value the select now shows, `''` when the event has no select behind it. */
  function selectedValue(event: Event): string {
    const target = event.currentTarget;
    return target instanceof HTMLSelectElement ? target.value : '';
  }
</script>

<ModalDialog
  {isOpen}
  title={forms.addWindowTitle}
  size="form"
  onCancel={handleCancel}
  onOpened={() => launchChoice?.focusFirst()}
>
  <form
    id={formId}
    class="add-window dialog-content"
    bind:this={form}
    on:submit|preventDefault={handleSubmit}
  >
    {#each [warning, profileWarning, roleWarning] as notice, index (index)}
      {#if notice}
        <FormNotice text={notice} />
      {/if}
    {/each}

    <LaunchChoice
      bind:this={launchChoice}
      {profileOptions}
      {profileValue}
      {onProfileChange}
      roleChosen={roleValue !== ''}
      {commandValue}
      {onCommandChange}
      {cwdValue}
      {onCwdChange}
      {onBrowse}
      {isDropTarget}
      refusal={failure}
    />

    {#if openFolders.length > 0}
      <div class="dialog-field" role="group" aria-labelledby={foldersLabelId}>
        <span class="dialog-label" id={foldersLabelId}>{forms.openFoldersLabel}</span>
        <div class="open-folders">
          {#each openFolders as card, index (card.cwd)}
            <button
              type="button"
              class="open-folder"
              aria-describedby={`${foldersLabelId}-${index}`}
              use:tooltip={{ text: card.path, announcedElsewhere: true }}
              on:click={() => onCwdChange(card.cwd)}
            >
              <Icon name="folder" size="sm" />
              <span class="open-folder__name">{card.name}</span>
            </button>
            <span id={`${foldersLabelId}-${index}`} hidden>{card.path}</span>
          {/each}
        </div>
      </div>
    {/if}

    <details class="more" bind:open={moreOpen}>
      <summary class="more__summary">
        <Icon name="chevron-right" size="sm" />
        <span class="more__label">{forms.moreOptionsLabel}</span>
        {#if !moreOpen && held.length > 0}
          <HeldOptions options={held} />
        {/if}
      </summary>
      <div class="more__body">
        {#if roleOptions.length > 0}
          <div class="dialog-field">
            <label class="dialog-label" for={roleId}>{forms.roleLabel}</label>
            <select
              id={roleId}
              bind:this={roleField}
              value={roleValue}
              on:change={(event) => onRoleChange(selectedValue(event))}
              aria-invalid={roleFailure !== null ? 'true' : undefined}
              aria-describedby={[
                roleFailure !== null ? roleErrorId : null,
                roleValue !== '' ? roleHintId : null,
              ]
                .filter((id) => id !== null)
                .join(' ') || undefined}
            >
              <option value="">{forms.roleNoneOption}</option>
              {#each roleOptions as option (option.name)}
                <option value={option.name} disabled={option.unavailableReason !== null}
                  >{option.label}</option
                >
              {/each}
            </select>
            {#if roleFailure !== null}
              <span class="field-error" id={roleErrorId} role="alert">
                <Icon name="circle-exclamation-point" size="sm" />
                <span>{roleFailure}</span>
              </span>
            {/if}
            {#if roleValue !== ''}
              <span class="form-help" id={roleHintId}
                >{forms.roleFilledHint(sanitizeForDisplay(roleValue))}</span
              >
            {/if}
          </div>
        {/if}

        <!-- A profile without model or effort leaves no empty row in the form's gap. -->
        {#if profileValue !== '' && launchOptionAxes(profileOptions, profileValue).length > 0}
          <div class="launch-options">
            <LaunchOptionFields
              bind:this={launchOptions}
              {profileOptions}
              {profileValue}
              {modelValue}
              {onModelChange}
              {effortValue}
              {onEffortChange}
              failure={launchOptionFailure}
            />
          </div>
        {/if}

        <div class="dialog-field">
          <label class="dialog-label" for={nameId}>
            {forms.nameLabel}
            <span class="form-optional">{forms.optionalSuffix}</span>
          </label>
          <input
            id={nameId}
            type="text"
            class="dialog-input"
            placeholder={namePlaceholder}
            bind:this={nameField}
            value={nameValue}
            on:input={(event) => onNameChange(enteredText(event))}
            aria-invalid={nameFailure !== null ? 'true' : undefined}
            aria-describedby={nameFailure !== null ? nameErrorId : undefined}
            spellcheck="false"
          />
          {#if nameFailure !== null}
            <span class="field-error" id={nameErrorId} role="alert">
              <Icon name="circle-exclamation-point" size="sm" />
              <span>{nameFailure}</span>
            </span>
          {/if}
        </div>

        {#if profileValue !== ''}
          <div class="profile-summary">
            <span>
              {forms.profileSummaryCommandLabel}
              {selectedProfile !== null && selectedProfile.displayCommand !== ''
                ? selectedProfile.displayCommand
                : forms.profileSummaryCommandUnavailable}
            </span>
            <span>
              {forms.profileSummaryDetectionLabel}
              {selectedProfile?.displayDetection ?? forms.detectionDefaultOption}
            </span>
            {#if selectedProfile?.displayDetectionWarning}
              <span class="profile-summary-warning">{selectedProfile.displayDetectionWarning}</span>
            {/if}
          </div>
        {:else}
          <div class="dialog-field">
            <label class="dialog-label" for={detectionId}>
              {forms.detectionLabel}
              <span class="form-optional">{forms.optionalSuffix}</span>
            </label>
            <select
              id={detectionId}
              bind:this={detectionField}
              aria-invalid={detectionFailure !== null ? 'true' : undefined}
              aria-describedby={detectionFailure !== null ? detectionErrorId : undefined}
              value={detectionValue}
              on:change={(event) => onDetectionChange(selectedValue(event))}
              on:focus={onLoadDetections}
            >
              <option value="">{forms.detectionDefaultOption}</option>
              {#each detectionOptions as option (option.name)}
                <option value={option.name}>{option.displayName}</option>
              {/each}
            </select>
            {#if detectionFailure !== null}
              <span class="field-error" id={detectionErrorId} role="alert">
                <Icon name="circle-exclamation-point" size="sm" />
                <span>{detectionFailure}</span>
              </span>
            {/if}
          </div>
        {/if}
      </div>
    </details>

    {#if formFailure !== null}
      <div class="form-error" role="alert">{formFailure}</div>
    {/if}
  </form>
  <svelte:fragment slot="actions">
    <button type="button" class="btn btn-secondary" on:click={handleCancel}>
      {buttons.cancel}
    </button>
    <!-- Not disabled: the button keeps the focus that pressed it, and handleSubmit refuses a second press. -->
    <button
      type="submit"
      form={formId}
      class="btn btn-primary"
      aria-disabled={isSubmitting ? 'true' : undefined}
    >
      {buttons.openWindow}
    </button>
  </svelte:fragment>
</ModalDialog>

<style>
  /* Tighter than another dialog: the whole form has to fit the smallest application. */
  .add-window {
    gap: var(--space-3);
  }

  /* Model and effort side by side; one column when the dialog is narrow. */
  .launch-options {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: var(--space-3);
  }

  .open-folders {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .open-folder {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    max-width: 100%;
    min-height: var(--row-height);
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-control);
    color: var(--fg-default);
    font-family: inherit;
    font-size: var(--text-sm);
    cursor: pointer;
  }

  .open-folder:hover {
    background-color: var(--bg-control-strong);
  }

  .open-folder:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .open-folder :global(.icon) {
    flex: 0 0 auto;
    color: var(--fg-muted);
  }

  .open-folder__name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* The label stays whole; what is set beside it wraps under itself and is cut last. */
  .more__summary {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    width: fit-content;
    max-width: 100%;
    font-size: var(--text-sm);
    line-height: var(--leading);
    list-style: none;
    cursor: pointer;
  }

  .more__summary::-webkit-details-marker {
    display: none;
  }

  .more__summary:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
    border-radius: var(--radius-sm);
  }

  .more__summary > :global(.icon) {
    flex: 0 0 auto;
    align-self: flex-start;
    margin-top: calc((1lh - var(--icon-sm)) / 2);
    color: var(--fg-muted);
  }

  .more[open] .more__summary > :global(.icon) {
    rotate: 90deg;
  }

  .more__label {
    flex: 0 0 auto;
    font-weight: var(--weight-semibold);
  }

  .more__body {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    margin-top: var(--space-3);
  }

  /* Read-only recap of what the selected profile launches: the fields it
     replaces are not rendered while it is shown. */
  .profile-summary {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .profile-summary-warning {
    color: var(--fg-default);
  }
</style>
