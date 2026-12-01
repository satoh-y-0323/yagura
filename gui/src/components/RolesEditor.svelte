<script lang="ts">
  /**
   * The Roles section of Settings: the role-to-assignment table as editable
   * rows. Nothing reaches the daemon until the rows are saved through the
   * callback the shell supplies.
   */
  import Icon from './Icon.svelte';
  import LaunchProfileFields from './LaunchProfileFields.svelte';
  import type { ProfileOption } from './add-window-dialog-types';
  import { assignmentFromEditor, type EditorFields } from '../plans/plan-board-model';
  import { mappedLaunchOptionValues } from '../profile/launch-profile-choices';
  import {
    acceptsRoleTableReload,
    defaultRoleAfterEdit,
    defaultRoleChoices,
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
  import { forms, plans } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** One row of the role table, as the daemon stores it. */
  interface RoleRow {
    name: string;
    profile: string;
    model: string | null;
    effort: string | null;
  }

  /** A row being edited: every field is text, blank meaning not set. */
  interface EditableRow extends EditorFields {
    name: string;
  }

  export let roles: readonly RoleRow[];
  /** The role a task without a role of its own falls back to, `null` for none. */
  export let defaultRole: string | null;
  export let onSave: (roles: RoleRow[], defaultRole: string | null) => void;
  /** The launch profiles a row's profile is chosen from. */
  export let profileOptions: ProfileOption[];

  // Rows carry an id of their own, so a row keeps its key (and the focus on it)
  // while rows around it are removed and while the table is read again.
  let rows: readonly KeyedRow<EditableRow>[] = [];
  /** The rows as they stood when a table was last taken. */
  let takenRows: EditableRow[] = [];
  /** The rows last handed to `onSave`, until the saved table comes back. */
  let savedRows: EditableRow[] | null = null;
  /** The Default role picker's own editable choice. */
  let selectedDefaultRole: string | null = defaultRole;

  // A table from the shell restarts the edit unless that would discard an unsaved change.
  $: if (acceptsRoleTableReload(hasUnsavedEdit(), arrivalReason(roles))) resetRows(roles);

  // A row the choice named getting deleted or renamed falls it back to none,
  // the same rule a save applies, kept live so the picker never keeps
  // pointing at a row that is no longer there.
  $: selectedDefaultRole = defaultRoleAfterEdit(selectedDefaultRole, keyedValues(rows));

  function editableRows(roles: readonly RoleRow[]): EditableRow[] {
    return roles.map((role) => ({
      name: role.name,
      profile: role.profile,
      model: role.model ?? '',
      effort: role.effort ?? '',
    }));
  }

  function sameRows(left: readonly EditableRow[], right: readonly EditableRow[]): boolean {
    return (
      left.length === right.length &&
      left.every(
        (row, index) =>
          row.name === right[index]?.name &&
          row.profile === right[index]?.profile &&
          row.model === right[index]?.model &&
          row.effort === right[index]?.effort
      )
    );
  }

  function hasUnsavedEdit(): boolean {
    return !sameRows(keyedValues(rows), takenRows);
  }

  function arrivalReason(roles: readonly RoleRow[]): 'loaded' | 'saved' {
    return savedRows !== null && sameRows(editableRows(roles), savedRows) ? 'saved' : 'loaded';
  }

  function resetRows(roles: readonly RoleRow[]): void {
    const taken = editableRows(roles);
    rows = reloadRowsByName(rows, taken);
    takenRows = taken;
    savedRows = null;
    selectedDefaultRole = defaultRole;
  }

  function addRow(): void {
    rows = addKeyedRow(rows, { name: '', profile: '', model: '', effort: '' });
  }

  function editRow(row: KeyedRow<EditableRow>, field: keyof EditableRow, value: string): void {
    rows = editKeyedRow(rows, row.id, { ...row.value, [field]: value });
  }

  function typedText(event: Event): string {
    const target = event.currentTarget;
    return target instanceof HTMLInputElement ? target.value : '';
  }

  function save(): void {
    const table = keyedValues(rows).map((row) => ({
      name: row.name,
      ...assignmentFromEditor({
        profile: row.profile,
        ...mappedLaunchOptionValues(profileOptions, row.profile, row),
      }),
    }));
    savedRows = editableRows(table);
    onSave(table, selectedDefaultRole);
  }
</script>

<div class="roles-editor">
  {#if rows.length > 0}
    <ul class="roles-editor__rows">
      {#each rows as row (row.id)}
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
            on:click={() => (rows = removeKeyedRow(rows, row.id))}>{plans.removeRoleButton}</button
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
    <!-- eslint-disable-next-line svelte/no-reactive-reassign -- bind:value only ever picks an existing row name or none, both already accepted by defaultRoleAfterEdit, so the reactive statement's own overwrite is a no-op except when a row disappeared -->
    <select bind:value={selectedDefaultRole}>
      <option value={null}>{plans.defaultRoleNone}</option>
      {#each defaultRoleChoices(keyedValues(rows)) as choice, index (index)}
        <option value={choice.name}>{choice.label}</option>
      {/each}
    </select>
    <span class="roles-editor__hint">{plans.defaultRoleHint}</span>
  </label>
  <div class="roles-editor__actions">
    <button type="button" class="btn btn-primary" on:click={save}>{plans.saveRolesButton}</button>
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
  }
</style>
