<script lang="ts">
  /**
   * The Roles section of Settings: the role-to-assignment table, one row per
   * role that opens to its fields. An edit is a draft the shell holds, so it outlives the page; the
   * rows show the draft while there is one and the saved table otherwise.
   * Nothing reaches the daemon until the draft is saved from the notice above
   * the rows, the one place it is saved or discarded, through the callback the
   * shell supplies.
   */
  import Icon from './Icon.svelte';
  import LaunchProfileFields from './LaunchProfileFields.svelte';
  import UnsavedNotice from './UnsavedNotice.svelte';
  import type { ProfileOption } from './add-window-dialog-types';
  import type { UiText } from '../display/ui-text';
  import { sanitizeForDisplay } from '../display/untrusted-text';
  import type { RoleDetail, RoleEntry, RoleInfo } from '../ipc/plan-boundary';
  import { assignmentFromEditor } from '../plans/plan-board-model';
  import { mappedLaunchOptionValues } from '../profile/launch-profile-choices';
  import {
    defaultRoleAfterEdit,
    defaultRoleChoices,
    editedRoleRows,
    openRolePromptField,
    roleDraftRows,
    roleLaunchNote,
    rolePromptCounter,
    rolePromptNote,
    rolePromptOverLimit,
    rolePromptRowMark,
    rolePromptSaveBlock,
    rolePromptUnreadableLine,
    rolePromptWaitingLine,
    rolePromptWaits,
    roleSummary,
    type RolePromptRowMark,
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
    type RoleDraftPrompt,
    type RoleDraftRow,
    type RolesDraft,
    type SettingsDrafts,
  } from '../settings/settings-drafts';
  import { forms, plans, settings } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let roles: readonly RoleInfo[];
  /** Whether the table was read at least once; until then no row, Add role or save is offered. */
  export let isKnown: boolean;
  /** Why the last read of the table failed, `null` after a success. */
  export let readFailure: UiText | null;
  /** The role a task without a role of its own falls back to, `null` for none. */
  export let defaultRole: string | null;
  export let onSave: (roles: RoleEntry[], defaultRole: string | null) => void;
  /** Whether a save of the table is in flight. */
  export let isSaving: boolean;
  /** The launch profiles a row's profile is chosen from. */
  export let profileOptions: ProfileOption[];
  /** Every launch profile the daemon lists, enabled or not: whether its windows can read a role is a fact of the profile. */
  export let knownProfiles: readonly ProfileOption[];
  /** Reads one role's row and prompt from the daemon. */
  export let onReadRole: (name: string) => Promise<RoleDetail>;
  /** Tells that a prompt could not be read, so its field stays closed. */
  export let onReadFailure: (error: unknown) => void;
  export let drafts: SettingsDrafts;
  export let onPutDraft: PutDraft;
  export let onDiscardDraft: DiscardDraft;
  /** Moves focus to the home of the place `scopes` names under this section, once it is drawn. */
  export let onShowHome: (scopes: readonly string[]) => void;

  const KEY = rolesDraftKey();
  const DEFAULT_ROLE_ID = 'roles-editor-default';

  /** The saved table as rows; a row keeps the id of the row shown with its name. */
  let shown: RolesDraft = { rows: [], defaultRole: null };
  let saved: RolesDraft = savedTable(roles, defaultRole);
  shown = shownValue(drafts, KEY, saved);
  $: saved = savedTable(roles, defaultRole);
  $: shown = shownValue(drafts, KEY, saved);
  $: hasDraft = draftValue(drafts, KEY) !== null;

  // Reads the rows shown before the table arrived, so a draft that ends on
  // this table leaves every row under the key it had.
  function savedTable(table: readonly RoleEntry[], role: string | null): RolesDraft {
    return { rows: reloadRowsByName(shown.rows, roleDraftRows(table)), defaultRole: role };
  }

  // Which rows show their fields. A page opened again starts with those that hold an edit.
  let openEditors: ReadonlySet<string> = editedRoleRows(shown, saved);

  function toggleEditor(id: string): void {
    openEditors = withId(openEditors, id, !openEditors.has(id));
  }

  /** What a row's prompt says on the row: "No prompt" says already what it is about. */
  function promptState(mark: RolePromptRowMark): UiText {
    return mark.text === plans.rolePromptMarkNone ? mark.text : settings.rolePromptState(mark.text);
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

  function editRow(
    row: KeyedRow<RoleDraftRow>,
    field: 'name' | 'profile' | 'model' | 'effort',
    value: string
  ): void {
    editRows(editKeyedRow(shown.rows, row.id, { ...row.value, [field]: value }));
  }

  // A prompt field that is open: which rows show theirs, which are being read,
  // and what was read into a field not edited yet. A field holding an edit
  // lives in the draft instead. A table that arrives ends every read and
  // closes the fields not holding an edit, so none shows a file that changed.
  let openRows: ReadonlySet<string> = new Set();
  let readingRows: ReadonlySet<string> = new Set();
  let readPrompts: ReadonlyMap<string, RoleDraftPrompt> = new Map();
  let readEpoch = 0;
  $: dropReads(roles);

  function dropReads(_table: readonly RoleInfo[]): void {
    readEpoch += 1;
    readingRows = new Set();
    readPrompts = new Map();
    openRows = new Set([...openRows].filter((id) => draftPrompt(id) !== null));
  }

  function draftPrompt(id: string): RoleDraftPrompt | null {
    return shown.rows.find((row) => row.id === id)?.value.prompt ?? null;
  }

  function rowPrompt(id: string): RoleDraftPrompt | null {
    return prompts.get(id) ?? null;
  }

  // Legacy reactivity tracks only what the statement itself names, so the
  // template reads this map instead of calling rowPrompt.
  function promptsByRow(
    rows: readonly KeyedRow<RoleDraftRow>[],
    read: ReadonlyMap<string, RoleDraftPrompt>
  ): ReadonlyMap<string, RoleDraftPrompt | null> {
    return new Map(rows.map((row) => [row.id, row.value.prompt ?? read.get(row.id) ?? null]));
  }
  $: prompts = promptsByRow(shown.rows, readPrompts);

  function withId(set: ReadonlySet<string>, id: string, present: boolean): ReadonlySet<string> {
    const next = new Set(set);
    if (present) {
      next.add(id);
    } else {
      next.delete(id);
    }
    return next;
  }

  async function togglePrompt(row: KeyedRow<RoleDraftRow>, event: Event): Promise<void> {
    const target = event.currentTarget;
    if (!(target instanceof HTMLDetailsElement) || target.open === openRows.has(row.id)) {
      return;
    }
    const isOpen = target.open;
    openRows = withId(openRows, row.id, isOpen);
    if (!isOpen || rowPrompt(row.id) !== null) {
      return;
    }
    const epoch = readEpoch;
    readingRows = withId(readingRows, row.id, true);
    const opening = await openRolePromptField(onReadRole, row.value);
    if (epoch !== readEpoch) {
      return;
    }
    readingRows = withId(readingRows, row.id, false);
    if (opening.kind === 'failed') {
      openRows = withId(openRows, row.id, false);
      onReadFailure(opening.error);
      return;
    }
    readPrompts = new Map(readPrompts).set(row.id, opening.prompt);
  }

  function typePrompt(row: KeyedRow<RoleDraftRow>, text: string): void {
    const prompt = rowPrompt(row.id);
    if (prompt === null) {
      return;
    }
    editRows(editKeyedRow(shown.rows, row.id, { ...row.value, prompt: { ...prompt, text } }));
  }

  function typedPrompt(event: Event): string {
    const target = event.currentTarget;
    return target instanceof HTMLTextAreaElement ? target.value : '';
  }

  // Adding a row names it as what to show next, so focus goes to its name field.
  function addRow(): void {
    const rows = addKeyedRow(shown.rows, {
      name: '',
      profile: '',
      model: '',
      effort: '',
      loadedName: null,
      prompt: null,
    });
    editRows(rows);
    const added = rows[rows.length - 1];
    if (added !== undefined) {
      openEditors = withId(openEditors, added.id, true);
      onShowHome([roleScope(added.id)]);
    }
  }

  function roleScope(id: string): string {
    return `role:${id}`;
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

<div class="settings-section">
  <p class="settings-intro">{settings.rolesDescription}</p>
  {#if readFailure !== null}
    <div class="settings-notice" role="alert">
      <Icon name="triangle-exclamation-point" size="sm" />
      <span>{readFailure}</span>
    </div>
  {/if}
  {#if isKnown}
    {#if hasDraft}
      <UnsavedNotice
        text={settings.unsavedRoles}
        saveBlock={isSaving ? settings.saving : rolePromptSaveBlock(keyedValues(shown.rows))}
        discardBlock={isSaving ? settings.saving : null}
        onSave={save}
        onDiscard={() => onDiscardDraft(KEY)}
      />
    {/if}
    {#if shown.rows.length > 0}
      <ul class="settings-rows roles-editor__rows">
        {#each shown.rows as row, index (row.id)}
          {@const note = roleLaunchNote(profileOptions, row.value.profile)}
          {@const prompt = prompts.get(row.id) ?? null}
          {@const mark = rolePromptRowMark(row.value, prompt, roles, knownProfiles)}
          {@const promptNote = rolePromptNote(knownProfiles, row.value.profile)}
          {@const fieldName = sanitizeForDisplay(row.value.name)}
          {@const rowName = row.value.name === '' ? settings.roleUnnamed : fieldName}
          {@const isOpen = openEditors.has(row.id)}
          {@const rowId = `roles-editor-${index}`}
          <li class="settings-row" data-focus-scope={roleScope(row.id)}>
            <div class="settings-row__text">
              <span class="settings-row__name" id="{rowId}-name">{rowName}</span>
              <span class="settings-row__what">{roleSummary(knownProfiles, row.value)}</span>
            </div>
            <div class="settings-row__side">
              <span
                class="settings-row__state roles-editor__state"
                class:roles-editor__state--warn={mark.tone === 'warn'}
              >
                {#if mark.tone === 'warn'}
                  <Icon name="triangle-exclamation-point" size="sm" />
                {/if}
                {promptState(mark)}
              </span>
              <button
                type="button"
                class="btn btn-secondary"
                aria-expanded={isOpen}
                id="{rowId}-edit"
                aria-labelledby="{rowId}-name {rowId}-edit"
                data-focus-part="edit"
                data-focus-home={isOpen ? undefined : ''}
                on:click={() => toggleEditor(row.id)}
                >{isOpen ? settings.roleHideFields : settings.roleShowFields}</button
              >
              <button
                type="button"
                class="btn btn-ghost"
                id="{rowId}-remove"
                aria-labelledby="{rowId}-name {rowId}-remove"
                data-focus-part="remove"
                on:click={() => editRows(removeKeyedRow(shown.rows, row.id))}
                >{plans.removeRoleButton}</button
              >
            </div>
            {#if note !== null}
              <span class="settings-row__below roles-editor__note">{note}</span>
            {/if}
            {#if isOpen}
              <div class="settings-row__below roles-editor__fields">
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
                <details
                  class="settings-more roles-editor__prompt"
                  open={openRows.has(row.id)}
                  on:toggle={(event) => void togglePrompt(row, event)}
                >
                  <summary class="settings-more__summary" data-focus-part="prompt">
                    <Icon name="chevron-right" size="sm" />
                    {plans.rolePromptSummary}
                  </summary>
                  {#if prompt === null}
                    {#if readingRows.has(row.id)}
                      <p class="settings-intro">{plans.rolePromptReading}</p>
                    {/if}
                  {:else}
                    <div class="settings-more__body">
                      {#if prompt.unreadable !== null}
                        <div class="settings-notice" role="status">
                          <Icon name="triangle-exclamation-point" size="sm" />
                          <span
                            >{rolePromptUnreadableLine(
                              sanitizeForDisplay(row.value.loadedName ?? row.value.name),
                              prompt.unreadable
                            )}</span
                          >
                        </div>
                      {/if}
                      {#if rolePromptWaits(row.value, prompt, roles)}
                        <div class="settings-notice" role="status">
                          <Icon name="triangle-exclamation-point" size="sm" />
                          <span
                            >{rolePromptWaitingLine(
                              sanitizeForDisplay(row.value.loadedName ?? row.value.name)
                            )}</span
                          >
                        </div>
                      {/if}
                      {#if promptNote !== null}
                        <p class="settings-intro">{promptNote}</p>
                      {/if}
                      <textarea
                        class="dialog-input roles-editor__textarea"
                        value={prompt.text}
                        on:input={(event) => typePrompt(row, typedPrompt(event))}
                        placeholder={plans.rolePromptPlaceholder}
                        aria-label={plans.rolePromptFieldLabel(fieldName)}
                        spellcheck="false"
                        rows="8"></textarea>
                      <div class="roles-editor__meta">
                        <span>{plans.rolePromptSavedAs(fieldName)}</span>
                        <span class:is-over={rolePromptOverLimit(prompt.text)}
                          >{rolePromptCounter(prompt.text)}</span
                        >
                      </div>
                      <ul class="roles-editor__hints">
                        <li>{plans.rolePromptDelivery}</li>
                        <li>{plans.rolePromptAdvice}</li>
                        <li>{plans.rolePromptFiles}</li>
                      </ul>
                    </div>
                  {/if}
                </details>
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <div>
      <button type="button" class="btn btn-secondary roles-editor__add" on:click={addRow}
        ><Icon name="plus" size="sm" />{plans.addRoleButton}</button
      >
    </div>
    <div class="settings-rows">
      <div class="settings-row">
        <div class="settings-row__text">
          <label class="settings-row__name" for={DEFAULT_ROLE_ID}>{plans.defaultRoleLabel}</label>
          <span class="settings-row__what" id="{DEFAULT_ROLE_ID}-what">{plans.defaultRoleHint}</span
          >
        </div>
        <div class="settings-row__side">
          <select
            id={DEFAULT_ROLE_ID}
            class="roles-editor__default"
            aria-describedby="{DEFAULT_ROLE_ID}-what"
            value={shown.defaultRole}
            on:change={chooseDefaultRole}
          >
            <option value={null}>{plans.defaultRoleNone}</option>
            {#each defaultRoleChoices(keyedValues(shown.rows)) as choice, index (index)}
              <option value={choice.name}>{choice.label}</option>
            {/each}
          </select>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .roles-editor__state {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    font-variant-numeric: tabular-nums;
  }

  .roles-editor__state--warn {
    color: var(--fg-default);
  }

  .roles-editor__note {
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .roles-editor__add {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  .roles-editor__fields {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--space-3);
    padding-block: var(--space-2);
  }

  .roles-editor__name {
    flex: 1 1 30%;
    min-width: 0;
  }

  .roles-editor__prompt {
    flex: 1 1 100%;
    min-width: 0;
  }

  .roles-editor__textarea {
    resize: vertical;
    font-family: var(--font-mono);
  }

  .roles-editor__meta {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: var(--space-2);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }

  .roles-editor__meta .is-over {
    color: var(--danger);
    font-weight: var(--weight-semibold);
  }

  .roles-editor__hints {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin: 0;
    padding-left: var(--space-4);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    line-height: var(--leading);
  }

  .roles-editor__default {
    max-width: 100%;
  }
</style>
