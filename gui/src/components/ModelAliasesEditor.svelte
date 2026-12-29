<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * One profile's Model aliases inside its details: the model each alias of
   * the profile stands for, as editable rows. The shell holds the model lists,
   * the save state, every request and the draft an edit makes, so an edit
   * outlives the page; nothing reaches the daemon until the draft is saved
   * through the callback the shell supplies.
   */
  import { onMount } from 'svelte';

  import type { ProfileOption } from './add-window-dialog-types';
  import type {
    LaunchOptionAlias,
    ModelChoice,
    ModelChoiceSource,
    ShippedModelProfile,
    ShippedModelProfiles,
  } from '../ipc/model-boundary';
  import {
    aliasesToSave,
    buildAliasRows,
    choicesFailureLine,
    resetToShipped,
    type AliasRow,
    type ChoicesFailure,
    type ModelChoicesEntry,
  } from '../profile/model-aliases-model';
  import {
    draftValue,
    modelAliasesDraftKey,
    shownValue,
    type DiscardDraft,
    type PutDraft,
    type SettingsDrafts,
  } from '../settings/settings-drafts';
  import { plans, settings } from '../ui-messages';
  import IconButton from './IconButton.svelte';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** The profile whose aliases these are. */
  export let profileId: string;
  /** The launch profiles the daemon offers, as the shell last read them. */
  export let profileOptions: readonly ProfileOption[];
  /** The aliases of the profiles shipped with the application, keyed by profile id. */
  export let shipped: ShippedModelProfiles;
  /** Each profile's model list, keyed by profile id. */
  export let choices: ReadonlyMap<string, ModelChoicesEntry>;
  /** Whether a save of this profile's aliases is in flight. */
  export let isSaving: boolean;
  /** Asks the shell to read what the rows need for `profile`, once per page shown. */
  export let onSelectProfile: (profile: string) => void;
  export let onRefreshChoices: (profile: string) => void;
  export let onSave: (profile: string, aliases: LaunchOptionAlias[]) => void;
  export let drafts: SettingsDrafts;
  export let onPutDraft: PutDraft;
  export let onDiscardDraft: DiscardDraft;

  const idPrefix = `model-aliases-${++instanceCount}`;
  const savingId = `${idPrefix}-saving`;
  const saveBlockId = `${idPrefix}-save-block`;
  const discardBlockId = `${idPrefix}-discard-block`;

  /** Aliases whose model is typed by hand after choosing Other…. */
  let typedAliases: string[] = [];

  $: key = modelAliasesDraftKey(profileId);
  $: savedAliases = savedAliasesOf(profileOptions, profileId);
  $: shippedProfile = shippedProfileOf(shipped, profileId);
  let entry: ModelChoicesEntry | undefined;
  $: entry = choices.get(profileId);
  let listedChoices: ModelChoice[] = [];
  $: listedChoices = entry?.kind === 'answered' ? entry.choices : [];
  let listedSource: ModelChoiceSource | null = null;
  $: listedSource = entry?.kind === 'answered' ? entry.source : null;
  let fetchedAtMs = 0;
  $: fetchedAtMs = entry?.kind === 'answered' ? entry.fetchedAtMs : 0;
  $: failure = failureOf(entry);
  $: isFetching = entry === undefined || entry.kind === 'fetching';
  $: rows = buildAliasRows(
    shownValue(drafts, key, savedAliases),
    shippedProfile?.aliases ?? [],
    listedChoices
  );
  $: dirty = draftValue(drafts, key) !== null;
  $: saveBlock = isSaving ? settings.saving : dirty ? null : settings.noChangesToSave;
  $: discardBlock = isSaving ? settings.saving : dirty ? null : settings.noChangesToDiscard;

  onMount(() => onSelectProfile(profileId));

  function savedAliasesOf(profiles: readonly ProfileOption[], id: string): LaunchOptionAlias[] {
    return profiles.find((profile) => profile.id === id)?.model?.aliases ?? [];
  }

  // Profile ids come from configuration, so the lookup must not reach the
  // prototype of the map (an id such as `constructor`).
  function shippedProfileOf(all: ShippedModelProfiles, id: string): ShippedModelProfile | null {
    return Object.prototype.hasOwnProperty.call(all, id) ? (all[id] ?? null) : null;
  }

  function failureOf(current: ModelChoicesEntry | undefined): ChoicesFailure | null {
    if (current?.kind === 'failed') {
      return current.failure;
    }
    if (current?.kind === 'answered' && current.error !== null) {
      return { kind: 'reported', reason: current.error };
    }
    return null;
  }

  function putRows(next: readonly AliasRow[]): void {
    onPutDraft(key, aliasesToSave(next), savedAliases);
  }

  function editValue(alias: string, value: string): void {
    putRows(rows.map((row) => (row.alias === alias ? { ...row, value } : row)));
  }

  function chooseValue(alias: string, value: string): void {
    if (value === '') {
      typedAliases = [...typedAliases, alias];
      return;
    }
    editValue(alias, value);
  }

  function resetRow(alias: string): void {
    putRows(resetToShipped(rows, alias, listedChoices));
    typedAliases = typedAliases.filter((typed) => typed !== alias);
  }

  function discard(): void {
    onDiscardDraft(key);
    typedAliases = [];
  }
</script>

<section class="model-aliases" data-focus-scope="model-aliases">
  <h4 class="model-aliases__heading" tabindex="-1" data-focus-heading data-focus-home>
    {settings.profileAliasesHeading}
  </h4>

  <!-- The status line and Refresh stay drawn, so a press never takes Refresh away. -->
  <div class="model-aliases__status">
    {#if isFetching}
      <span>{plans.modelChoicesFetching}</span>
    {:else if failure !== null}
      <span class="model-aliases__failure">{choicesFailureLine(failure)}</span>
    {:else if listedSource?.kind === 'values'}
      <span>{plans.modelChoicesFromProfile}</span>
    {:else if listedSource?.kind === 'command'}
      <span>{plans.modelChoicesFromCommand}</span>
      <code>{listedSource.displayCommand}</code>
      <span>{plans.modelChoicesFetchedAt(fetchedAtMs)}</span>
    {/if}
    <button
      type="button"
      class="btn btn-secondary"
      data-focus-part="refresh"
      aria-disabled={isFetching ? 'true' : undefined}
      on:click={() => onRefreshChoices(profileId)}
      >{isFetching ? plans.refreshingModelChoices : plans.refreshModelChoices}</button
    >
  </div>

  <div class="model-aliases__table-scroll">
    <table class="model-aliases__table">
      <thead>
        <tr>
          <th>{plans.modelAliasColumn}</th>
          <th>{plans.modelValueColumn}</th>
          <th>{plans.modelShippedColumn}</th>
        </tr>
      </thead>
      <tbody>
        {#each rows as row (row.alias)}
          <tr data-focus-scope="alias:{row.alias}">
            <td class="model-aliases__alias">
              {row.displayAlias}
              {#if row.edited}
                <span class="model-aliases__edited">{plans.modelEditedMark}</span>
              {/if}
            </td>
            <td class="model-aliases__value">
              <!-- The select and the field are one value: the same part, so focus follows it across. -->
              {#if listedChoices.length > 0 && !row.valueMissingFromChoices && !typedAliases.includes(row.alias)}
                <select
                  aria-label={plans.modelForAliasLabel(row.displayAlias)}
                  data-focus-part="value"
                  data-focus-home
                  on:change={(event) => chooseValue(row.alias, event.currentTarget.value)}
                >
                  {#each listedChoices as choice (choice.id)}
                    <option value={choice.id} selected={choice.id === row.value}
                      >{plans.modelChoiceOption(choice.displayId, choice.label)}</option
                    >
                  {/each}
                  <option value="">{plans.modelOtherOption}</option>
                </select>
              {:else}
                <input
                  class="dialog-input"
                  value={row.value}
                  aria-label={plans.modelForAliasLabel(row.displayAlias)}
                  aria-describedby={isSaving ? savingId : undefined}
                  readonly={isSaving}
                  data-focus-part="value"
                  data-focus-home
                  spellcheck="false"
                  on:input={(event) => editValue(row.alias, event.currentTarget.value)}
                />
              {/if}
              <IconButton
                class="model-aliases__icon"
                label={plans.resetToShippedLabel}
                data-focus-part="reset"
                disabledReason={isSaving
                  ? settings.saving
                  : row.edited
                    ? undefined
                    : plans.alreadyShippedValue}
                on:click={() => resetRow(row.alias)}
              >
                <svg viewBox="0 0 24 24" aria-hidden="true"
                  ><path d="M3 12a9 9 0 1 0 3-6.7L3 8" /><path d="M3 3v5h5" /></svg
                >
              </IconButton>
            </td>
            <td class="model-aliases__shipped">{row.displayShippedValue}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>

  <div class="model-aliases__actions">
    <button
      type="button"
      class="btn btn-primary"
      aria-disabled={saveBlock === null ? undefined : 'true'}
      aria-describedby={saveBlock === null ? undefined : isSaving ? savingId : saveBlockId}
      use:tooltip={saveBlock === null ? undefined : { text: saveBlock, announcedElsewhere: true }}
      on:click={() => onSave(profileId, aliasesToSave(rows))}>{plans.saveModelAliasesButton}</button
    >
    <button
      type="button"
      class="btn btn-secondary"
      aria-disabled={discardBlock === null ? undefined : 'true'}
      aria-describedby={discardBlock === null ? undefined : isSaving ? savingId : discardBlockId}
      use:tooltip={discardBlock === null
        ? undefined
        : { text: discardBlock, announcedElsewhere: true }}
      on:click={discard}>{plans.discardModelAliasesButton}</button
    >
    {#if isSaving}
      <span id={savingId} class="model-aliases__why">{settings.saving}</span>
    {:else if !dirty}
      <span id={saveBlockId} hidden>{settings.noChangesToSave}</span>
      <span id={discardBlockId} hidden>{settings.noChangesToDiscard}</span>
    {/if}
  </div>
</section>

<style>
  .model-aliases {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
  }

  .model-aliases__heading {
    margin: 0;
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
  }

  .model-aliases__status {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
    margin: 0;
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .model-aliases__status code {
    font-family: var(--font-mono);
    color: var(--fg-default);
  }

  .model-aliases__failure {
    padding-left: var(--space-2);
    border-left: var(--line-width-strong) solid var(--fg-default);
    color: var(--fg-default);
  }

  :global(.model-aliases__icon) {
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: center;
    width: var(--icon-button-size);
    height: var(--icon-button-size);
    padding: 0;
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-default);
    cursor: pointer;
  }

  :global(.model-aliases__icon) svg {
    width: var(--icon-md);
    height: var(--icon-md);
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .model-aliases__table-scroll {
    overflow-x: auto;
  }

  .model-aliases__table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--text-xs);
  }

  .model-aliases__table th,
  .model-aliases__table td {
    padding: var(--space-1) var(--space-2);
    border-bottom: var(--line-width) solid var(--line);
    text-align: left;
    vertical-align: middle;
  }

  .model-aliases__table th {
    font-weight: var(--weight-medium);
    color: var(--fg-muted);
  }

  .model-aliases__alias {
    font-family: var(--font-mono);
    white-space: nowrap;
  }

  .model-aliases__edited {
    margin-left: var(--space-1);
    padding: 0 var(--space-1);
    border-radius: var(--radius-sm);
    background-color: var(--bg-control);
    color: var(--fg-default);
    box-shadow: inset 0 0 0 var(--line-width) var(--line-strong);
    font-family: var(--font-family-base);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .model-aliases__value {
    display: flex;
    gap: var(--space-1);
    align-items: center;
  }

  .model-aliases__value select,
  .model-aliases__value input {
    flex: 1 1 auto;
    width: 100%;
    min-width: 0;
  }

  .model-aliases__shipped {
    font-family: var(--font-mono);
    color: var(--fg-muted);
    white-space: nowrap;
  }

  .model-aliases__actions {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }

  .model-aliases__why {
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }
</style>
