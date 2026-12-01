<script lang="ts">
  /**
   * The Permissions section of the Settings page: renders the rows
   * `approvalToolRows` and `planReviewRow` derive and reports a switch press.
   * No IPC, no decision of its own -- the shell owns the save state, the
   * failure line, the notice line and every call.
   */
  import type { UiText } from '../display/ui-text';
  import type { ApprovalSettingsInfo } from '../ipc/session-client';
  import Icon from './Icon.svelte';
  import SettingsSwitch from './SettingsSwitch.svelte';
  import {
    approvalSwitchBlock,
    approvalToolRows,
    planReviewRow,
    PLAN_REVIEW_GATE_DISPLAY_ID,
  } from '../settings/approval-settings-model';
  import { settings } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let info: ApprovalSettingsInfo | null;
  export let notice: UiText | null;
  export let isReadOnly: boolean;
  export let isSaving: boolean;
  export let updateFailure: UiText | null;
  export let onSetAutoApprove: (tool: string, autoApprove: boolean) => void;
  export let onSetPlanApprovalRequired: (required: boolean) => void;

  const NOTICE_ID = 'approval-settings-notice';

  $: switchBlock = approvalSwitchBlock(isSaving, isReadOnly);
  // A read-only switch is described by the notice above; the fallback covers a read-only section without one.
  $: switchReason =
    switchBlock === 'saving'
      ? settings.saving
      : switchBlock === 'read-only' && !notice
        ? settings.approvalPlaybookUnknown
        : null;
  $: switchReasonId = switchBlock === 'read-only' && notice ? NOTICE_ID : null;
</script>

<div class="approval-settings">
  {#if notice}
    <p id={NOTICE_ID} class="approval-settings__notice">
      <Icon name="info" size="sm" />
      <span>{notice}</span>
    </p>
  {/if}
  <p class="approval-settings__description">{settings.approvalsDescription}</p>
  {#if updateFailure}
    <p class="approval-settings__failure">{updateFailure}</p>
  {/if}
  {#if info}
    {@const toolRows = approvalToolRows(info)}
    {@const plan = planReviewRow(info)}
    <div class="approval-settings__group-head">{settings.approvalToolsHeading}</div>
    <div class="approval-settings__list">
      {#each toolRows as row (row.id)}
        <div class="approval-settings__row" data-focus-scope="tool:{row.id}">
          <div class="approval-settings__name">
            <b>{row.name}</b>
            <span class="approval-settings__id">{row.displayId}</span>
          </div>
          <div class="approval-settings__switch-slot">
            <SettingsSwitch
              checked={row.autoApprove}
              label={settings.approvalToolSwitchLabel(row.name)}
              data-focus-home
              data-focus-part="auto-approve"
              text={row.stateLabel}
              unavailableReason={switchReason}
              unavailableReasonId={switchReasonId}
              onToggle={() => onSetAutoApprove(row.id, !row.autoApprove)}
            />
          </div>
          <div class="approval-settings__what">{row.description}</div>
          {#if row.risk}
            <div
              class="approval-settings__risk"
              class:approval-settings__risk--emphasized={row.isRiskEmphasized}
            >
              {row.risk}
            </div>
          {/if}
        </div>
      {/each}
    </div>
    <div class="approval-settings__group-head">{settings.approvalPlansHeading}</div>
    <div class="approval-settings__list">
      <div class="approval-settings__row" data-focus-scope="gate:plan-review">
        <div class="approval-settings__name">
          <b>{settings.planReviewSwitchLabel}</b>
          <span class="approval-settings__id">{PLAN_REVIEW_GATE_DISPLAY_ID}</span>
        </div>
        <div class="approval-settings__switch-slot">
          <SettingsSwitch
            checked={plan.required}
            label={settings.planReviewSwitchLabel}
            data-focus-home
            data-focus-part="required"
            text={plan.stateLabel}
            unavailableReason={switchReason}
            unavailableReasonId={switchReasonId}
            onToggle={() => onSetPlanApprovalRequired(!plan.required)}
          />
        </div>
        <div class="approval-settings__what">{settings.planReviewDescription}</div>
        {#if plan.risk}
          <div class="approval-settings__risk">{plan.risk}</div>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .approval-settings {
    display: flex;
    flex-direction: column;
    gap: var(--space-sm);
    overflow-y: auto;
  }

  .approval-settings__description {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--font-size-sm);
  }

  /* Why the section cannot be changed: told above it, as information rather than a fault. */
  .approval-settings__notice {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-left: var(--line-width-strong) solid var(--accent);
    border-radius: var(--radius-sm);
    background-color: var(--bg-raised);
    color: var(--fg-default);
    font-size: var(--font-size-sm);
  }

  .approval-settings__notice :global(.icon) {
    margin-top: 2px;
    color: var(--accent);
  }

  .approval-settings__failure {
    margin: 0;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
    border: 1px solid var(--st-approval);
    color: var(--st-approval);
    font-size: var(--font-size-sm);
  }

  .approval-settings__group-head {
    font-size: var(--font-size-xs);
    color: var(--fg-muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .approval-settings__list {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
  }

  .approval-settings__row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: var(--space-xs) var(--space-sm);
    padding: var(--space-sm);
    border-bottom: 1px solid var(--line);
    align-items: center;
  }

  .approval-settings__row:last-child {
    border-bottom: none;
  }

  .approval-settings__name {
    display: flex;
    align-items: baseline;
    gap: var(--space-xs);
    flex-wrap: wrap;
    min-width: 0;
  }

  .approval-settings__id {
    font-family: var(--font-mono);
    font-size: var(--font-size-xs);
    color: var(--fg-muted);
  }

  .approval-settings__switch-slot {
    grid-column: 2;
    grid-row: 1 / span 3;
    display: flex;
    align-items: center;
  }

  .approval-settings__what {
    grid-column: 1;
    font-size: var(--font-size-sm);
    color: var(--fg-muted);
  }

  .approval-settings__risk {
    grid-column: 1;
    font-size: var(--font-size-sm);
    color: var(--fg-muted);
  }

  .approval-settings__risk--emphasized {
    color: var(--st-approval);
  }
</style>
