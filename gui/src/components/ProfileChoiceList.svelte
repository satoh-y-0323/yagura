<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The launch profiles as one radio per row, then the Custom command row. A
   * profile that cannot be chosen says why in visible text and is disabled,
   * unless it is the chosen one: that one keeps its focus (`aria-disabled`).
   * It holds no state of its own; a choice is reported through the callback.
   */
  import type { UiText } from '../display/ui-text';
  import { profileChoices, unavailableText } from '../profile/launch-profile-choices';
  import { forms } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** The launch profiles to offer, in the order they are shown. */
  export let profileOptions: ProfileOption[] = [];
  /** The profile id currently chosen, held by the caller; `''` is the Custom row. */
  export let profileValue: string = '';
  /** Reports a new choice back to the caller. */
  export let onProfileChange: (value: string) => void;
  /** The label of the trailing Custom row. */
  export let customLabel: UiText;

  instanceCount += 1;
  const groupName = `profile-choice-${String(instanceCount)}`;

  let fieldset: HTMLFieldSetElement | null = null;

  /** Moves focus to the chosen row, the entry point of a radio group. */
  export function focusSelected(): void {
    fieldset?.querySelector<HTMLInputElement>('input[type="radio"]:checked')?.focus();
  }
</script>

<fieldset class="profile-choice-list" bind:this={fieldset}>
  <legend class="dialog-label profile-choice-list__legend">{forms.profileLegend}</legend>
  <div class="profile-choice-list__rows">
    {#each profileChoices(profileOptions, profileValue) as choice, index (choice.id)}
      {@const why = unavailableText(
        choice.unavailableKind,
        choice.reason,
        forms.profileUnavailableShort
      )}
      {@const isChosen = choice.id === profileValue}
      {@const whyId = `${groupName}-why-${index}`}
      <label
        class="profile-choice"
        class:is-selected={choice.id === profileValue}
        class:is-unavailable={!choice.available}
      >
        <input
          type="radio"
          name={groupName}
          value={choice.id}
          checked={isChosen}
          disabled={!choice.available && !isChosen}
          aria-disabled={!choice.available && isChosen ? 'true' : undefined}
          aria-describedby={why === null ? undefined : whyId}
          on:change={() => onProfileChange(choice.id)}
        />
        <span class="profile-choice__name">{choice.displayName}</span>
        {#if why !== null}
          <span id={whyId} class="profile-choice__why">
            <Icon name="triangle-exclamation-point" size="sm" />
            {why}
          </span>
        {/if}
      </label>
    {/each}
    <label class="profile-choice profile-choice--custom" class:is-selected={profileValue === ''}>
      <input
        type="radio"
        name={groupName}
        value=""
        checked={profileValue === ''}
        on:change={() => onProfileChange('')}
      />
      <span class="profile-choice__name">{customLabel}</span>
    </label>
  </div>
</fieldset>

<style>
  .profile-choice-list {
    --profile-row-height: 32px;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: none;
  }

  .profile-choice-list__legend {
    padding: 0;
    margin-bottom: var(--space-1);
  }

  /* Six rows show at most; the rest scroll inside the frame. */
  .profile-choice-list__rows {
    display: flex;
    flex-direction: column;
    gap: var(--space-0_5);
    max-height: calc(
      6 * var(--profile-row-height) + 5 * var(--space-0_5) + 2 * var(--space-1) + 2 *
        var(--line-width)
    );
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: var(--space-1);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
  }

  .profile-choice {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    min-height: var(--profile-row-height);
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    cursor: pointer;
  }

  .profile-choice:hover:not(.is-unavailable) {
    background-color: var(--bg-hover);
  }

  .profile-choice.is-selected {
    background-color: var(--bg-selected);
  }

  .profile-choice.is-unavailable {
    color: var(--fg-faint);
    cursor: not-allowed;
  }

  .profile-choice input {
    flex: 0 0 auto;
    margin: 0;
    accent-color: var(--accent);
  }

  .profile-choice input:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .profile-choice__name {
    min-width: 0;
    font-weight: var(--weight-medium);
    overflow-wrap: anywhere;
  }

  .profile-choice--custom .profile-choice__name {
    color: var(--fg-muted);
  }

  .profile-choice__why {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    margin-left: auto;
    min-width: 0;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    text-align: right;
    overflow-wrap: anywhere;
  }

  .profile-choice__why :global(.icon) {
    color: var(--st-approval);
  }
</style>
