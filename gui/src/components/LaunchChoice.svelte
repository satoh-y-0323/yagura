<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * What a new window needs: its CLI, the command when that is Custom, and its
   * folder, each with why it was refused. The New window dialog and the screen
   * shown while no window is open are both made of it. It holds no value of its
   * own; it stands in a form, whose gap sets its fields apart.
   */
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import { hostKeyboardPlatform } from '../keymap/keyboard-platform';
  import { forms } from '../ui-messages';
  import type { OpenRefusal } from '../window-open-failure-model';
  import type { ProfileOption } from './add-window-dialog-types';
  import Icon from './Icon.svelte';
  import ProfileChoiceList from './ProfileChoiceList.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** The launch profiles to offer, in the order they are shown. */
  export let profileOptions: ProfileOption[];
  /** The launch profile currently picked; `''` is Custom. */
  export let profileValue: string;
  export let onProfileChange: (value: string) => void;
  /** Whether a role is chosen, which leaves out the choices that cannot take one. */
  export let roleChosen: boolean = false;
  /** The Custom command, one token per line. */
  export let commandValue: string;
  export let onCommandChange: (value: string) => void;
  export let cwdValue: string;
  export let onCwdChange: (value: string) => void;
  /** Asks the caller to run the native folder picker. */
  export let onBrowse: () => void;
  /** Whether a folder is being dragged over the window right now, to be dropped here. */
  export let isDropTarget: boolean;
  /** Why the last submission was refused; told here only under a field that is here. */
  export let refusal: OpenRefusal | null;

  instanceCount += 1;
  const idPrefix = `launch-choice-${String(instanceCount)}-`;
  const commandId = `${idPrefix}command`;
  const commandErrorId = `${idPrefix}command-error`;
  const commandHelpId = `${idPrefix}command-help`;
  const cwdId = `${idPrefix}cwd`;
  const cwdErrorId = `${idPrefix}cwd-error`;
  const cwdHelpId = `${idPrefix}cwd-help`;

  let profileList: { focusSelected: () => void } | undefined;
  let commandField: HTMLTextAreaElement | null = null;
  let cwdField: HTMLInputElement | null = null;

  let commandFailure: UiText | DisplayLine | null;
  $: commandFailure = refusal?.field === 'command' ? refusal.line : null;
  let cwdFailure: UiText | DisplayLine | null;
  $: cwdFailure = refusal?.field === 'cwd' ? refusal.line : null;

  /**
   * Moves focus to where the form starts: the chosen CLI, which a static
   * autofocus cannot name, or the command once Custom is chosen.
   */
  export function focusFirst(): void {
    if (profileValue === '') {
      commandField?.focus();
    } else {
      profileList?.focusSelected();
    }
  }

  export function focusField(field: 'command' | 'cwd'): void {
    (field === 'command' ? commandField : cwdField)?.focus();
  }

  /** The text the field now holds, `''` when the event has no field behind it. */
  function enteredText(event: Event): string {
    const target = event.currentTarget;
    return target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement
      ? target.value
      : '';
  }
</script>

<ProfileChoiceList
  bind:this={profileList}
  {profileOptions}
  {profileValue}
  {onProfileChange}
  customLabel={forms.customCommand}
  {roleChosen}
/>

{#if profileValue === ''}
  <!-- A wrapping label would fold the error into the field's name as well as its description. -->
  <div class="dialog-field">
    <label class="dialog-label" for={commandId}>{forms.commandLabel}</label>
    <textarea
      id={commandId}
      class="dialog-input form-textarea"
      placeholder={forms.commandPlaceholder}
      bind:this={commandField}
      value={commandValue}
      on:input={(event) => onCommandChange(enteredText(event))}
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

<div class="dialog-field">
  <label class="dialog-label" for={cwdId}>{forms.cwdLabel}</label>
  <div class="cwd-row">
    <input
      id={cwdId}
      type="text"
      class="dialog-input form-mono"
      placeholder={forms.cwdPlaceholder[hostKeyboardPlatform()]}
      bind:this={cwdField}
      value={cwdValue}
      on:input={(event) => onCwdChange(enteredText(event))}
      aria-invalid={cwdFailure !== null ? 'true' : undefined}
      aria-describedby={cwdFailure !== null ? `${cwdErrorId} ${cwdHelpId}` : cwdHelpId}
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
  <span class="form-help" id={cwdHelpId}>{forms.folderDropAlternative}</span>
  {#if isDropTarget}
    <div class="folder-drop-hint">{forms.folderDropHint}</div>
  {/if}
</div>

<style>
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

  /* No tinted fill: a tint needs color-mix() or a new token, and color-mix()
     is avoided for webview support. The dashed border marks the drop target. */
  .folder-drop-hint {
    padding: var(--space-1) var(--space-2);
    border: var(--line-width) dashed var(--accent);
    border-radius: var(--radius-sm);
    color: var(--accent);
    font-size: var(--text-xs);
  }

  .form-textarea {
    resize: vertical;
    font-family: var(--font-mono);
  }
</style>
