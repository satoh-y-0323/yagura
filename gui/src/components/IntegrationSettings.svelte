<script lang="ts">
  /**
   * The Integrations section of the Settings page: renders the rows
   * `integrationGroups` derives and reports a button press. No IPC, no
   * decision of its own -- the shell owns the list, the per-row status, the
   * operation in flight, its result and every call.
   */
  import type { UiText } from '../display/ui-text';
  import type {
    McpRegistrationAction,
    McpRegistrationResultPayload,
    McpRegistrationsListed,
    McpRegistrationStatusInfo,
  } from '../ipc/mcp-registration-boundary';
  import { integrationGroups, resultLines } from '../settings/integration-settings-model';
  import { settings } from '../ui-messages';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let listed: McpRegistrationsListed | null;
  export let statuses: ReadonlyMap<string, McpRegistrationStatusInfo>;
  export let running: string | null;
  export let results: ReadonlyMap<string, McpRegistrationResultPayload>;
  export let notice: UiText | null;
  export let failure: UiText | null;
  export let onRun: (profile: string, action: McpRegistrationAction) => void;

  /** The primary button's text, keyed by the action it starts. */
  const PRIMARY_LABELS: Record<'register' | 'update', UiText> = {
    register: settings.integrationRegisterButton,
    update: settings.integrationUpdateButton,
  };

  const BUSY_ID = 'integration-settings-busy';

  /**
   * What a row button that cannot act is described by: every visible fact that
   * can hold it back (the row's state, its refusal, another change running).
   */
  function blockIds(rowId: string, hasRefusal: boolean, isBusy: boolean): string {
    return [`${rowId}-state`, hasRefusal ? `${rowId}-refusal` : null, isBusy ? BUSY_ID : null]
      .filter((id) => id !== null)
      .join(' ');
  }
</script>

<div class="integration-settings">
  <p class="integration-settings__description">{settings.integrationsDescription}</p>
  {#if notice}
    <p class="integration-settings__notice">{notice}</p>
  {/if}
  {#if failure}
    <p class="integration-settings__failure">{failure}</p>
  {/if}
  {#if running !== null}
    <span id={BUSY_ID} hidden>{settings.integrationBusy}</span>
  {/if}
  {#if listed}
    {#each integrationGroups(listed, statuses, running) as group, groupIndex (group.key)}
      <div class="integration-settings__group-head">{group.heading}</div>
      <div class="integration-settings__list">
        {#each group.rows as row, rowIndex (row.profile)}
          {@const result = results.get(row.profile)}
          {@const rowId = `integration-${groupIndex}-${rowIndex}`}
          <div class="integration-settings__row" data-focus-scope="integration:{row.profile}">
            <div class="integration-settings__name">
              <span>{row.name}</span>
              <span
                id="{rowId}-state"
                class="integration-settings__state integration-settings__state--{row.stateTone}"
              >
                <span class="integration-settings__dot" aria-hidden="true"></span>
                {row.stateLabel}
              </span>
            </div>
            {#if row.fileWrites !== null}
              <div class="integration-settings__writes">
                <span>{settings.integrationFileWritesLead}</span>
                {#each row.fileWrites as write (write.fileKey)}
                  <span
                    ><code>{write.file}</code> —
                    <code>{settings.integrationFileWriteNames(write.names)}</code></span
                  >
                {/each}
              </div>
            {:else}
              <div class="integration-settings__command">{row.commandTitle}</div>
            {/if}
            {#if row.tomlSetNote}
              <div class="integration-settings__extra">{row.tomlSetNote}</div>
            {/if}
            {#if row.entriesNote}
              <div class="integration-settings__extra">{row.entriesNote}</div>
              {#if row.entriesTitle}
                <div class="integration-settings__extra integration-settings__entries">
                  {#each row.entriesTitle as line, index (index)}
                    <div>{line}</div>
                  {/each}
                </div>
              {/if}
            {/if}
            {#if row.reason}
              <div class="integration-settings__extra">{row.reason}</div>
            {/if}
            {#if row.notice}
              <div class="integration-settings__extra">{row.notice}</div>
            {/if}
            <div class="integration-settings__actions">
              {#if row.primaryAction}
                <button
                  type="button"
                  class="btn btn-primary integration-settings__button"
                  data-focus-part="primary"
                  aria-disabled={row.isPrimaryDisabled ? 'true' : undefined}
                  aria-describedby={row.isPrimaryDisabled
                    ? blockIds(rowId, row.refusal !== null, running !== null)
                    : undefined}
                  use:tooltip={row.isPrimaryDisabled && running !== null
                    ? { text: settings.integrationBusy, announcedElsewhere: true }
                    : undefined}
                  on:click={() => {
                    // A closure loses the narrowing the enclosing if block gave this property.
                    if (row.primaryAction !== null) onRun(row.profile, row.primaryAction);
                  }}>{PRIMARY_LABELS[row.primaryAction]}</button
                >
              {/if}
              {#if row.canRemove}
                <button
                  type="button"
                  class="btn btn-secondary integration-settings__button"
                  data-focus-part="remove"
                  aria-disabled={row.isRemoveDisabled ? 'true' : undefined}
                  aria-describedby={row.isRemoveDisabled ? BUSY_ID : undefined}
                  use:tooltip={row.isRemoveDisabled
                    ? { text: settings.integrationBusy, announcedElsewhere: true }
                    : undefined}
                  on:click={() => onRun(row.profile, 'remove')}
                  >{settings.integrationRemoveButton}</button
                >
              {/if}
            </div>
            {#if row.refusal}
              <p id="{rowId}-refusal" class="integration-settings__refusal">{row.refusal}</p>
            {/if}
            {#if result !== undefined}
              {@const outcome = resultLines(result)}
              <pre
                class="integration-settings__result"
                class:integration-settings__result--failure={outcome.isFailure}>{outcome.text}</pre>
            {/if}
          </div>
        {/each}
      </div>
    {/each}
    {#if listed.bridge}
      <p class="integration-settings__footer">{settings.integrationsFooter(listed.bridge)}</p>
    {/if}
  {/if}
</div>

<style>
  .integration-settings {
    display: flex;
    flex-direction: column;
    gap: var(--space-sm);
    overflow-y: auto;
  }

  .integration-settings__description {
    margin: 0;
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
  }

  .integration-settings__notice,
  .integration-settings__failure {
    margin: 0;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    background-color: var(--color-background);
    border: 1px solid var(--color-warning);
    color: var(--color-warning);
    font-size: var(--font-size-sm);
  }

  .integration-settings__group-head {
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .integration-settings__list {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
  }

  .integration-settings__row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: var(--space-xs) var(--space-sm);
    padding: var(--space-sm);
    border-bottom: 1px solid var(--color-border);
    align-items: center;
  }

  .integration-settings__row:last-child {
    border-bottom: none;
  }

  .integration-settings__name {
    display: flex;
    align-items: baseline;
    gap: var(--space-sm);
    flex-wrap: wrap;
    min-width: 0;
  }

  .integration-settings__state {
    display: inline-flex;
    align-items: center;
    gap: var(--space-xs);
    font-size: var(--font-size-sm);
  }

  .integration-settings__dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background-color: var(--color-text-secondary);
  }

  .integration-settings__state--ok .integration-settings__dot {
    background-color: var(--color-success);
  }

  .integration-settings__state--warn {
    color: var(--color-warning);
  }

  .integration-settings__state--warn .integration-settings__dot {
    background-color: var(--color-warning);
  }

  .integration-settings__command {
    grid-column: 1;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-family: var(--font-mono);
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }

  .integration-settings__writes {
    grid-column: 1;
    display: grid;
    gap: 2px;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
    overflow-wrap: anywhere;
  }

  .integration-settings__writes code {
    font-family: var(--font-mono);
    color: var(--color-text-primary);
  }

  .integration-settings__refusal {
    grid-column: 1 / -1;
    margin: 0;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-warning);
    color: var(--color-warning);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }

  .integration-settings__extra {
    grid-column: 1;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }

  .integration-settings__entries {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-family: var(--font-mono);
  }

  .integration-settings__actions {
    grid-column: 2;
    grid-row: 1 / span 3;
    display: flex;
    gap: var(--space-xs);
    align-items: center;
  }

  .integration-settings__button {
    white-space: nowrap;
  }

  .integration-settings__result {
    grid-column: 1 / -1;
    margin: var(--space-xs) 0 0;
    padding: var(--space-xs) var(--space-sm);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    background-color: var(--color-background);
    white-space: pre-wrap;
    font-family: var(--font-mono);
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }

  .integration-settings__result--failure {
    border-color: var(--color-error);
    color: var(--color-error);
  }

  .integration-settings__footer {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }
</style>
