<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * One profile's details inside its Profiles row: every value in use with a
   * Shipped / Changed chip, the editor for this host's command and the
   * profile's Model aliases. No IPC: the shell reads and writes, holds the
   * drafts the editors make, and hands the results back here.
   */
  import type { ProfileOption } from './add-window-dialog-types';
  import type { UiText } from '../display/ui-text';
  import type { LaunchOptionAlias, ShippedModelProfiles } from '../ipc/model-boundary';
  import type { ProfileDetail } from '../ipc/profile-detail-boundary';
  import { editableProfiles, type ModelChoicesEntry } from '../profile/model-aliases-model';
  import {
    addKeyedRow,
    editKeyedRow,
    keyedValues,
    reloadRowsByPosition,
    removeKeyedRow,
    type KeyedRow,
  } from '../settings/keyed-rows';
  import { canSaveCommand, detailSections } from '../settings/profile-detail-model';
  import {
    argumentsDraftKey,
    draftValue,
    modelAliasesDraftKey,
    shownValue,
    type DiscardDraft,
    type PutDraft,
    type SettingsDrafts,
  } from '../settings/settings-drafts';
  import { buttons, settings } from '../ui-messages';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import ModelAliasesEditor from './ModelAliasesEditor.svelte';
  import UnsavedNotice from './UnsavedNotice.svelte';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let profileId: string;
  export let profileOptions: readonly ProfileOption[];
  export let detail: ProfileDetail | null;
  export let failure: UiText | null;
  export let platformName: UiText;
  export let isSavingCommand: boolean;
  export let commandFailure: UiText | null;
  export let onSaveCommand: (argv: string[]) => void;
  export let onResetCommand: () => void;
  export let onRetry: () => void;
  export let shippedModels: ShippedModelProfiles;
  export let modelChoices: ReadonlyMap<string, ModelChoicesEntry>;
  export let isSavingModelAliases: boolean;
  export let onSelectModelProfile: (profile: string) => void;
  export let onRefreshModelChoices: (profile: string) => void;
  export let onSaveModelAliases: (profile: string, aliases: LaunchOptionAlias[]) => void;
  export let drafts: SettingsDrafts;
  export let onPutDraft: PutDraft;
  export let onDiscardDraft: DiscardDraft;

  // Each argument keeps an id of its own, so removing one keeps the others' keys.
  let savedRows: readonly KeyedRow<string>[] = [];
  let rows: readonly KeyedRow<string>[] = [];
  let showEnvironment = false;

  const idPrefix = `profile-detail-${++instanceCount}`;
  const savingId = `${idPrefix}-saving`;
  const saveBlockId = `${idPrefix}-save-block`;
  const discardBlockId = `${idPrefix}-discard-block`;
  const resetBlockId = `${idPrefix}-reset-block`;

  $: argumentsKey = argumentsDraftKey(profileId);
  $: aliasesKey = modelAliasesDraftKey(profileId);
  $: savedRows = savedArgumentRows(detail);
  $: rows = shownValue(drafts, argumentsKey, savedRows);
  $: edited = keyedValues(rows);
  $: argumentsDraft = draftValue(drafts, argumentsKey);
  $: aliasesDraft = draftValue(drafts, aliasesKey);
  $: sections = detail === null ? null : detailSections(detail);
  $: saved = detail?.command.argv ?? [];
  $: shippedCommand = detail?.command.displayShipped ?? null;
  $: hasModelAliases = editableProfiles(profileOptions).some((profile) => profile.id === profileId);
  $: saveBlock = isSavingCommand
    ? settings.saving
    : argumentsDraft === null
      ? settings.noChangesToSave
      : !canSaveCommand(edited, saved)
        ? settings.argumentEmpty
        : null;
  $: discardBlock = isSavingCommand
    ? settings.saving
    : argumentsDraft === null
      ? settings.noChangesToDiscard
      : null;
  $: isSavingDrafts = isSavingCommand || isSavingModelAliases;
  $: unsavedBlock = isSavingDrafts
    ? settings.saving
    : argumentsDraft !== null && !canSaveCommand(edited, saved)
      ? settings.argumentEmpty
      : null;
  $: resetBlock = isSavingCommand
    ? settings.saving
    : detail?.command.changed === true
      ? null
      : settings.alreadyShippedCommand;

  // Reads the rows shown before the argv arrived, so a draft that ends on this
  // argv leaves every argument with the same value at its place under its key.
  function savedArgumentRows(current: ProfileDetail | null): readonly KeyedRow<string>[] {
    return current === null ? [] : reloadRowsByPosition(rows, current.command.argv);
  }

  function putRows(next: readonly KeyedRow<string>[]): void {
    onPutDraft(argumentsKey, next, savedRows);
  }

  // The notice ends every draft of the profile at once, each through its own editor's save.
  function saveDrafts(): void {
    if (argumentsDraft !== null) {
      onSaveCommand([...edited]);
    }
    if (aliasesDraft !== null) {
      onSaveModelAliases(profileId, [...aliasesDraft]);
    }
  }

  function discardDrafts(): void {
    onDiscardDraft(argumentsKey);
    onDiscardDraft(aliasesKey);
  }
</script>

<div class="profile-detail">
  {#if detail === null && failure === null}
    <p class="profile-detail__hint">{settings.profileDetailLoading}</p>
  {:else}
    {#if failure !== null}
      <div class="profile-detail__notice" role="status">
        <Icon name="circle-exclamation-point" size="sm" />
        <span>{failure}</span>
        <button
          type="button"
          class="btn btn-secondary profile-detail__retry"
          data-focus-part="retry"
          on:click={onRetry}>{buttons.retry}</button
        >
      </div>
    {/if}
    {#if detail !== null && sections !== null}
      {#if argumentsDraft !== null || aliasesDraft !== null}
        <UnsavedNotice
          text={settings.unsavedProfile}
          saveBlock={unsavedBlock}
          discardBlock={isSavingDrafts ? settings.saving : null}
          onSave={saveDrafts}
          onDiscard={discardDrafts}
        />
      {/if}
      <section class="profile-detail__section" data-focus-scope="command">
        <h4 class="profile-detail__heading">
          {settings.profileCommandHeading(platformName)}
          {#if detail.shippedBase}
            <span
              class="profile-detail__chip"
              class:profile-detail__chip--changed={detail.command.changed}
              >{detail.command.changed ? settings.profileChanged : settings.profileShipped}</span
            >
          {/if}
        </h4>
        <div class="profile-detail__args">
          {#each rows as row, index (row.id)}
            <div class="profile-detail__arg" data-focus-scope="arg:{row.id}">
              <span class="profile-detail__index">{index}</span>
              <input
                class="profile-detail__input"
                value={row.value}
                aria-label={settings.profileArgumentLabel(index)}
                aria-describedby={isSavingCommand ? savingId : undefined}
                readonly={isSavingCommand}
                data-focus-part="value"
                data-focus-home
                spellcheck="false"
                on:input={(event) => putRows(editKeyedRow(rows, row.id, event.currentTarget.value))}
              />
              {#if rows.length > 1}
                <IconButton
                  class="profile-detail__remove"
                  label={settings.profileRemoveArgument(index)}
                  data-focus-part="remove"
                  disabledReason={isSavingCommand ? settings.saving : undefined}
                  on:click={() => putRows(removeKeyedRow(rows, row.id))}
                  ><Icon name="x" /></IconButton
                >
              {/if}
            </div>
          {/each}
        </div>
        <div>
          <button
            type="button"
            class="btn btn-secondary"
            aria-disabled={isSavingCommand ? 'true' : undefined}
            aria-describedby={isSavingCommand ? savingId : undefined}
            use:tooltip={isSavingCommand
              ? { text: settings.saving, announcedElsewhere: true }
              : undefined}
            on:click={() => putRows(addKeyedRow(rows, ''))}>{settings.profileAddArgument}</button
          >
        </div>
        <div class="profile-detail__actions">
          <button
            type="button"
            class="btn btn-primary"
            aria-disabled={saveBlock === null ? undefined : 'true'}
            aria-describedby={saveBlock === null
              ? undefined
              : isSavingCommand
                ? savingId
                : saveBlockId}
            use:tooltip={saveBlock === null
              ? undefined
              : { text: saveBlock, announcedElsewhere: true }}
            on:click={() => onSaveCommand([...edited])}>{settings.profileSaveCommand}</button
          >
          <button
            type="button"
            class="btn btn-secondary"
            aria-disabled={discardBlock === null ? undefined : 'true'}
            aria-describedby={discardBlock === null
              ? undefined
              : isSavingCommand
                ? savingId
                : discardBlockId}
            use:tooltip={discardBlock === null
              ? undefined
              : { text: discardBlock, announcedElsewhere: true }}
            on:click={() => onDiscardDraft(argumentsKey)}>{settings.profileDiscardCommand}</button
          >
          {#if shippedCommand !== null}
            <button
              type="button"
              class="btn btn-secondary"
              aria-disabled={resetBlock === null ? undefined : 'true'}
              aria-describedby={resetBlock === null
                ? undefined
                : isSavingCommand
                  ? savingId
                  : resetBlockId}
              on:click={onResetCommand}>{settings.profileResetCommand(shippedCommand)}</button
            >
          {/if}
          {#if isSavingCommand}
            <span id={savingId} class="profile-detail__why">{settings.saving}</span>
          {:else if resetBlock !== null && shippedCommand !== null}
            <span id={resetBlockId} class="profile-detail__why">{resetBlock}</span>
          {/if}
          {#if !isSavingCommand && saveBlock !== null}
            <span id={saveBlockId} hidden>{saveBlock}</span>
          {/if}
          {#if !isSavingCommand && discardBlock !== null}
            <span id={discardBlockId} hidden>{discardBlock}</span>
          {/if}
        </div>
        {#if commandFailure !== null}
          <p class="profile-detail__failure">{commandFailure}</p>
        {/if}
      </section>

      {#if hasModelAliases}
        <ModelAliasesEditor
          {profileId}
          {profileOptions}
          shipped={shippedModels}
          choices={modelChoices}
          isSaving={isSavingModelAliases}
          onSelectProfile={onSelectModelProfile}
          onRefreshChoices={onRefreshModelChoices}
          onSave={onSaveModelAliases}
          {drafts}
          {onPutDraft}
          {onDiscardDraft}
        />
      {/if}

      {#each [{ heading: settings.profileLaunchHeading, rows: sections.launch }, { heading: settings.profileOtherAliasesHeading, rows: sections.otherAliases }] as group (group.heading)}
        {#if group.rows.length > 0}
          <section class="profile-detail__section">
            <h4 class="profile-detail__heading">
              {group.heading}
            </h4>
            <div class="profile-detail__values">
              {#each group.rows as row (row.key)}
                <span class="profile-detail__key">{row.displayKey}</span>
                <span class="profile-detail__value"
                  >{row.text}{#if row.shippedText !== null}
                    <span class="profile-detail__hint">
                      ({settings.profileShippedValue(row.shippedText)})</span
                    >{/if}</span
                >
                <span>
                  {#if detail.shippedBase}
                    <span
                      class="profile-detail__chip"
                      class:profile-detail__chip--changed={row.changed}
                      >{row.changed ? settings.profileChanged : settings.profileShipped}</span
                    >
                  {/if}
                </span>
              {/each}
            </div>
          </section>
        {/if}
      {/each}

      {#if sections.environment.length > 0}
        <section class="profile-detail__section">
          <h4 class="profile-detail__heading">
            {settings.profileEnvironmentHeading}
            <button
              type="button"
              class="profile-detail__link"
              on:click={() => (showEnvironment = !showEnvironment)}
              >{showEnvironment ? settings.profileHideValues : settings.profileShowValues}</button
            >
          </h4>
          <div class="profile-detail__values">
            {#each sections.environment as row (row.key)}
              <span class="profile-detail__key">{row.displayKey}</span>
              <span class="profile-detail__value"
                >{showEnvironment ? row.text : settings.profileHiddenValue}</span
              >
              <span>
                {#if detail.shippedBase}
                  <span
                    class="profile-detail__chip"
                    class:profile-detail__chip--changed={row.changed}
                    >{row.changed ? settings.profileChanged : settings.profileShipped}</span
                  >
                {/if}
              </span>
            {/each}
          </div>
        </section>
      {/if}

      {#if sections.provided.length > 0}
        <section class="profile-detail__section">
          <h4 class="profile-detail__heading">{settings.profileProvidedHeading}</h4>
          <div class="profile-detail__values">
            {#each sections.provided as row (row.key)}
              <span class="profile-detail__key">{row.displayKey}</span>
              <span class="profile-detail__value profile-detail__value--dim"
                >{settings.profileProvidedIncluded}</span
              >
              <span>
                {#if detail.shippedBase}
                  <span
                    class="profile-detail__chip"
                    class:profile-detail__chip--changed={row.changed}
                    >{row.changed ? settings.profileChanged : settings.profileShipped}</span
                  >
                {/if}
              </span>
            {/each}
          </div>
        </section>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .profile-detail {
    grid-column: 1 / -1;
    display: grid;
    gap: var(--space-sm);
    margin-top: var(--space-xs);
    padding-top: var(--space-sm);
    border-top: 1px dashed var(--color-border);
    min-width: 0;
  }

  .profile-detail__notice {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-left: var(--line-width-strong) solid var(--st-approval);
    border-radius: var(--radius-sm);
    background-color: var(--bg-raised);
    color: var(--fg-default);
    font-size: var(--font-size-sm);
  }

  .profile-detail__notice :global(.icon) {
    flex: 0 0 auto;
    color: var(--st-approval);
  }

  .profile-detail__retry {
    margin-left: auto;
  }

  .profile-detail__section {
    display: grid;
    gap: var(--space-xs);
    min-width: 0;
  }

  .profile-detail__heading {
    margin: 0;
    display: flex;
    gap: var(--space-sm);
    align-items: center;
    flex-wrap: wrap;
    font-size: var(--font-size-xs);
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--color-text-secondary);
  }

  .profile-detail__chip {
    font-size: var(--font-size-xs);
    font-weight: 400;
    letter-spacing: 0;
    text-transform: none;
    padding: 0 var(--space-xs);
    border-radius: var(--radius-sm);
    background-color: var(--color-surface);
    color: var(--color-text-secondary);
  }

  .profile-detail__chip--changed {
    font-weight: 600;
    background-color: var(--color-border);
    color: var(--color-primary);
  }

  .profile-detail__link {
    font: inherit;
    font-size: var(--font-size-xs);
    letter-spacing: 0;
    text-transform: none;
    background: none;
    border: none;
    padding: 0;
    color: var(--color-primary);
    cursor: pointer;
  }

  .profile-detail__args {
    display: grid;
    gap: var(--space-xs);
  }

  .profile-detail__arg {
    display: flex;
    gap: var(--space-xs);
    align-items: center;
  }

  .profile-detail__index {
    width: 1.4rem;
    text-align: right;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
    font-variant-numeric: tabular-nums;
  }

  .profile-detail__input {
    flex: 1;
    min-width: 0;
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    background-color: var(--color-surface);
    color: var(--color-text-primary);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    padding: 2px var(--space-xs);
  }

  .profile-detail__input[readonly] {
    color: var(--fg-muted);
  }

  :global(.profile-detail__remove) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font: inherit;
    background: none;
    border: none;
    color: var(--color-text-secondary);
    cursor: pointer;
    padding: 0 var(--space-xs);
  }

  .profile-detail__actions {
    display: flex;
    gap: var(--space-sm);
    align-items: center;
    flex-wrap: wrap;
  }

  .profile-detail__why {
    font-size: var(--font-size-xs);
    color: var(--fg-muted);
  }

  .profile-detail__values {
    display: grid;
    grid-template-columns: minmax(6rem, auto) minmax(0, 1fr) auto;
    gap: 2px var(--space-sm);
    align-items: baseline;
    font-size: var(--font-size-sm);
  }

  .profile-detail__key {
    font-family: var(--font-mono);
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }

  .profile-detail__value {
    font-family: var(--font-mono);
    overflow-wrap: anywhere;
    min-width: 0;
  }

  .profile-detail__value--dim,
  .profile-detail__hint {
    color: var(--color-text-secondary);
  }

  .profile-detail__hint {
    margin: 0;
    font-size: var(--font-size-xs);
  }

  .profile-detail__failure {
    margin: 0;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-warning);
    color: var(--color-warning);
    font-size: var(--font-size-sm);
  }
</style>
