<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The Permissions section of the Settings page: renders the rows
   * `approvalToolRows` and `planWithoutReviewRow` derive and reports a switch
   * press. No IPC, no decision of its own -- the shell owns the save state, the
   * failure line, the notice line and every call.
   */
  import type { UiText } from '../display/ui-text';
  import type { ApprovalSettingsInfo } from '../ipc/session-client';
  import Icon from './Icon.svelte';
  import SettingsSwitch from './SettingsSwitch.svelte';
  import {
    approvalSwitchBlock,
    approvalToolRows,
    planWithoutReviewRow,
    type PermissionRow,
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

  const idBase = `approval-settings-${++instanceCount}`;
  const noticeId = `${idBase}-notice`;

  interface ShownRow {
    /** The row's focus scope, which also tells the rows apart. */
    scope: string;
    row: PermissionRow;
    toggle: () => void;
  }

  function shownRows(current: ApprovalSettingsInfo): ShownRow[] {
    const plan = planWithoutReviewRow(current);
    return [
      ...approvalToolRows(current).map((row) => ({
        scope: `tool:${row.id}`,
        row,
        toggle: () => onSetAutoApprove(row.id, !row.isOn),
      })),
      // On means without review, so what is stored is the opposite of the switch.
      { scope: 'gate:plan-review', row: plan, toggle: () => onSetPlanApprovalRequired(plan.isOn) },
    ];
  }

  $: switchBlock = approvalSwitchBlock(isSaving, isReadOnly);
  // A read-only switch is described by the notice above; the fallback covers a read-only section without one.
  $: switchReason =
    switchBlock === 'saving'
      ? settings.saving
      : switchBlock === 'read-only' && !notice
        ? settings.approvalPlaybookUnknown
        : null;
  $: switchReasonId = switchBlock === 'read-only' && notice ? noticeId : null;
</script>

<div class="settings-section approval-settings">
  <p class="settings-intro">{settings.approvalsDescription}</p>
  {#if notice}
    <p id={noticeId} class="settings-notice">
      <Icon name="info" size="sm" />
      <span>{notice}</span>
    </p>
  {/if}
  {#if updateFailure}
    <p class="settings-notice" role="alert">
      <Icon name="circle-exclamation-point" size="sm" />
      <span>{updateFailure}</span>
    </p>
  {/if}
  {#if info}
    <div class="settings-rows">
      {#each shownRows(info) as { scope, row, toggle }, index (scope)}
        {@const rowId = `${idBase}-${index}`}
        <div class="settings-row" data-focus-scope={scope}>
          <div class="settings-row__text">
            <span class="settings-row__name" id="{rowId}-name">{row.name}</span>
            <span class="settings-row__what" id="{rowId}-what">{row.whenOn}</span>
          </div>
          <div class="settings-row__side">
            {#if row.cannotBeUndone}
              <span
                class="settings-row__state settings-row__state--cannot-be-undone"
                id="{rowId}-undo">{settings.approvalCannotBeUndone}</span
              >
            {/if}
            <SettingsSwitch
              checked={row.isOn}
              labelledBy="{rowId}-name"
              describedBy={row.cannotBeUndone ? `${rowId}-what ${rowId}-undo` : `${rowId}-what`}
              data-focus-home
              data-focus-part="switch"
              text={row.stateLabel}
              unavailableReason={switchReason}
              unavailableReasonId={switchReasonId}
              onToggle={toggle}
            />
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  /* The words for the state have one width, so that what is written before them lines up. A narrower
     page leaves that room to the text. */
  @container settings (inline-size >= 720px) {
    .approval-settings :global(.settings-switch__text) {
      min-width: var(--settings-state-column);
      text-align: right;
    }
  }
</style>
