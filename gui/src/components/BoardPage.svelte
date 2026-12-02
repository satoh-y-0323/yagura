<script lang="ts">
  /**
   * The Board page, shown in the work area in place of the windows: a Tickets
   * and a Plans tab. It owns no IPC and no store: the shell holds the tab
   * shown, the plan ledger, the unapplied edits and the ticket state, and
   * every change goes back out through its callbacks.
   */
  import type { ComponentProps } from 'svelte';

  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import PlansAttentionMark from './PlansAttentionMark.svelte';
  import PlanBoard from './PlanBoard.svelte';
  import TicketBoard from './TicketBoard.svelte';
  import TicketFlow from './TicketFlow.svelte';
  import { keepFocus, provideFocusRoot } from './focus-keeper';
  import { closeOnEscape } from './panel-focus';
  import type { UiText } from '../display/ui-text';
  import type { PlanSummary, TicketRef } from '../ipc/plan-boundary';
  import type { TicketWorkspace } from '../ipc/ticket-boundary';
  import type { PlansAttention } from '../plans/plan-board-model';
  import type { PlansTab } from '../tickets/ticket-board-model';
  import { buttons, nav, plans } from '../ui-messages';

  type BoardProps = ComponentProps<typeof PlanBoard>;
  type TicketBoardProps = ComponentProps<typeof TicketBoard>;
  type TicketFlowProps = ComponentProps<typeof TicketFlow>;

  export let onClose: () => void;
  export let activeTab: PlansTab;
  /** What the Plans tab flags, the same mark the rail's Board button shows. */
  export let plansAttention: PlansAttention;
  /** Selects a tab: pressed, or Enter or Space on it. The arrow keys only move focus. */
  export let onSelectTab: (tab: PlansTab) => void;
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
  export let ticketWorkspaces: TicketWorkspace[];
  export let selectedTicketWorkspaceId: TicketBoardProps['selectedWorkspaceId'];
  export let ticketMilestones: TicketBoardProps['milestones'];
  export let ticketMilestoneFilter: TicketBoardProps['milestoneFilter'];
  export let ticketBoard: TicketBoardProps['board'];
  export let ticketConfig: TicketFlowProps['config'];
  export let keys: TicketBoardProps['keys'];
  export let platform: TicketBoardProps['platform'];
  /**
   * The ticket whose flow replaces the board in the Tickets tab, `null` while the
   * board is shown. Selecting the other tab leaves it open.
   */
  export let openFlow: TicketRef | null;
  export let openTicket: TicketFlowProps['ticket'];
  export let flowTicketReading: TicketFlowProps['ticketReading'];
  export let flowPlans: TicketFlowProps['plans'];
  export let onSelectTicketWorkspace: TicketBoardProps['onSelectWorkspace'];
  export let onSelectTicketMilestone: TicketBoardProps['onSelectMilestone'];
  export let onOpenTicket: TicketBoardProps['onOpenTicket'];
  export let onGoToWindowPicker: TicketBoardProps['onGoToWindow'];
  export let onNewWindow: TicketBoardProps['onNewWindow'];
  export let onCloseTicket: TicketFlowProps['onBack'];
  export let onReviewTicketPlan: TicketFlowProps['onReviewPlan'];

  const HEADING_ID = 'board-page-heading';
  const PANEL_ID = 'board-page-panel';

  const TABS: readonly { tab: PlansTab; label: UiText }[] = [
    { tab: 'tickets', label: plans.ticketsTab },
    { tab: 'board', label: plans.plansTab },
  ];

  const tabId = (tab: PlansTab): string => `board-page-tab-${tab}`;

  // The tab the arrow keys moved focus to, `null` while focus has not left the
  // selected one: focus entering the tabs lands on the selected tab.
  let rovingTab: PlansTab | null = null;
  let tabList: HTMLElement | undefined;
  let tabButtons: (HTMLButtonElement | undefined)[] = [];

  $: stopTab = rovingTab ?? activeTab;
  // A panel with nothing to focus is a stop itself, so its text is reached. The
  // Tickets tab always offers a picker or the empty board's button.
  $: isPanelBare = activeTab === 'board' && planList.length === 0;

  function moveTabFocus(event: KeyboardEvent): void {
    const at = TABS.findIndex((entry) => entry.tab === stopTab);
    const last = TABS.length - 1;
    const next =
      event.key === 'ArrowRight'
        ? at === last
          ? 0
          : at + 1
        : event.key === 'ArrowLeft'
          ? at === 0
            ? last
            : at - 1
          : event.key === 'Home'
            ? 0
            : event.key === 'End'
              ? last
              : null;
    const entry = next === null ? undefined : TABS[next];
    if (next === null || entry === undefined) {
      return;
    }
    event.preventDefault();
    rovingTab = entry.tab;
    tabButtons[next]?.focus();
  }

  function selectTab(tab: PlansTab): void {
    rovingTab = null;
    onSelectTab(tab);
  }

  function leaveTabs(event: FocusEvent): void {
    const into = event.relatedTarget;
    if (!(into instanceof Node) || tabList?.contains(into) !== true) {
      rovingTab = null;
    }
  }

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
    <div bind:this={tabList} class="board-page__tabs" role="tablist" aria-labelledby={HEADING_ID}>
      {#each TABS as entry, index (entry.tab)}
        <button
          bind:this={tabButtons[index]}
          type="button"
          id={tabId(entry.tab)}
          class="board-page__tab"
          role="tab"
          aria-selected={activeTab === entry.tab}
          tabindex={stopTab === entry.tab ? 0 : -1}
          data-focus-home={activeTab === entry.tab ? '' : undefined}
          on:click={() => selectTab(entry.tab)}
          on:keydown={moveTabFocus}
          on:focusout={leaveTabs}
          >{entry.label}{#if entry.tab === 'board' && plansAttention !== null}<PlansAttentionMark
              attention={plansAttention}
            />{/if}</button
        >
      {/each}
    </div>
    <IconButton class="board-page__close" label={buttons.close} on:click={onClose}
      ><Icon name="x" /></IconButton
    >
  </header>

  <div
    id={PANEL_ID}
    class="board-page__panel"
    role="tabpanel"
    aria-labelledby={tabId(activeTab)}
    tabindex={isPanelBare ? 0 : undefined}
  >
    {#if activeTab === 'tickets'}
      {#if openFlow === null}
        <TicketBoard
          workspaces={ticketWorkspaces}
          selectedWorkspaceId={selectedTicketWorkspaceId}
          milestones={ticketMilestones}
          milestoneFilter={ticketMilestoneFilter}
          board={ticketBoard}
          {planList}
          {windows}
          {keys}
          {platform}
          onSelectWorkspace={onSelectTicketWorkspace}
          onSelectMilestone={onSelectTicketMilestone}
          {onOpenTicket}
          onGoToWindow={onGoToWindowPicker}
          {onNewWindow}
        />
      {:else}
        <TicketFlow
          workspaceId={openFlow.workspace_id}
          number={openFlow.number}
          ticket={openTicket}
          ticketReading={flowTicketReading}
          plans={flowPlans}
          {windows}
          config={ticketConfig}
          milestones={ticketMilestones}
          onBack={onCloseTicket}
          onReviewPlan={onReviewTicketPlan}
          {onGoToWindow}
        />
      {/if}
    {:else}
      <PlanBoard
        {planList}
        {selectedPlanId}
        {plan}
        {windows}
        workspaces={ticketWorkspaces}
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
      />
    {/if}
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
    padding: var(--space-2) var(--space-2) 0 var(--space-4);
    border-bottom: var(--line-width) solid var(--line);
  }

  .board-page__heading {
    margin: 0;
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
  }

  .board-page__heading:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .board-page__tabs {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    gap: var(--space-1);
    align-self: stretch;
  }

  .board-page__tab {
    position: relative;
    display: inline-flex;
    gap: var(--space-1);
    align-items: center;
    padding: var(--space-2) var(--space-2);
    border: none;
    background: none;
    color: var(--fg-muted);
    font: inherit;
    font-size: var(--text-sm);
    white-space: nowrap;
    cursor: pointer;
  }

  .board-page__tab:hover {
    color: var(--fg-default);
  }

  .board-page__tab:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: -2px;
  }

  .board-page__tab[aria-selected='true'] {
    color: var(--fg-default);
    font-weight: var(--weight-semibold);
  }

  /* Drawn over the header's own line, so selecting a tab never changes its size. */
  .board-page__tab[aria-selected='true']::after {
    content: '';
    position: absolute;
    right: 0;
    bottom: calc(var(--line-width) * -1);
    left: 0;
    border-block-end: var(--line-width-strong) solid var(--accent);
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
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: -2px;
  }

  /* Forced colours keep a border but pick its colour, so the selected tab names its own. */
  @media (forced-colors: active) {
    .board-page__tab[aria-selected='true']::after {
      border-block-end-color: Highlight;
    }
  }
</style>
