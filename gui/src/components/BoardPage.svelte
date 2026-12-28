<script lang="ts">
  /**
   * The Board page, shown in the work area in place of the windows: the plans.
   * It owns no IPC and no store: the shell holds the plan ledger and the
   * unapplied edits, and every change goes back out through its callbacks.
   */
  import type { ComponentProps } from 'svelte';

  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import PlansAttentionMark from './PlansAttentionMark.svelte';
  import PlanBoard from './PlanBoard.svelte';
  import { keepFocus, provideFocusRoot } from './focus-keeper';
  import { closeOnEscape } from './panel-focus';
  import type { PlanSummary } from '../ipc/plan-boundary';
  import type { PlansAttention } from '../plans/plan-board-model';
  import { buttons, nav } from '../ui-messages';

  type BoardProps = ComponentProps<typeof PlanBoard>;

  export let onClose: () => void;
  /** What the plans flag, the same mark the sidebar's Board button shows. */
  export let plansAttention: PlansAttention;
  export let planList: PlanSummary[];
  export let selectedPlanId: BoardProps['selectedPlanId'];
  export let plan: BoardProps['plan'];
  export let windows: BoardProps['windows'];
  export let drafts: BoardProps['drafts'];
  export let unappliedPlanIds: BoardProps['unappliedPlanIds'];
  export let ownerAssignmentFailure: BoardProps['ownerAssignmentFailure'];
  export let onSelectPlan: BoardProps['onSelectPlan'];
  export let onDeletePlan: BoardProps['onDeletePlan'];
  export let onPutDraft: BoardProps['onPutDraft'];
  export let onDiscardDraft: BoardProps['onDiscardDraft'];
  export let onSetTaskAssignment: BoardProps['onSetTaskAssignment'];
  export let onClearTaskAssignment: BoardProps['onClearTaskAssignment'];
  export let onSetPlanOwner: BoardProps['onSetPlanOwner'];
  export let onApprovePlan: BoardProps['onApprovePlan'];
  export let onGoToWindow: BoardProps['onGoToWindow'];
  export let profileOptions: BoardProps['profileOptions'];
  export let onReadAttachment: BoardProps['onReadAttachment'];
  export let onCopyText: BoardProps['onCopyText'];

  const HEADING_ID = 'board-page-heading';

  // A panel with nothing to focus is a stop itself, so its text is reached.
  $: isPanelBare = planList.length === 0;

  provideFocusRoot();
  keepFocus();
</script>

<section
  class="board-page"
  data-focus-root="board"
  use:closeOnEscape={onClose}
  aria-labelledby={HEADING_ID}
>
  <header class="board-page__header">
    <h1 id={HEADING_ID} class="board-page__heading" tabindex="-1" data-focus-heading>
      {nav.board}
    </h1>
    {#if plansAttention !== null}
      <PlansAttentionMark attention={plansAttention} />
    {/if}
    <span class="board-page__spacer"></span>
    <IconButton class="board-page__close" label={buttons.close} on:click={onClose}
      ><Icon name="x" /></IconButton
    >
  </header>

  <!-- Focusable only while it holds nothing to focus, so keyboard users can reach its text. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="board-page__panel" tabindex={isPanelBare ? 0 : undefined}>
    <PlanBoard
      {planList}
      {selectedPlanId}
      {plan}
      {windows}
      {drafts}
      {unappliedPlanIds}
      {ownerAssignmentFailure}
      {onSelectPlan}
      {onDeletePlan}
      {onPutDraft}
      {onDiscardDraft}
      {onSetTaskAssignment}
      {onClearTaskAssignment}
      {onSetPlanOwner}
      {onApprovePlan}
      {onGoToWindow}
      {profileOptions}
      {onReadAttachment}
      {onCopyText}
    />
  </div>
</section>

<style>
  /* Fills the work area in place of the windows; the notice lane stays below it. */
  .board-page {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    container-type: inline-size;
    background-color: var(--bg-canvas);
  }

  .board-page__header {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-4);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-4);
    border-bottom: var(--line-width) solid var(--line);
  }

  .board-page__heading {
    margin: 0;
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
  }

  .board-page__heading:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .board-page__spacer {
    flex: 1 1 auto;
  }

  :global(.board-page__close) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: none;
    background: none;
    color: var(--fg-muted);
    cursor: pointer;
  }

  .board-page__panel {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: var(--space-3) var(--space-4);
    overflow: hidden;
  }

  .board-page__panel:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }
</style>
