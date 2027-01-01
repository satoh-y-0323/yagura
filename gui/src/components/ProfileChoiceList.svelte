<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The launch profiles as radios side by side, then the Custom command. A
   * profile that cannot be chosen says why in visible text and is disabled,
   * unless it is the chosen one: that one keeps its focus (`aria-disabled`).
   * It holds no state of its own; a choice is reported through the callback.
   */
  import type { UiText } from '../display/ui-text';
  import {
    customRoleBlock,
    profileChoices,
    profileRoleBlock,
    unavailableText,
    type ProfileBlock,
  } from '../profile/launch-profile-choices';
  import { forms } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';
  import { tooltip } from './tooltip';

  keepFocus();

  /** The launch profiles to offer, in the order they are shown. */
  export let profileOptions: ProfileOption[] = [];
  /** The profile id currently chosen, held by the caller; `''` is Custom. */
  export let profileValue: string = '';
  /** Reports a new choice back to the caller. */
  export let onProfileChange: (value: string) => void;
  /** The label of the trailing Custom choice, `null` to offer none. */
  export let customLabel: UiText | null;
  /** What the choice is of. */
  export let legend: UiText = forms.profileLegend;
  /** Whether a role is chosen, which leaves out the profiles and the Custom choice that cannot take one. */
  export let roleChosen: boolean = false;
  /** Why the caller cannot take the profile of that id, besides what the profile itself says. */
  export let blockOf: ((profileId: string) => ProfileBlock | null) | null = null;

  instanceCount += 1;
  const groupName = `profile-choice-${String(instanceCount)}`;

  let fieldset: HTMLFieldSetElement | null = null;

  /** Moves focus to the chosen radio, the entry point of a radio group. */
  export function focusSelected(): void {
    fieldset?.querySelector<HTMLInputElement>('input[type="radio"]:checked')?.focus();
  }
</script>

<fieldset class="profile-choice-list" bind:this={fieldset}>
  <legend class="dialog-label profile-choice-list__legend">{legend}</legend>
  <div class="profile-choice-list__choices">
    {#each profileChoices(profileOptions, profileValue) as choice, index (choice.id)}
      {@const why = unavailableText(
        choice.unavailableKind,
        choice.reason,
        forms.profileUnavailableShort
      )}
      {@const isChosen = choice.id === profileValue}
      {@const whyId = `${groupName}-why-${index}`}
      {@const block =
        (roleChosen ? profileRoleBlock(profileOptions, choice.id) : null) ??
        (why === null ? blockOf?.(choice.id) : null) ??
        null}
      {@const blocked = !choice.available || block !== null}
      <label
        class="profile-choice"
        class:is-selected={choice.id === profileValue}
        class:is-unavailable={blocked}
        use:tooltip={block === null ? undefined : { text: block.why }}
      >
        <input
          type="radio"
          name={groupName}
          value={choice.id}
          checked={isChosen}
          disabled={blocked && !isChosen}
          aria-disabled={blocked && isChosen ? 'true' : undefined}
          aria-describedby={why === null && block === null ? undefined : whyId}
          on:change={() => onProfileChange(choice.id)}
        />
        <span class="profile-choice__name">{choice.displayName}</span>
        {#if why !== null || block !== null}
          <span id={whyId} class="profile-choice__why">
            <Icon name="triangle-exclamation-point" size="sm" />
            {block?.short ?? why}
          </span>
        {/if}
      </label>
    {/each}
    {#if customLabel !== null}
      <label
        class="profile-choice"
        class:is-selected={profileValue === ''}
        class:is-unavailable={roleChosen}
      >
        <input
          type="radio"
          name={groupName}
          value=""
          checked={profileValue === ''}
          disabled={roleChosen && profileValue !== ''}
          aria-disabled={roleChosen && profileValue === '' ? 'true' : undefined}
          aria-describedby={roleChosen ? `${groupName}-custom-why` : undefined}
          on:change={() => onProfileChange('')}
        />
        <span class="profile-choice__name">{customLabel}</span>
        {#if roleChosen}
          <span id={`${groupName}-custom-why`} class="profile-choice__why">
            <Icon name="triangle-exclamation-point" size="sm" />
            {customRoleBlock()}
          </span>
        {/if}
      </label>
    {/if}
  </div>
</fieldset>

<style>
  .profile-choice-list {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: none;
  }

  /* Floated, so it is laid out as an ordinary box. WebKitGTK can count a legend's own height
     twice until the next layout, which then moves the choices from under a press. */
  .profile-choice-list__legend {
    float: left;
    width: 100%;
    padding: 0;
    margin-bottom: var(--space-1);
  }

  .profile-choice-list__choices {
    clear: both;
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .profile-choice {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    max-width: 100%;
    min-height: var(--button-height);
    padding: var(--space-1) var(--space-3);
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
    cursor: pointer;
  }

  .profile-choice:hover:not(.is-unavailable) {
    background-color: var(--bg-control);
  }

  .profile-choice.is-selected {
    border-color: var(--accent);
    background-color: var(--bg-control);
  }

  /* Dashed as every control that cannot act now is, so it is told by shape too. */
  .profile-choice.is-unavailable {
    border-style: dashed;
    color: var(--fg-muted);
    cursor: not-allowed;
  }

  .profile-choice input {
    flex: 0 0 auto;
    margin: 0;
    accent-color: var(--accent);
  }

  .profile-choice input:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .profile-choice__name {
    min-width: 0;
    font-weight: var(--weight-medium);
    overflow-wrap: anywhere;
  }

  .profile-choice__why {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .profile-choice__why :global(.icon) {
    flex: 0 0 auto;
  }
</style>
