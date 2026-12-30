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
  import {
    BUTTON_LABELS,
    integrationGroups,
    resultLines,
  } from '../settings/integration-settings-model';
  import { settings } from '../ui-messages';
  import Icon from './Icon.svelte';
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

<div class="settings-section">
  <p class="settings-intro">{settings.integrationsDescription}</p>
  {#if notice}
    <p class="settings-notice">
      <Icon name="info" size="sm" />
      <span>{notice}</span>
    </p>
  {/if}
  {#if failure}
    <p class="settings-notice" role="alert">
      <Icon name="circle-exclamation-point" size="sm" />
      <span>{failure}</span>
    </p>
  {/if}
  {#if running !== null}
    <span id={BUSY_ID} hidden>{settings.integrationBusy}</span>
  {/if}
  {#if listed}
    {#each integrationGroups(listed, statuses, running) as group, groupIndex (group.key)}
      <div class="settings-group">
        <h3 class="settings-group__heading">{group.heading}</h3>
        <div class="settings-rows">
          {#each group.rows as row, rowIndex (row.profile)}
            {@const result = results.get(row.profile)}
            {@const rowId = `integration-${groupIndex}-${rowIndex}`}
            <div class="settings-row" data-focus-scope="integration:{row.profile}">
              <div class="settings-row__text">
                <span class="settings-row__name" id="{rowId}-name">{row.name}</span>
                <span class="settings-row__what">{settings.integrationRowNote(row.name)}</span>
              </div>
              <div class="settings-row__side">
                <span
                  id="{rowId}-state"
                  class="settings-row__state integration-settings__state"
                  class:integration-settings__state--warn={row.stateTone === 'warn'}
                >
                  {#if row.stateTone !== 'none'}
                    <Icon
                      name={row.stateTone === 'ok' ? 'check' : 'triangle-exclamation-point'}
                      size="sm"
                    />
                  {/if}
                  {row.stateLabel}
                </span>
                {#if row.primaryAction}
                  {@const action = row.primaryAction}
                  <button
                    type="button"
                    class="btn btn-secondary"
                    id="{rowId}-primary"
                    aria-labelledby="{rowId}-name {rowId}-primary"
                    data-focus-home
                    data-focus-part="primary"
                    aria-disabled={row.isPrimaryDisabled ? 'true' : undefined}
                    aria-describedby={row.isPrimaryDisabled
                      ? blockIds(rowId, row.refusal !== null, running !== null)
                      : undefined}
                    use:tooltip={row.isPrimaryDisabled && running !== null
                      ? { text: settings.integrationBusy, announcedElsewhere: true }
                      : undefined}
                    on:click={() => onRun(row.profile, action)}>{BUTTON_LABELS[action]}</button
                  >
                {/if}
                {#if row.canRemove}
                  <button
                    type="button"
                    class="btn btn-secondary"
                    id="{rowId}-remove"
                    aria-labelledby="{rowId}-name {rowId}-remove"
                    data-focus-home={row.primaryAction === null ? '' : undefined}
                    data-focus-part="remove"
                    aria-disabled={row.isRemoveDisabled ? 'true' : undefined}
                    aria-describedby={row.isRemoveDisabled ? BUSY_ID : undefined}
                    use:tooltip={row.isRemoveDisabled
                      ? { text: settings.integrationBusy, announcedElsewhere: true }
                      : undefined}
                    on:click={() => onRun(row.profile, 'remove')}>{BUTTON_LABELS.remove}</button
                  >
                {/if}
              </div>
              <details class="settings-row__below settings-more">
                <summary
                  class="settings-more__summary integration-settings__does"
                  id="{rowId}-does"
                  aria-labelledby="{rowId}-name {rowId}-does"
                  data-focus-part="does"
                >
                  <Icon name="chevron-right" size="sm" />
                  <span>{row.does}</span>
                </summary>
                <div class="settings-more__body integration-settings__extra">
                  {#each row.commands as command, index (index)}
                    <code class="settings-mono integration-settings__command">{command}</code>
                  {/each}
                  {#if row.wroteLead}
                    <div>{row.wroteLead}</div>
                  {/if}
                  {#if row.fileWrites !== null}
                    <div>
                      {settings.integrationFileWritesLead}
                      {#each row.fileWrites as write (write.fileKey)}
                        <div class="settings-mono">
                          {write.file} — {settings.integrationFileWriteNames(write.names)}
                        </div>
                      {/each}
                    </div>
                  {/if}
                  {#if row.tomlSetNote}
                    <div>{row.tomlSetNote}</div>
                  {/if}
                  {#if row.entriesNote}
                    <div>{row.entriesNote}</div>
                  {/if}
                  {#if row.entriesTitle}
                    <div class="settings-mono integration-settings__entries">
                      {#each row.entriesTitle as line, index (index)}
                        <div>{line}</div>
                      {/each}
                    </div>
                  {/if}
                </div>
              </details>
              {#if row.reason}
                <div class="settings-row__below integration-settings__extra">{row.reason}</div>
              {/if}
              {#if row.notice}
                <div class="settings-row__below integration-settings__extra">{row.notice}</div>
              {/if}
              {#if row.refusal}
                <p id="{rowId}-refusal" class="settings-row__below settings-notice">
                  <Icon name="circle-exclamation-point" size="sm" />
                  <span>{row.refusal}</span>
                </p>
              {/if}
              {#if result !== undefined}
                {@const outcome = resultLines(result)}
                <pre
                  class="settings-row__below settings-mono integration-settings__result"
                  class:integration-settings__result--failure={outcome.isFailure}>{outcome.text}</pre>
              {/if}
            </div>
          {/each}
        </div>
      </div>
    {/each}
    {#if listed.bridge}
      <p class="settings-intro">{settings.integrationsFooter(listed.bridge)}</p>
    {/if}
  {/if}
</div>

<style>
  .integration-settings__command,
  .integration-settings__entries {
    white-space: pre-wrap;
  }

  .integration-settings__does {
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-regular);
    overflow-wrap: anywhere;
  }

  .integration-settings__state {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  .integration-settings__state--warn {
    color: var(--fg-default);
  }

  .integration-settings__extra {
    color: var(--fg-muted);
    font-size: var(--text-xs);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .integration-settings__result {
    margin: var(--space-1) 0 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background-color: var(--bg-chrome);
    white-space: pre-wrap;
  }

  .integration-settings__result--failure {
    color: var(--danger);
  }
</style>
