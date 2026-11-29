<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The model / effort fields for each axis the chosen profile maps. It holds
   * no state of its own; every edit is reported through the callbacks.
   */
  import { launchOptionAxes, launchOptionLimit } from '../profile/launch-profile-choices';
  import type { UiText } from '../display/ui-text';
  import { forms } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';

  /** The launch profiles on offer, which decide the axes and their limits. */
  export let profileOptions: ProfileOption[] = [];
  /** The profile id currently chosen, held by the caller. */
  export let profileValue: string = '';
  /** The `model` text currently entered, held by the caller. */
  export let modelValue: string = '';
  /** Reports new `model` text back to the caller. */
  export let onModelChange: (value: string) => void;
  /** The `effort` text currently entered, held by the caller. */
  export let effortValue: string = '';
  /** Reports new `effort` text back to the caller. */
  export let onEffortChange: (value: string) => void;
  /** Whether the fields are disabled. */
  export let disabled: boolean = false;

  // Fields repeat per row and per card, so each datalist id must be unique on the page.
  instanceCount += 1;
  const listPrefix = `launch-option-${String(instanceCount)}-`;

  function labelOf(key: 'model' | 'effort'): UiText {
    return key === 'model' ? forms.modelLabel : forms.effortLabel;
  }

  function valueOf(key: 'model' | 'effort', model: string, effort: string): string {
    return key === 'model' ? model : effort;
  }

  function reportText(key: 'model' | 'effort', event: Event): void {
    const target = event.currentTarget;
    const text = target instanceof HTMLInputElement ? target.value : '';
    if (key === 'model') {
      onModelChange(text);
    } else {
      onEffortChange(text);
    }
  }
</script>

<div class="launch-option-fields">
  {#each launchOptionAxes(profileOptions, profileValue) as axis (axis.key)}
    {@const limit = launchOptionLimit(profileOptions, profileValue, axis.key)}
    <label class="dialog-field">
      <span class="dialog-label">
        {labelOf(axis.key)}
        <span class="form-optional">{forms.optionalSuffix}</span>
      </span>
      <input
        type="text"
        class="dialog-input"
        list={listPrefix + axis.key}
        value={limit === null ? valueOf(axis.key, modelValue, effortValue) : ''}
        on:input={(event) => reportText(axis.key, event)}
        disabled={disabled || limit !== null}
        spellcheck="false"
      />
      <datalist id={listPrefix + axis.key}>
        {#each axis.aliases as entry (entry.alias)}
          <option value={entry.alias}>{entry.displayAlias} — {entry.displayValue}</option>
        {/each}
      </datalist>
      {#if limit !== null}
        <span class="launch-option-limit">
          {limit.reason}
          {#if limit.guidance !== null}{limit.guidance.text}{/if}
        </span>
      {/if}
    </label>
  {/each}
</div>

<style>
  /* The fields sit directly in the caller's own layout, as if written there. */
  .launch-option-fields {
    display: contents;
  }

  .form-optional {
    font-size: var(--font-size-xs);
    font-weight: 400;
    color: var(--color-text-secondary);
  }

  .launch-option-limit {
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
    overflow-wrap: anywhere;
  }

  .dialog-input:disabled {
    opacity: 0.6;
    cursor: not-allowed;
  }
</style>
