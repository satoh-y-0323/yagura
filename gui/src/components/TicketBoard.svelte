<script lang="ts">
  /**
   * The Board page's Tickets tab: the workspace and milestone pickers, and one
   * column per ticket state with a card per ticket.
   *
   * It owns no IPC and offers no edits: the shell reads the board and hands
   * it in. Whether a card needs the user is `ticketNeedsYou`'s to say. Ticket
   * text is written by agents; the boundary prepares every part drawn here.
   */
  import type { UiText } from '../display/ui-text';
  import type { PlanSummary } from '../ipc/plan-boundary';
  import type { TicketMilestone, TicketWorkspace } from '../ipc/ticket-boundary';
  import type { ActionId } from '../keymap/key-binding';
  import { chordText } from '../keymap/key-chord';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import type { Keys } from '../keymap/keymap-model';
  import {
    ticketCardScope,
    type TicketBoard,
    type TicketColumn,
  } from '../tickets/ticket-board-model';
  import { ticketNeedsYou, type FlowWindow } from '../tickets/ticket-flow-model';
  import { tickets as text } from '../ui-messages';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let workspaces: TicketWorkspace[];
  export let selectedWorkspaceId: number | null;
  export let milestones: TicketMilestone[];
  /** The milestone the board is narrowed to, `null` for all of them. */
  export let milestoneFilter: string | null;
  /** `null` until the selected workspace has been read. */
  export let board: TicketBoard | null;
  /** Every plan as listed, which says whether a card needs the user. */
  export let planList: readonly PlanSummary[];
  export let windows: readonly FlowWindow[];
  /** The effective keys, so the key an empty board shows is the one that works. */
  export let keys: Keys;
  export let platform: KeyboardPlatform;
  export let onSelectWorkspace: (workspaceId: number) => void;
  export let onSelectMilestone: (milestone: string | null) => void;
  export let onOpenTicket: (ticket: number) => void;
  /** Opens the go-to-window picker, offered by an empty board while a window is open. */
  export let onGoToWindow: () => void;
  /** Opens the new window form, offered by an empty board while no window is open. */
  export let onNewWindow: () => void;

  // An option value cannot be null, and no milestone name is empty.
  const ALL_MILESTONES = '';

  let columns: TicketColumn[];
  $: columns = board !== null && board.kind === 'ready' ? board.columns : [];
  $: ticketCount = columns.reduce((total, column) => total + column.tickets.length, 0);
  // A narrowed board with no ticket is still a board; only a workspace without any is empty.
  $: isEmpty =
    workspaces.length === 0 ||
    (board !== null && board.kind === 'ready' && milestoneFilter === null && ticketCount === 0);
  $: emptyAction = windows.length > 0 ? windowPicker(keys) : newWindowForm(keys);

  interface EmptyAction {
    label: UiText;
    key: UiText | null;
    run: () => void;
  }

  function keyLabel(currentKeys: Keys, action: ActionId): UiText | null {
    const chord = currentKeys[action];
    return chord === null ? null : chordText(chord, platform);
  }

  function windowPicker(currentKeys: Keys): EmptyAction {
    return {
      label: text.goToWindowButton,
      key: keyLabel(currentKeys, 'open-window-picker'),
      run: onGoToWindow,
    };
  }

  function newWindowForm(currentKeys: Keys): EmptyAction {
    return {
      label: text.newWindowButton,
      key: keyLabel(currentKeys, 'open-window-form'),
      run: onNewWindow,
    };
  }
</script>

<div class="ticket-board">
  {#if workspaces.length > 0}
    <div class="ticket-board__picker">
      <select
        class="ticket-board__select ticket-board__workspace"
        aria-label={text.workspaceLabel}
        value={selectedWorkspaceId}
        on:change={(event) => onSelectWorkspace(Number(event.currentTarget.value))}
      >
        {#each workspaces as workspace (workspace.workspace_id)}
          <option value={workspace.workspace_id}
            >{text.workspaceOption(workspace.name, workspace.path)}</option
          >
        {/each}
      </select>
      <select
        class="ticket-board__select"
        aria-label={text.milestoneLabel}
        value={milestoneFilter ?? ALL_MILESTONES}
        on:change={(event) => {
          const value = event.currentTarget.value;
          onSelectMilestone(value === ALL_MILESTONES ? null : value);
        }}
      >
        <option value={ALL_MILESTONES}>{text.allMilestones}</option>
        {#each milestones as milestone (milestone.name)}
          <option value={milestone.name}
            >{text.milestoneWithTitle(milestone.displayName, milestone.title)}</option
          >
        {/each}
      </select>
    </div>

    {#if board !== null && board.kind === 'unconfigured'}
      <p class="ticket-board__problem" role="status">
        {text.unconfigured(board.reason)}
      </p>
    {:else if board !== null && selectedWorkspaceId !== null && !isEmpty}
      <p class="ticket-board__note">{text.boardNote(ticketCount, milestones.length)}</p>
      <div class="ticket-board__columns">
        {#each columns as column (column.state)}
          <section class="ticket-board__column" data-configured={column.configured}>
            <h2 class="ticket-board__state">
              <span>{column.displayState}</span>
              <span class="ticket-board__count">{column.tickets.length}</span>
            </h2>
            <ul class="ticket-board__cards">
              {#each column.tickets as summary (summary.number)}
                <li data-focus-scope={ticketCardScope(selectedWorkspaceId, summary.number)}>
                  <button
                    type="button"
                    class="ticket-card"
                    data-focus-home
                    on:click={() => onOpenTicket(summary.number)}
                  >
                    <span class="ticket-card__head">
                      <span class="ticket-card__number">{text.ticketLabel(summary.number)}</span>
                      <span class="ticket-card__title">{summary.title}</span>
                    </span>
                    {#if ticketNeedsYou({ workspace_id: selectedWorkspaceId, number: summary.number }, planList, windows)}
                      <span class="ticket-card__needs-you"
                        ><Icon name="shield-exclamation-point" size="xs" />{text.needsYouMark}</span
                      >
                    {/if}
                    {#each summary.fields as field (field.name)}
                      <span class="ticket-card__field"
                        ><span class="ticket-card__field-name">{field.displayName}</span>: {field.value}</span
                      >
                    {/each}
                    {#if summary.displayMilestone !== null || summary.plan_count > 0}
                      <span class="ticket-card__meta">
                        {#if summary.displayMilestone !== null}
                          <span class="ticket-card__chip">{summary.displayMilestone}</span>
                        {/if}
                        {#if summary.plan_count > 0}
                          <span>{text.planCount(summary.plan_count)}</span>
                        {/if}
                      </span>
                    {/if}
                  </button>
                </li>
              {/each}
            </ul>
            {#if column.truncated}
              <p class="ticket-board__more">{text.columnTruncated}</p>
            {/if}
          </section>
        {/each}
      </div>
    {/if}
  {/if}
  {#if isEmpty}
    <!-- No message for an AI is made here: the user asks in a window, in their own words. -->
    <div class="work-state ticket-board__empty">
      <span class="work-state__icon"><Icon name="ticket" size="xl" /></span>
      <h2 class="work-state__title">{text.emptyTitle}</h2>
      <p class="work-state__body">{text.emptyDetail}</p>
      <button
        type="button"
        class="btn btn-secondary ticket-board__empty-action"
        on:click={emptyAction.run}
      >
        {emptyAction.label}
        {#if emptyAction.key !== null}<kbd class="key-hint">{emptyAction.key}</kbd>{/if}
      </button>
    </div>
  {/if}
</div>

<style>
  .ticket-board {
    display: flex;
    flex-direction: column;
    gap: var(--space-sm);
    min-height: 0;
    flex: 1 1 auto;
  }

  .ticket-board__picker {
    display: flex;
    gap: var(--space-sm);
    align-items: center;
  }

  .ticket-board__select {
    min-width: 0;
  }

  .ticket-board__workspace {
    flex: 1 1 auto;
  }

  .ticket-board__note,
  .ticket-board__more {
    margin: 0;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }

  .ticket-board__problem {
    margin: 0;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    background-color: var(--st-approval-tint);
    color: var(--fg-default);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }

  .ticket-board__columns {
    flex: 1 1 auto;
    display: flex;
    gap: var(--space-sm);
    overflow: auto;
    min-height: 0;
  }

  .ticket-board__column {
    flex: 0 0 200px;
    display: flex;
    flex-direction: column;
    gap: var(--space-xs);
  }

  .ticket-board__state {
    margin: 0;
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: var(--space-xs);
    font-size: var(--font-size-xs);
    font-weight: 600;
    color: var(--color-text-secondary);
    overflow-wrap: anywhere;
  }

  .ticket-board__count {
    padding: 0 var(--space-xs);
    border-radius: var(--radius-sm);
    background-color: var(--color-surface);
    border: 1px solid var(--color-border);
    font-weight: 400;
    font-variant-numeric: tabular-nums;
  }

  .ticket-board__cards {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-xs);
  }

  .ticket-card {
    display: flex;
    flex-direction: column;
    gap: var(--space-xs);
    width: 100%;
    padding: var(--space-sm);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    background-color: var(--color-background);
    color: inherit;
    font: inherit;
    font-size: var(--font-size-sm);
    text-align: left;
    cursor: pointer;
  }

  .ticket-card:hover {
    border-color: var(--color-text-secondary);
  }

  .ticket-card__head {
    display: flex;
    gap: var(--space-xs);
    align-items: baseline;
  }

  .ticket-card__number {
    flex: 0 0 auto;
    font-family: var(--font-mono);
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }

  .ticket-card__title {
    font-weight: 600;
    color: var(--color-text-primary);
    overflow-wrap: anywhere;
  }

  /* A field value may run to several lines; the card shows its start and the
     ticket's details show all of it. */
  .ticket-card__field {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }

  .ticket-card__field-name {
    font-weight: 600;
    color: var(--color-text-primary);
  }

  .ticket-card__meta {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-xs);
    align-items: center;
    font-size: var(--font-size-xs);
    color: var(--color-text-secondary);
  }

  .ticket-board__empty {
    align-self: center;
    width: min(440px, 100%);
    margin-block: var(--space-6);
  }

  .ticket-board__empty-action {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }

  /* An icon and a word, so the mark never rests on its colour alone. */
  .ticket-card__needs-you {
    display: inline-flex;
    align-self: flex-start;
    align-items: center;
    gap: var(--space-1);
    padding: 0 var(--space-1_5);
    border: var(--line-width) solid var(--st-approval);
    border-radius: var(--radius-sm);
    background-color: var(--st-approval-tint);
    color: var(--fg-default);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .ticket-card__needs-you :global(svg) {
    color: var(--st-approval);
  }

  .ticket-card__chip {
    padding: 0 var(--space-xs);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
  }
</style>
