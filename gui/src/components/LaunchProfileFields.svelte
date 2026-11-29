<script lang="ts">
  /**
   * The launch-profile picker: a profile chosen from the daemon's profile
   * list, and a model / effort field for each axis that profile maps. It holds
   * no state of its own; every edit is reported through the callbacks.
   */
  import { profileChoiceLabel, profileChoices } from '../profile/launch-profile-choices';
  import type { UiText } from '../display/ui-text';
  import { forms } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';
  import LaunchOptionFields from './LaunchOptionFields.svelte';

  /** The launch profiles to offer, in the order they are shown. */
  export let profileOptions: ProfileOption[] = [];
  /** The profile id currently chosen, held by the caller. */
  export let profileValue: string = '';
  /** Reports a new profile choice back to the caller. */
  export let onProfileChange: (value: string) => void;
  /** The `model` text currently entered, held by the caller. */
  export let modelValue: string = '';
  /** Reports new `model` text back to the caller. */
  export let onModelChange: (value: string) => void;
  /** The `effort` text currently entered, held by the caller. */
  export let effortValue: string = '';
  /** Reports new `effort` text back to the caller. */
  export let onEffortChange: (value: string) => void;
  /** The label of a trailing `value=""` option; `null` offers none. */
  export let customOptionLabel: UiText | null = null;
  /** Asks the caller to refresh `profileOptions`. */
  export let onLoadProfiles: () => void = () => undefined;
  /** Whether the fields are disabled. */
  export let disabled: boolean = false;

  function selectedValue(event: Event): string {
    const target = event.currentTarget;
    return target instanceof HTMLSelectElement ? target.value : '';
  }
</script>

<div class="launch-profile-fields">
  <label class="dialog-field">
    <span class="dialog-label">{forms.profileLabel}</span>
    <select
      class="profile-select"
      value={profileValue}
      on:change={(event) => onProfileChange(selectedValue(event))}
      on:focus={onLoadProfiles}
      {disabled}
    >
      {#each profileChoices(profileOptions, profileValue) as choice (choice.id)}
        <option value={choice.id} disabled={!choice.available}>
          {profileChoiceLabel(choice)}
        </option>
      {/each}
      {#if customOptionLabel !== null}
        <option value="">{customOptionLabel}</option>
      {/if}
    </select>
  </label>
  <LaunchOptionFields
    {profileOptions}
    {profileValue}
    {modelValue}
    {onModelChange}
    {effortValue}
    {onEffortChange}
    {disabled}
  />
</div>

<style>
  /* The fields sit directly in the caller's own layout, as if written there. */
  .launch-profile-fields {
    display: contents;
  }

  /* Left otherwise unstyled: a native select draws itself from the
     `color-scheme` the tokens set, which is what keeps it legible. */
  .profile-select {
    font-size: var(--font-size-sm);
  }

  .profile-select:disabled {
    opacity: 0.6;
    cursor: not-allowed;
  }
</style>
