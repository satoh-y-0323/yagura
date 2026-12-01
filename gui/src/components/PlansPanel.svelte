<script lang="ts">
  /**
   * The Board panel: a floating panel with a Tickets and a Plans tab.
   *
   * It owns no IPC and no store: the shell holds the plan ledger and ticket
   * state, the active tab included, and hands them in; every change goes back
   * out through its callbacks.
   */
  import type { ComponentProps } from 'svelte';

  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import PlansAttentionMark from './PlansAttentionMark.svelte';
  import PlanBoard from './PlanBoard.svelte';
  import TicketBoard from './TicketBoard.svelte';
  import TicketDetail from './TicketDetail.svelte';
  import { keepFocus, provideFocusRoot } from './focus-keeper';
  import { closeOnEscape } from './panel-focus';
  import { observeSize } from './observe-size';
  import { PANEL_MIN_SIZE, type PanelSize } from '../plans/panel-size';
  import type { UiText } from '../display/ui-text';
  import type { PlansAttention } from '../plans/plan-board-model';
  import type { PlansTab } from '../tickets/ticket-board-model';
  import { buttons, nav, plans } from '../ui-messages';

  type BoardProps = ComponentProps<typeof PlanBoard>;
  type TicketBoardProps = ComponentProps<typeof TicketBoard>;
  type TicketDetailProps = ComponentProps<typeof TicketDetail>;

  export let planList: BoardProps['planList'];
  export let selectedPlanId: BoardProps['selectedPlanId'];
  export let plan: BoardProps['plan'];
  export let windows: BoardProps['windows'];
  export let onClose: () => void;
  export let onSelectPlan: BoardProps['onSelectPlan'];
  export let onDeletePlan: BoardProps['onDeletePlan'];
  export let onSetTaskAssignment: BoardProps['onSetTaskAssignment'];
  export let onClearTaskAssignment: BoardProps['onClearTaskAssignment'];
  export let onSetPlanOwner: BoardProps['onSetPlanOwner'];
  export let onApprovePlan: BoardProps['onApprovePlan'];
  export let activeTab: PlansTab;
  /** What the Plans tab flags, the same mark the rail's Board button shows. */
  export let plansAttention: PlansAttention;
  export let onSelectTab: (tab: PlansTab) => void;
  export let ticketWorkspaces: TicketBoardProps['workspaces'];
  export let selectedTicketWorkspaceId: TicketBoardProps['selectedWorkspaceId'];
  export let ticketMilestones: TicketBoardProps['milestones'];
  export let ticketMilestoneFilter: TicketBoardProps['milestoneFilter'];
  export let ticketBoard: TicketBoardProps['board'];
  export let ticketConfig: TicketDetailProps['config'];
  /** The ticket whose details replace the board, `null` while the board is shown. */
  export let openTicketNumber: number | null;
  export let openTicket: TicketDetailProps['ticket'];
  export let onSelectTicketWorkspace: TicketBoardProps['onSelectWorkspace'];
  export let onSelectTicketMilestone: TicketBoardProps['onSelectMilestone'];
  export let onOpenTicket: TicketBoardProps['onOpenTicket'];
  export let onCloseTicket: TicketDetailProps['onBack'];
  export let onOpenTicketPlan: TicketDetailProps['onOpenPlan'];
  export let profileOptions: BoardProps['profileOptions'];
  export let size: PanelSize;
  export let maxSize: PanelSize;
  export let onResize: (size: PanelSize) => void;

  const HEADING_ID = 'plans-panel-heading';

  const TABS: readonly { tab: PlansTab; label: UiText }[] = [
    { tab: 'tickets', label: plans.ticketsTab },
    { tab: 'board', label: plans.plansTab },
  ];

  provideFocusRoot();
  keepFocus();
</script>

<section
  class="plans-panel"
  data-focus-root="plans"
  use:closeOnEscape={onClose}
  aria-labelledby={HEADING_ID}
  use:observeSize={{ size, onResize }}
  style:min-width="min({PANEL_MIN_SIZE.width}px, 100vw)"
  style:min-height="min({PANEL_MIN_SIZE.height}px, 100vh)"
  style:max-width="{maxSize.width}px"
  style:max-height="{maxSize.height}px"
>
  <header class="plans-panel__header">
    <h2 id={HEADING_ID} class="plans-panel__heading" tabindex="-1" data-focus-heading>
      {nav.board}
    </h2>
    <div class="plans-panel__tabs">
      {#each TABS as entry (entry.tab)}
        <button
          type="button"
          class="plans-panel__tab"
          aria-pressed={activeTab === entry.tab}
          data-focus-home={activeTab === entry.tab ? '' : undefined}
          on:click={() => onSelectTab(entry.tab)}
          >{entry.label}{#if entry.tab === 'board' && plansAttention !== null}<PlansAttentionMark
              attention={plansAttention}
            />{/if}</button
        >
      {/each}
    </div>
    <IconButton class="plans-panel__close" label={buttons.close} on:click={onClose}
      ><Icon name="x" /></IconButton
    >
  </header>

  <div class="plans-panel__body">
    {#if activeTab === 'tickets'}
      {#if openTicketNumber === null}
        <TicketBoard
          workspaces={ticketWorkspaces}
          selectedWorkspaceId={selectedTicketWorkspaceId}
          milestones={ticketMilestones}
          milestoneFilter={ticketMilestoneFilter}
          board={ticketBoard}
          onSelectWorkspace={onSelectTicketWorkspace}
          onSelectMilestone={onSelectTicketMilestone}
          {onOpenTicket}
        />
      {:else}
        <TicketDetail
          number={openTicketNumber}
          ticket={openTicket}
          config={ticketConfig}
          milestones={ticketMilestones}
          {planList}
          onBack={onCloseTicket}
          onOpenPlan={onOpenTicketPlan}
        />
      {/if}
    {:else if activeTab === 'board'}
      <PlanBoard
        {planList}
        {selectedPlanId}
        {plan}
        {windows}
        {onSelectPlan}
        {onDeletePlan}
        {onSetTaskAssignment}
        {onClearTaskAssignment}
        {onSetPlanOwner}
        {onApprovePlan}
        {profileOptions}
      />
    {/if}
  </div>
</section>

<style>
  .plans-panel {
    position: fixed;
    z-index: 20;
    top: 48px;
    left: 64px;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    resize: both;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    background-color: var(--color-surface);
    box-shadow: var(--shadow-md);
  }

  .plans-panel__header {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-xs) var(--space-sm);
    border-bottom: 1px solid var(--color-border);
  }

  .plans-panel__heading {
    margin: 0 var(--space-sm) 0 0;
    font-size: var(--font-size-sm);
    font-weight: 600;
    color: var(--color-text-primary);
  }

  .plans-panel__heading:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: 2px;
  }

  .plans-panel__tabs {
    flex: 1 1 auto;
    display: flex;
    gap: var(--space-xs);
  }

  .plans-panel__tab {
    /* The attention mark sits beside the label with a gap, never over its letters. */
    display: inline-flex;
    gap: var(--space-xs);
    align-items: center;
    padding: var(--space-xs) var(--space-sm);
    border: none;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
    cursor: pointer;
  }

  .plans-panel__tab[aria-pressed='true'] {
    border-bottom-color: var(--color-primary);
    color: var(--color-text-primary);
  }

  :global(.plans-panel__close) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: none;
    background: none;
    color: var(--color-text-secondary);
    cursor: pointer;
  }

  .plans-panel__body {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: var(--space-sm);
    overflow: hidden;
  }
</style>
