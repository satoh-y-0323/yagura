<script context="module" lang="ts">
  let instanceCount = 0;

  /** The field a refused submission is tied to; `null` ties it to none. */
  type FailedField = 'cwd' | 'name' | 'command' | 'role' | null;
</script>

<script lang="ts">
  import { tick } from 'svelte';

  import { commandFailureOf } from '../command-failure-model';
  import type { UiText } from '../display/ui-text';
  import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
  import {
    launchOptionAxes,
    mappedLaunchOptionValues,
    roleOpenRequest,
    type RoleChoice,
  } from '../profile/launch-profile-choices';
  import { buttons, errors, forms } from '../ui-messages';
  import { describeWindowOpenFailure, openFailureField } from '../window-open-failure-model';
  import type {
    DetectionChoice,
    OpenFolderCard,
    OpenWindowSubmission,
    ProfileOption,
  } from './add-window-dialog-types';
  import Icon from './Icon.svelte';
  import LaunchOptionFields from './LaunchOptionFields.svelte';
  import ModalDialog from './ModalDialog.svelte';
  import ProfileChoiceList from './ProfileChoiceList.svelte';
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
  /**
   * Reports that the user edited a value only this dialog holds: the Custom
   * command or the window name. The caller counts it as the opening's input,
   * which a reloaded profile list must not overwrite.
   */
  export let onFieldEdit: () => void;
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
  const cwdId = `${idPrefix}cwd`;
  const nameId = `${idPrefix}name`;
  const cwdErrorId = `${idPrefix}cwd-error`;
  const nameErrorId = `${idPrefix}name-error`;
  const roleId = `${idPrefix}role`;
  const roleErrorId = `${idPrefix}role-error`;
  const commandId = `${idPrefix}command`;
  const commandErrorId = `${idPrefix}command-error`;
  const commandHelpId = `${idPrefix}command-help`;
  const foldersLabelId = `${idPrefix}folders`;

  let commandInput = '';
  let nameInput = '';
  let isSubmitting = false;
  let advancedOpen = false;
  /** Why the last submission failed, and the field it belongs to; `null` names no field. */
  let failure: { field: FailedField; line: UiText | DisplayLine } | null = null;
  let profileList: { focusSelected: () => void } | undefined;
  let commandField: HTMLTextAreaElement | null = null;
  let cwdField: HTMLInputElement | null = null;
  let nameField: HTMLInputElement | null = null;
  let roleField: HTMLSelectElement | null = null;
  let form: HTMLFormElement | null = null;

  /** The profile the selection names, `null` while Custom is selected. */
  $: selectedProfile = profileOptions.find((entry) => entry.id === profileValue) ?? null;
  $: cwdFailure = failure?.field === 'cwd' ? failure.line : null;
  $: nameFailure = failure?.field === 'name' ? failure.line : null;
  $: commandFailure = failure?.field === 'command' ? failure.line : null;
  $: roleFailure = failure?.field === 'role' ? failure.line : null;
  $: formFailure = failure !== null && failure.field === null ? failure.line : null;
  // What the daemon names an unnamed window: the profile's own name, else nothing it can be told.
  $: namePlaceholder = selectedProfile?.displayName ?? forms.namePlaceholder;

  // Every opening starts with the folded section closed.
  $: if (isOpen) {
    advancedOpen = false;
  }

  /**
   * The single route all three dismissals (✕, Cancel, Escape/backdrop via
   * ModalDialog) go through before `onCancel` asks the parent to close, so a
   * submission in flight can be guarded once instead of per
   * control: `onSubmit` already reached the daemon by the time
   * this could run, so closing early would abandon the window it opens
   * without telling the user, or a failure with nowhere left to show
   * it. Guarding here keeps the dialog open until that settles.
   * Dismissing discards what was typed, so the next open starts
   * from a blank form; a failed submission keeps the dialog open instead,
   * leaving the input to be corrected.
   */
  function handleCancel(): void {
    if (isSubmitting) {
      return;
    }
    failure = null;
    commandInput = '';
    nameInput = '';
    onCancel();
  }

  /**
   * What the form submits: the selected profile, which the daemon expands
   * into a command of its own, or the Custom form's argument vector.
   *
   * A blank directory or name is left out: the core tells "not provided"
   * apart from an empty value, and validates both. `null` means the Custom
   * form has no command yet, the one refusal this dialog makes by itself.
   */
  function buildSubmission(): OpenWindowSubmission | null {
    const cwd = cwdValue || undefined;
    const name = nameInput.trim() || undefined;
    if (profileValue !== '' && roleValue !== '') {
      // What was entered below wins over the role's own; the role then gives the prompt only.
      const request = roleOpenRequest(
        roleValue,
        { profile: profileValue, model: modelValue, effort: effortValue },
        profileOptions
      );
      return {
        kind: 'profile',
        profile: request.profile,
        cwd,
        name,
        model: request.model,
        effort: request.effort,
        role: request.role,
      };
    }
    if (profileValue !== '') {
      // A field is sent only for an axis the profile maps and can take here,
      // and only when it holds text: a value typed then hidden or disabled by
      // switching profiles must not slip into a launch that no longer offers it.
      const mapped = mappedLaunchOptionValues(profileOptions, profileValue, {
        model: modelValue,
        effort: effortValue,
      });
      const model = mapped.model !== '' ? mapped.model : undefined;
      const effort = mapped.effort !== '' ? mapped.effort : undefined;
      return { kind: 'profile', profile: profileValue, cwd, name, model, effort, role: undefined };
    }
    // One line is one token, so a path containing spaces needs no quoting.
    const tokens = commandInput
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line !== '');
    return tokens.length === 0 ? null : { kind: 'custom', tokens, cwd, name };
  }

  // The only guard against a second submission: every control stays usable
  // while one is in flight, and an implicit submit from a field lands here too.
  async function handleSubmit(): Promise<void> {
    if (isSubmitting) {
      return;
    }
    onSubmitAttempt();
    failure = null;
    const submission = buildSubmission();
    if (submission === null) {
      failure = { field: 'command', line: errors.missingCommand };
      await focusFailedField('command');
      return;
    }

    isSubmitting = true;
    try {
      await onSubmit(submission);
      commandInput = '';
      nameInput = '';
    } catch (error) {
      const refused = commandFailureOf(error);
      failure = {
        field: openFailureField(refused),
        line: describeWindowOpenFailure(errors.openWindowFailed, refused),
      };
    } finally {
      isSubmitting = false;
    }
    if (failure !== null) {
      await focusFailedField(failure.field);
    }
  }

  /** Moves focus to the field a refusal names; with no field, focus stays where the user submitted from. */
  async function focusFailedField(field: FailedField): Promise<void> {
    if (field === null) {
      return;
    }
    await tick();
    const target =
      field === 'cwd'
        ? cwdField
        : field === 'name'
          ? nameField
          : field === 'role'
            ? roleField
            : commandField;
    target?.focus();
  }

  // A radio group is entered at its chosen row, which a static autofocus cannot
  // name, so the first field takes focus once the dialog shows its values.
  function focusFirstField(): void {
    if (profileValue === '') {
      commandField?.focus();
    } else {
      profileList?.focusSelected();
    }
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
      focusFirstField();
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
  maxWidth="560px"
  onCancel={handleCancel}
  onOpened={focusFirstField}
>
  <form class="dialog-content" bind:this={form} on:submit|preventDefault={handleSubmit}>
    {#if warning}
      <div class="dialog-notice" role="alert">
        <Icon name="triangle-exclamation-point" size="sm" />
        <span>{warning}</span>
      </div>
    {/if}

    {#if profileWarning}
      <div class="dialog-notice" role="alert">
        <Icon name="triangle-exclamation-point" size="sm" />
        <span>{profileWarning}</span>
      </div>
    {/if}

    {#if roleWarning}
      <div class="dialog-notice" role="alert">
        <Icon name="triangle-exclamation-point" size="sm" />
        <span>{roleWarning}</span>
      </div>
    {/if}

    {#if roleOptions.length > 0}
      <div class="dialog-field">
        <label class="dialog-label" for={roleId}>{forms.roleLabel}</label>
        <select
          id={roleId}
          bind:this={roleField}
          value={roleValue}
          on:change={(event) => onRoleChange(selectedValue(event))}
          aria-invalid={roleFailure !== null ? 'true' : undefined}
          aria-describedby={roleFailure !== null ? roleErrorId : undefined}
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
      </div>
    {/if}

    <ProfileChoiceList
      bind:this={profileList}
      {profileOptions}
      {profileValue}
      {onProfileChange}
      customLabel={forms.customCommand}
      roleChosen={roleValue !== ''}
    />

    {#if profileValue !== ''}
      <!-- A profile without model or effort leaves no empty row in the form's gap. -->
      {#if launchOptionAxes(profileOptions, profileValue).length > 0}
        <div class="launch-options">
          <LaunchOptionFields
            {profileOptions}
            {profileValue}
            {modelValue}
            {onModelChange}
            {effortValue}
            {onEffortChange}
          />
        </div>
      {/if}
    {:else}
      <!-- A wrapping label would fold the error into the field's name as well as its description. -->
      <div class="dialog-field">
        <label class="dialog-label" for={commandId}>{forms.commandLabel}</label>
        <textarea
          id={commandId}
          class="dialog-input form-textarea"
          placeholder={forms.commandPlaceholder}
          bind:this={commandField}
          bind:value={commandInput}
          on:input={onFieldEdit}
          aria-invalid={commandFailure !== null ? 'true' : undefined}
          aria-describedby={commandFailure !== null
            ? `${commandErrorId} ${commandHelpId}`
            : commandHelpId}
          spellcheck="false"
          rows="3"></textarea>
        {#if commandFailure !== null}
          <span class="field-error" id={commandErrorId} role="alert">
            <Icon name="circle-exclamation-point" size="sm" />
            <span>{commandFailure}</span>
          </span>
        {/if}
        <span class="form-help" id={commandHelpId}>{forms.commandHelp}</span>
      </div>
    {/if}

    {#if roleValue !== ''}
      <span class="form-help">{forms.roleFilledHint(sanitizeForDisplay(roleValue))}</span>
    {/if}

    <div class="dialog-field">
      <label class="dialog-label" for={cwdId}>{forms.cwdLabel}</label>
      <div class="cwd-row">
        <input
          id={cwdId}
          type="text"
          class="dialog-input form-mono"
          placeholder={forms.cwdPlaceholder}
          bind:this={cwdField}
          value={cwdValue}
          on:input={(event) => onCwdChange(enteredText(event))}
          aria-invalid={cwdFailure !== null ? 'true' : undefined}
          aria-describedby={cwdFailure !== null ? cwdErrorId : undefined}
          spellcheck="false"
        />
        <button type="button" class="btn btn-secondary" on:click={() => onBrowse()}>
          {forms.browseButton}
        </button>
      </div>
      {#if cwdFailure !== null}
        <span class="field-error" id={cwdErrorId} role="alert">
          <Icon name="circle-exclamation-point" size="sm" />
          <span>{cwdFailure}</span>
        </span>
      {/if}
      <span class="form-help">{forms.folderDropAlternative}</span>
      {#if isDropTarget}
        <div class="folder-drop-hint">{forms.folderDropHint}</div>
      {/if}
    </div>

    {#if openFolders.length > 0}
      <div class="dialog-field" role="group" aria-labelledby={foldersLabelId}>
        <span class="dialog-label" id={foldersLabelId}>{forms.openFoldersLabel}</span>
        <div class="open-folders">
          {#each openFolders as card (card.cwd)}
            <button
              type="button"
              class="open-folder"
              use:tooltip={{ text: card.path, announcedElsewhere: true }}
              on:click={() => onCwdChange(card.cwd)}
            >
              <span class="open-folder__name">
                <Icon name="folder" size="sm" />
                <span>{card.name}</span>
              </span>
              <span class="open-folder__path">{card.path}</span>
            </button>
          {/each}
        </div>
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
        bind:value={nameInput}
        on:input={onFieldEdit}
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

    <details class="advanced" bind:open={advancedOpen}>
      <summary class="advanced__summary">
        <Icon name="chevron-right" size="sm" />
        {forms.advancedLabel}
      </summary>
      <div class="advanced__body">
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
          <label class="dialog-field">
            <span class="dialog-label">
              {forms.detectionLabel}
              <span class="form-optional">{forms.optionalSuffix}</span>
            </span>
            <select
              class="detection-select"
              value={detectionValue}
              on:change={(event) => onDetectionChange(selectedValue(event))}
              on:focus={onLoadDetections}
            >
              <option value="">{forms.detectionDefaultOption}</option>
              {#each detectionOptions as option (option.name)}
                <option value={option.name}>{option.displayName}</option>
              {/each}
            </select>
          </label>
        {/if}
      </div>
    </details>

    {#if formFailure !== null}
      <div class="form-error" role="alert">{formFailure}</div>
    {/if}
    <div class="dialog-actions">
      <button type="button" class="btn btn-secondary" on:click={handleCancel}>
        {buttons.cancel}
      </button>
      <!-- Not disabled: the button keeps the focus that pressed it, and handleSubmit refuses a second press. -->
      <button
        type="submit"
        class="btn btn-primary"
        aria-disabled={isSubmitting ? 'true' : undefined}
      >
        {buttons.openWindow}
      </button>
    </div>
  </form>
</ModalDialog>

<style>
  .dialog-notice {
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

  .dialog-notice :global(.icon) {
    margin-top: calc((1lh - var(--icon-md)) / 2);
    color: var(--fg-default);
  }

  /* Model and effort side by side; one column when the dialog is narrow. */
  .launch-options {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: var(--space-3);
  }

  .cwd-row {
    display: flex;
    gap: var(--space-2);
  }

  .cwd-row .dialog-input {
    flex: 1 1 auto;
    min-width: 0;
  }

  .form-mono {
    font-family: var(--font-mono);
  }

  .field-error {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    color: var(--danger);
    font-size: var(--text-xs);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .field-error :global(.icon) {
    margin-top: calc((1lh - var(--icon-md)) / 2);
  }

  /* No tinted fill: a tint needs color-mix() or a new token, and color-mix()
     is avoided for webview support. The dashed border marks the drop target. */
  .folder-drop-hint {
    padding: var(--space-1) var(--space-2);
    border: var(--line-width) dashed var(--accent);
    border-radius: var(--radius-sm);
    color: var(--accent);
    font-size: var(--text-xs);
  }

  .open-folders {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .open-folder {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    max-width: 100%;
    padding: var(--space-1) var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-control);
    color: var(--fg-default);
    font-family: inherit;
    text-align: left;
    cursor: pointer;
  }

  .open-folder:hover {
    background-color: var(--bg-control-strong);
  }

  .open-folder:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .open-folder__name {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
  }

  .open-folder__name :global(.icon) {
    color: var(--fg-muted);
  }

  .open-folder__path {
    max-width: 220px;
    overflow: hidden;
    color: var(--fg-muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .form-textarea {
    resize: vertical;
    font-family: var(--font-mono);
    min-height: 80px;
  }

  .form-help {
    display: block;
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .advanced {
    border-top: var(--line-width) solid var(--line);
    padding-top: var(--space-3);
  }

  .advanced__summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: fit-content;
    color: var(--fg-muted);
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    list-style: none;
    cursor: pointer;
  }

  .advanced__summary::-webkit-details-marker {
    display: none;
  }

  .advanced__summary:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
    border-radius: var(--radius-sm);
  }

  .advanced[open] .advanced__summary :global(.icon) {
    rotate: 90deg;
  }

  .advanced__body {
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
