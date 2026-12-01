<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The Roles section of Settings: the role-to-assignment table as editable
   * rows. An edit is a draft the shell holds, so it outlives the page; the
   * rows show the draft while there is one and the saved table otherwise.
   * Nothing reaches the daemon until the draft is saved through the callback
   * the shell supplies.
   */
  import Icon from './Icon.svelte';
  import LaunchProfileFields from './LaunchProfileFields.svelte';
  import UnsavedNotice from './UnsavedNotice.svelte';
  import type { ProfileOption } from './add-window-dialog-types';
  import type { RoleEntry } from '../ipc/plan-boundary';
  import { assignmentFromEditor } from '../plans/plan-board-model';
  import { mappedLaunchOptionValues } from '../profile/launch-profile-choices';
  import {
    defaultRoleAfterEdit,
    defaultRoleChoices,
    roleDraftRows,
    roleLaunchNote,
  } from '../plans/roles-editor-model';
  import {
    addKeyedRow,
    editKeyedRow,
    keyedValues,
    reloadRowsByName,
    removeKeyedRow,
    type KeyedRow,
  } from '../settings/keyed-rows';
  import {
    draftValue,
    rolesDraftKey,
    shownValue,
    type DiscardDraft,
    type PutDraft,
    type RoleDraftRow,
    type RolesDraft,
    type SettingsDrafts,
  } from '../settings/settings-drafts';
  import { forms, plans, settings } from '../ui-messages';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let roles: readonly RoleEntry[];
  /** The role a task without a role of its own falls back to, `null` for none. */
  export let defaultRole: string | null;
  export let onSave: (roles: RoleEntry[], defaultRole: string | null) => void;
  /** Whether a save of the table is in flight. */
  export let isSaving: boolean;
  /** The launch profiles a row's profile is chosen from. */
  export let profileOptions: ProfileOption[];
  export let drafts: SettingsDrafts;
  export let onPutDraft: PutDraft;
  export let onDiscardDraft: DiscardDraft;

  const KEY = rolesDraftKey();
  const idPrefix = `roles-editor-${++instanceCount}`;
  const savingId = `${idPrefix}-saving`;
  const saveBlockId = `${idPrefix}-save-block`;
  const discardBlockId = `${idPrefix}-discard-block`;

  /** The saved table as rows; a row keeps the id of the row shown with its name. */
  let saved: RolesDraft = { rows: [], defaultRole: null };
  let shown: RolesDraft = saved;
  $: saved = savedTable(roles, defaultRole);
  $: shown = shownValue(drafts, KEY, saved);
  $: hasDraft = draftValue(drafts, KEY) !== null;
  $: saveBlock = isSaving ? settings.saving : hasDraft ? null : settings.noChangesToSave;
  $: discardBlock = isSaving ? settings.saving : hasDraft ? null : settings.noChangesToDiscard;

  // Reads the rows shown before the table arrived, so a draft that ends on
  // this table leaves every row under the key it had.
  function savedTable(table: readonly RoleEntry[], role: string | null): RolesDraft {
    return { rows: reloadRowsByName(shown.rows, roleDraftRows(table)), defaultRole: role };
  }

  // A row the default role named getting deleted or renamed falls it back to
  // none, the same rule a save applies, so the picker never points at a row
  // that is no longer there.
  function editRows(rows: readonly KeyedRow<RoleDraftRow>[]): void {
    onPutDraft(
      KEY,
      { rows, defaultRole: defaultRoleAfterEdit(shown.defaultRole, keyedValues(rows)) },
      saved
    );
  }

  function editRow(row: KeyedRow<RoleDraftRow>, field: keyof RoleDraftRow, value: string): void {
    editRows(editKeyedRow(shown.rows, row.id, { ...row.value, [field]: value }));
  }

  function addRow(): void {
    editRows(addKeyedRow(shown.rows, { name: '', profile: '', model: '', effort: '' }));
  }

  function typedText(event: Event): string {
    const target = event.currentTarget;
    return target instanceof HTMLInputElement ? target.value : '';
  }

  // The first option is none and each other one a row in order, so the index
  // names the choice even while a row's name is still blank.
  function chooseDefaultRole(event: Event): void {
    const target = event.currentTarget;
    if (!(target instanceof HTMLSelectElement)) {
      return;
    }
    const choice = defaultRoleChoices(keyedValues(shown.rows))[target.selectedIndex - 1];
    onPutDraft(KEY, { ...shown, defaultRole: choice?.name ?? null }, saved);
  }

  function save(): void {
    const table = keyedValues(shown.rows).map((row) => ({
      name: row.name,
      ...assignmentFromEditor({
        profile: row.profile,
        ...mappedLaunchOptionValues(profileOptions, row.profile, row),
      }),
    }));
    onSave(table, shown.defaultRole);
  }
</script>

<div class="roles-editor">
  {#if hasDraft}
    <UnsavedNotice
      text={settings.unsavedRoles}
      saveBlock={isSaving ? settings.saving : null}
      discardBlock={isSaving ? settings.saving : null}
      onSave={save}
      onDiscard={() => onDiscardDraft(KEY)}
    />
  {/if}
  {#if shown.rows.length > 0}
    <ul class="roles-editor__rows">
      {#each shown.rows as row (row.id)}
        {@const note = roleLaunchNote(profileOptions, row.value.profile)}
        <li class="roles-editor__row" data-focus-scope="role:{row.id}">
          <label class="dialog-field roles-editor__name"
            ><span class="dialog-label">{forms.nameLabel}</span><input
              class="dialog-input"
              value={row.value.name}
              on:input={(event) => editRow(row, 'name', typedText(event))}
              spellcheck="false"
              data-focus-part="name"
              data-focus-home
            /></label
          >
          <LaunchProfileFields
            {profileOptions}
            profileValue={row.value.profile}
            onProfileChange={(value: string) => editRow(row, 'profile', value)}
            modelValue={row.value.model}
            onModelChange={(value: string) => editRow(row, 'model', value)}
            effortValue={row.value.effort}
            onEffortChange={(value: string) => editRow(row, 'effort', value)}
            customOptionLabel={plans.sourceUnassigned}
          />
          <button
            type="button"
            class="btn btn-ghost"
            data-focus-part="remove"
            on:click={() => editRows(removeKeyedRow(shown.rows, row.id))}
            >{plans.removeRoleButton}</button
          >
          {#if note !== null}
            <span class="roles-editor__note">{note}</span>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  <div>
    <button type="button" class="btn btn-secondary" on:click={addRow}
      ><Icon name="plus" size="sm" />{plans.addRoleButton}</button
    >
  </div>
  <label class="dialog-field roles-editor__default">
    <span class="dialog-label">{plans.defaultRoleLabel}</span>
    <select value={shown.defaultRole} on:change={chooseDefaultRole}>
      <option value={null}>{plans.defaultRoleNone}</option>
      {#each defaultRoleChoices(keyedValues(shown.rows)) as choice, index (index)}
        <option value={choice.name}>{choice.label}</option>
      {/each}
    </select>
    <span class="roles-editor__hint">{plans.defaultRoleHint}</span>
  </label>
  <div class="roles-editor__actions">
    <button
      type="button"
      class="btn btn-primary"
      aria-disabled={saveBlock === null ? undefined : 'true'}
      aria-describedby={saveBlock === null ? undefined : isSaving ? savingId : saveBlockId}
      use:tooltip={saveBlock === null ? undefined : { text: saveBlock, announcedElsewhere: true }}
      on:click={save}>{plans.saveRolesButton}</button
    >
    <button
      type="button"
      class="btn btn-secondary"
      aria-disabled={discardBlock === null ? undefined : 'true'}
      aria-describedby={discardBlock === null ? undefined : isSaving ? savingId : discardBlockId}
      use:tooltip={discardBlock === null
        ? undefined
        : { text: discardBlock, announcedElsewhere: true }}
      on:click={() => onDiscardDraft(KEY)}>{settings.discardDraft}</button
    >
    {#if isSaving}
      <span id={savingId} class="roles-editor__why">{settings.saving}</span>
    {:else if !hasDraft}
      <span id={saveBlockId} hidden>{settings.noChangesToSave}</span>
      <span id={discardBlockId} hidden>{settings.noChangesToDiscard}</span>
    {/if}
  </div>
</div>

<style>
  .roles-editor {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .roles-editor__rows {
    list-style: none;
    margin: 0;
    padding: 0;
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-raised);
  }

  .roles-editor__row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: flex-end;
    min-height: 44px;
    padding: var(--space-2) var(--space-3);
    border-top: var(--line-width) solid var(--line);
  }

  .roles-editor__row:first-child {
    border-top: none;
  }

  .roles-editor__name {
    flex: 1 1 10rem;
    min-width: 0;
  }

  .roles-editor__note {
    flex: 1 1 100%;
    font-size: var(--text-xs);
    color: var(--color-warning);
    overflow-wrap: anywhere;
  }

  .roles-editor__default {
    max-width: 24rem;
  }

  .roles-editor__hint {
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .roles-editor__actions {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }

  .roles-editor__why {
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }
</style>
