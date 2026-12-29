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
  import type { DisplayLine } from '../display/untrusted-text';
  import { forms } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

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

  /** Why the value of one field was refused, `null` when none was. */
  export let failure: { key: 'model' | 'effort'; line: UiText | DisplayLine } | null = null;

  let fields: HTMLElement | null = null;

  /** Moves focus to the field of `key`; does nothing when the chosen profile has none. */
  export function focusField(key: 'model' | 'effort'): void {
    fields?.querySelector<HTMLInputElement>(`[data-focus-part="${key}"]`)?.focus();
  }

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

<div class="launch-option-fields" bind:this={fields}>
  {#each launchOptionAxes(profileOptions, profileValue) as axis (axis.key)}
    {@const limit = launchOptionLimit(profileOptions, profileValue, axis.key)}
    {@const refusal = failure?.key === axis.key ? failure.line : null}
    {@const fieldId = listPrefix + axis.key}
    <!-- A wrapping label would fold the error into the field's name as well as its description. -->
    <div class="dialog-field">
      <label class="dialog-label" for={fieldId}>
        {labelOf(axis.key)}
        <span class="form-optional">{forms.optionalSuffix}</span>
      </label>
      <input
        id={fieldId}
        type="text"
        class="dialog-input"
        data-focus-part={axis.key}
        list={`${fieldId}-list`}
        value={limit === null ? valueOf(axis.key, modelValue, effortValue) : ''}
        on:input={(event) => reportText(axis.key, event)}
        readonly={limit !== null}
        aria-invalid={refusal !== null ? 'true' : undefined}
        aria-describedby={refusal !== null
          ? `${fieldId}-error`
          : limit !== null
            ? `${fieldId}-limit`
            : undefined}
        spellcheck="false"
      />
      <datalist id={`${fieldId}-list`}>
        {#each axis.aliases as entry (entry.alias)}
          <option value={entry.alias}>{entry.displayAlias} — {entry.displayValue}</option>
        {/each}
      </datalist>
      {#if refusal !== null}
        <span id="{fieldId}-error" class="field-error" role="alert">
          <Icon name="circle-exclamation-point" size="sm" />
          <span>{refusal}</span>
        </span>
      {/if}
      {#if limit !== null}
        <span id="{fieldId}-limit" class="launch-option-limit">
          {limit.reason}
          {#if limit.guidance !== null}{limit.guidance.text}{/if}
        </span>
      {/if}
    </div>
  {/each}
</div>

<style>
  /* The fields sit directly in the caller's own layout, as if written there. */
  .launch-option-fields {
    display: contents;
  }

  .launch-option-limit {
    font-size: var(--text-xs);
    color: var(--fg-muted);
    overflow-wrap: anywhere;
  }
</style>
