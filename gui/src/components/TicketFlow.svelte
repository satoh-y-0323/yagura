<script lang="ts">
  /**
   * One ticket's flow in the Board page's Tickets tab: the ticket, the plans
   * made from it, the work of those plans and the results, with what needs the
   * user next.
   *
   * It owns no IPC, offers no edits and approves nothing: what the flow shows
   * and whose turn it is come from `buildTicketFlow`. Ticket and plan text is
   * written by agents; the boundary prepares every part drawn here.
   */
  import Icon from './Icon.svelte';
  import StatusBadge from './StatusBadge.svelte';
  import type {
    Ticket,
    TicketConfig,
    TicketFieldName,
    TicketFieldValue,
    TicketMilestone,
  } from '../ipc/ticket-boundary';
  import type { UiText } from '../display/ui-text';
  import type { DisplayBlock, DisplayLine } from '../display/untrusted-text';
  import { describeRecordedTime, plans as plansText, tickets as text } from '../ui-messages';
  import {
    FLOW_PLANS_SCOPE,
    FLOW_WORK_SCOPE,
    flowPlanScope,
    flowTaskScope,
    ticketFlowScope,
  } from '../tickets/ticket-board-model';
  import {
    buildTicketFlow,
    type FlowNoTurn,
    type FlowPlanRead,
    type FlowPlanReads,
    type FlowWindow,
    type TicketFlowStage,
  } from '../tickets/ticket-flow-model';
  import type { BoardWindow } from '../plans/plan-board-model';
  import { STATUS_PRESENTATION } from '../status-presentation';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  type FlowWindowEntry = FlowWindow & BoardWindow;
  type StageOf<K extends TicketFlowStage['kind']> = Extract<TicketFlowStage, { kind: K }>;

  export let workspaceId: number;
  /** The number of the ticket shown, known from its card before the ticket is read. */
  export let number: number;
  /** `null` while the ticket is being read. */
  export let ticket: Ticket | null;
  /** Whether the ticket drawn is being read again, so it may be stale. */
  export let ticketReading: boolean;
  /** The ticket's plans as read, keyed by plan id. */
  export let plans: ReadonlyMap<string, FlowPlanRead>;
  export let windows: readonly FlowWindowEntry[];
  /** The user's ticket settings, `null` when they could not be read. */
  export let config: TicketConfig | null;
  export let milestones: TicketMilestone[];
  export let onBack: () => void;
  /** Shows a plan on the Plans tab; the flow approves nothing. */
  export let onReviewPlan: (planId: string) => void;
  /** Takes the user to a window; the page closes as the window comes forward. */
  export let onGoToWindow: (windowId: string) => void;

  interface FieldRow extends TicketFieldName {
    /** `null` for a field the state requires that has no value. */
    value: DisplayBlock | null;
  }

  $: flow = ticket === null ? null : buildTicketFlow(ticket, plans, windows, ticketReading);
  $: stages = splitStages(flow === null ? [] : flow.stages);
  $: head = stages.ticket;
  $: planStage = stages.plans;
  $: workStage = stages.work;
  $: resultStage = stages.results;
  let byWindowId: ReadonlyMap<string, FlowWindowEntry>;
  $: byWindowId = new Map(windows.map((entry) => [entry.windowId, entry]));
  let unknownEntries: readonly FlowWindowEntry[];
  $: unknownEntries =
    flow === null ? [] : flow.unknownWindows.flatMap((id) => liveWindow(byWindowId, id) ?? []);
  $: nextWindow =
    flow?.nextForYou?.kind === 'window' ? liveWindow(byWindowId, flow.nextForYou.windowId) : null;
  // The row takes the colour of what waits: a plan waits for approval, a window as its status says.
  $: nextTone =
    flow?.nextForYou?.kind === 'plan'
      ? 'approval'
      : nextWindow !== null
        ? STATUS_PRESENTATION[nextWindow.detected.status].role
        : undefined;
  $: readablePlanCount =
    planStage === null ? 0 : planStage.rows.filter((row) => row.kind === 'plan').length;

  interface Stages {
    ticket: StageOf<'ticket'> | null;
    plans: StageOf<'plans'> | null;
    work: StageOf<'work'> | null;
    results: StageOf<'results'> | null;
  }

  function splitStages(all: readonly TicketFlowStage[]): Stages {
    const split: Stages = { ticket: null, plans: null, work: null, results: null };
    for (const stage of all) {
      switch (stage.kind) {
        case 'ticket':
          split.ticket = stage;
          break;
        case 'plans':
          split.plans = stage;
          break;
        case 'work':
          split.work = stage;
          break;
        case 'results':
          split.results = stage;
          break;
      }
    }
    return split;
  }

  function liveWindow(
    entries: ReadonlyMap<string, FlowWindowEntry>,
    windowId: string | null
  ): FlowWindowEntry | null {
    return windowId === null ? null : (entries.get(windowId) ?? null);
  }

  function planTitle(
    readPlans: ReadonlyMap<string, FlowPlanRead>,
    planId: string
  ): DisplayLine | null {
    const read = readPlans.get(planId);
    return read === undefined || read === 'unreadable' || read === 'gone' ? null : read.title;
  }

  function noTurnText(noTurn: Exclude<FlowNoTurn, null>): UiText {
    switch (noTurn) {
      case 'nothing':
        return text.nothingNeedsYou;
      case 'reading':
        return text.plansReading;
      case 'unreadable':
        return text.nextForYouUnreadable;
    }
  }

  function noWorkText(planReads: FlowPlanReads): UiText {
    switch (planReads) {
      case 'read':
        return text.noWork;
      case 'reading':
        return text.plansReading;
      case 'unreadable':
        return text.workUnreadable;
    }
  }

  // The fields the state requires come first, in the settings' order, then
  // any other value the ticket still carries.
  function fieldRows(
    state: string,
    values: readonly TicketFieldValue[],
    settings: TicketConfig | null
  ): FieldRow[] {
    const required = settings?.states.find((entry) => entry.name === state)?.requires ?? [];
    const requiredNames = new Set(required.map((field) => field.name));
    const valueOf = (name: string): DisplayBlock | null =>
      values.find((field) => field.name === name)?.value ?? null;
    const others = values
      .filter((field) => !requiredNames.has(field.name))
      .sort((left, right) => (left.name < right.name ? -1 : left.name > right.name ? 1 : 0));
    return [...required.map((field) => ({ ...field, value: valueOf(field.name) })), ...others];
  }

  function milestoneLabel(
    known: readonly TicketMilestone[],
    name: string,
    shownName: DisplayLine
  ): UiText | DisplayLine {
    const milestone = known.find((entry) => entry.name === name);
    return milestone === undefined
      ? shownName
      : text.milestoneWithTitle(shownName, milestone.title);
  }

  function resultTime(at: number): UiText | null {
    return describeRecordedTime(at / 1000);
  }
</script>

<div class="ticket-flow ring-room" data-focus-scope={ticketFlowScope(workspaceId, number)}>
  <button type="button" class="ticket-flow__back" data-focus-part="back" on:click={onBack}
    ><Icon name="arrow-left" size="xs" /> {text.backButton}</button
  >

  <!-- Drawn while the ticket is read, so opening a card has a place to land at once. -->
  <div class="ticket-flow__head">
    <h2 class="ticket-flow__headline" tabindex="-1" data-focus-heading data-focus-home>
      <span class="ticket-flow__number">{text.ticketLabel(number)}</span>
      {#if ticket !== null}<span class="ticket-flow__title">{ticket.title}</span>{/if}
    </h2>
    {#if head !== null}
      <span class="ticket-flow__tag">{head.displayState}</span>
      {#if head.milestone !== null && head.displayMilestone !== null}
        <span class="ticket-flow__tag"
          >{milestoneLabel(milestones, head.milestone, head.displayMilestone)}</span
        >
      {/if}
    {/if}
  </div>

  {#if flow !== null}
    <div class="ticket-flow__next" data-tone={nextTone}>
      <span class="ticket-flow__next-label">{text.nextForYouLabel}</span>
      {#if flow.nextForYou?.kind === 'plan'}
        {@const planId = flow.nextForYou.planId}
        <span class="ticket-flow__next-what">{planTitle(plans, planId)}</span>
        <button type="button" class="btn btn-primary" on:click={() => onReviewPlan(planId)}
          >{text.reviewPlanButton}</button
        >
      {:else if nextWindow !== null}
        {@const windowId = nextWindow.windowId}
        <button type="button" class="btn btn-primary" on:click={() => onGoToWindow(windowId)}
          >{text.goToNamedWindow(nextWindow.displayName)}</button
        >
      {:else if flow.noTurn !== null}
        <span class="ticket-flow__next-what">{noTurnText(flow.noTurn)}</span>
      {/if}
      <!-- An unknown status is never counted as nothing to do: it is said, with the way to look. -->
      {#if unknownEntries.length > 0}
        <span class="ticket-flow__unknown">{text.unknownWindows(unknownEntries.length)}</span>
        {#each unknownEntries as entry (entry.windowId)}
          <button
            type="button"
            class="ticket-flow__window"
            on:click={() => onGoToWindow(entry.windowId)}
          >
            <StatusBadge status={entry.detected.status} variant="icon" />
            <span class="ticket-flow__window-name">{text.goToNamedWindow(entry.displayName)}</span>
          </button>
        {/each}
      {/if}
    </div>
  {/if}

  {#if head !== null}
    {@const fields = fieldRows(head.state, head.fields, config)}
    <section class="ticket-flow__stage">
      <h3 class="ticket-flow__heading">{text.ticketHeading}</h3>
      <div class="ticket-flow__stage-body">
        <p class="ticket-flow__text">{head.body}</p>
        {#if fields.length === 0}
          <p class="ticket-flow__muted">{text.noRequiredFields}</p>
        {:else}
          <dl class="ticket-flow__fields">
            {#each fields as row (row.name)}
              <dt>{row.displayName}</dt>
              <dd class:ticket-flow__muted={row.value === null}>{row.value ?? text.fieldNotSet}</dd>
            {/each}
          </dl>
        {/if}
      </div>
    </section>
  {/if}

  {#if planStage !== null}
    <section class="ticket-flow__stage">
      <h3 class="ticket-flow__heading">{text.plansHeading}</h3>
      <div class="ticket-flow__stage-body">
        {#if planStage.empty}
          <p class="ticket-flow__muted">{text.noPlanYet}</p>
        {:else if planStage.rows.length === 0 && flow?.planReads === 'reading'}
          <p class="ticket-flow__muted">{text.plansReading}</p>
        {:else}
          <ul class="ticket-flow__rows" data-focus-scope={FLOW_PLANS_SCOPE}>
            {#each planStage.rows as row (row.planId)}
              <li class="ticket-flow__row" data-focus-scope={flowPlanScope(row.planId)}>
                {#if row.kind === 'plan'}
                  {@const owner = liveWindow(byWindowId, row.plan.owner_window)}
                  <span class="ticket-flow__row-title" tabindex="-1" data-focus-home
                    >{row.plan.title}</span
                  >
                  <span class="ticket-flow__row-part">
                    {#if owner !== null}
                      <StatusBadge status={owner.detected.status} variant="label" />
                      <span class="ticket-flow__window-name">{owner.displayName}</span>
                    {:else}
                      <span class="ticket-flow__muted">{text.noOwner}</span>
                    {/if}
                  </span>
                  {#if row.plan.review === 'pending'}
                    <span class="ticket-flow__tag" data-review="pending">{text.reviewPending}</span>
                  {:else if row.plan.review === 'approved'}
                    <span class="ticket-flow__tag">{text.reviewApproved}</span>
                  {/if}
                  <span class="ticket-flow__muted"
                    >{text.planProgress(
                      row.progress.tasks,
                      row.progress.succeeded,
                      row.progress.failed
                    )}</span
                  >
                  <button
                    type="button"
                    class="btn btn-secondary ticket-flow__row-action"
                    on:click={() => onReviewPlan(row.planId)}>{text.reviewPlanButton}</button
                  >
                {:else}
                  <span
                    class="ticket-flow__row-title ticket-flow__muted"
                    tabindex="-1"
                    data-focus-home>{text.planUnreadable}</span
                  >
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    </section>
  {/if}

  {#if workStage !== null}
    <section class="ticket-flow__stage">
      <h3 class="ticket-flow__heading">{text.workHeading}</h3>
      <div class="ticket-flow__stage-body">
        {#if workStage.rows.length === 0}
          <p class="ticket-flow__muted">{noWorkText(flow?.planReads ?? 'reading')}</p>
        {:else}
          <ul class="ticket-flow__rows" data-focus-scope={FLOW_WORK_SCOPE}>
            {#each workStage.rows as row (flowTaskScope(row.planId, row.taskId))}
              {@const taskWindow = liveWindow(byWindowId, row.task.window_id)}
              <li class="ticket-flow__row" data-focus-scope={flowTaskScope(row.planId, row.taskId)}>
                <span class="ticket-flow__row-title" tabindex="-1" data-focus-home
                  >{row.task.title}</span
                >
                {#if readablePlanCount > 1}
                  <span class="ticket-flow__muted">{planTitle(plans, row.planId)}</span>
                {/if}
                {#if taskWindow !== null}
                  {@const windowId = taskWindow.windowId}
                  <button
                    type="button"
                    class="ticket-flow__window"
                    on:click={() => onGoToWindow(windowId)}
                  >
                    <StatusBadge status={taskWindow.detected.status} variant="label" />
                    <span class="ticket-flow__window-name">{taskWindow.displayName}</span>
                  </button>
                {:else}
                  <span class="ticket-flow__muted">—</span>
                {/if}
                {#if row.task.report !== null}
                  <span class="ticket-flow__report">
                    <span class="ticket-flow__outcome"
                      >{row.task.report.outcome === 'succeeded'
                        ? plansText.reportSucceeded
                        : plansText.reportFailed}</span
                    >
                    <span class="ticket-flow__summary">{row.task.report.summary}</span>
                  </span>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    </section>
  {/if}

  {#if resultStage !== null}
    <section class="ticket-flow__stage">
      <h3 class="ticket-flow__heading">{text.resultsHeading}</h3>
      <div class="ticket-flow__stage-body">
        {#if resultStage.results.length === 0}
          <p class="ticket-flow__muted">{text.noResults}</p>
        {:else}
          <ul class="ticket-flow__results">
            {#each resultStage.results as result (result.seq)}
              <li>
                <time class="ticket-flow__time">{resultTime(result.at)}</time>
                <span class="ticket-flow__text">{result.text}</span>
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    </section>
  {/if}
</div>

<style>
  .ticket-flow {
    flex: 1 1 auto;
    min-height: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .ticket-flow__back,
  .ticket-flow__window {
    display: inline-flex;
    gap: var(--space-1);
    align-items: center;
    padding: var(--space-0_5) var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-raised);
    color: var(--fg-default);
    font: inherit;
    font-size: var(--text-sm);
    cursor: pointer;
  }

  .ticket-flow__back {
    align-self: flex-start;
  }

  .ticket-flow__back:hover,
  .ticket-flow__window:hover {
    background-color: var(--bg-hover);
  }

  .ticket-flow__back:focus-visible,
  .ticket-flow__window:focus-visible,
  .ticket-flow__headline:focus-visible,
  .ticket-flow__row-title:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .ticket-flow__head {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: baseline;
  }

  /* The heading's ring surrounds the number and the title together. */
  .ticket-flow__headline {
    display: inline-flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: baseline;
    min-width: 0;
    margin: 0;
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
  }

  .ticket-flow__number,
  .ticket-flow__time {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    font-weight: var(--weight-regular);
    color: var(--fg-muted);
  }

  .ticket-flow__title {
    overflow-wrap: anywhere;
  }

  .ticket-flow__tag {
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .ticket-flow__tag[data-review='pending'] {
    border-color: var(--st-approval);
    background-color: var(--st-approval-tint);
    color: var(--fg-default);
  }

  .ticket-flow__next {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-raised);
    font-size: var(--text-sm);
  }

  /* The left line says the row waits on the user even where colours are forced. */
  .ticket-flow__next[data-tone='approval'] {
    border-left: 3px solid var(--st-approval);
    background-color: var(--st-approval-tint);
  }

  .ticket-flow__next[data-tone='input'] {
    border-left: 3px solid var(--st-input);
    background-color: var(--st-input-tint);
  }

  .ticket-flow__next-label {
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
  }

  .ticket-flow__next-what {
    min-width: 0;
    color: var(--fg-default);
    overflow-wrap: anywhere;
  }

  .ticket-flow__unknown {
    color: var(--fg-muted);
  }

  /* Each stage's heading sits in a column to the left of its content. */
  .ticket-flow__stage {
    display: grid;
    grid-template-columns: 110px minmax(0, 1fr);
    gap: var(--space-2) var(--space-4);
    padding-top: var(--space-3);
    border-top: var(--line-width) solid var(--line);
  }

  .ticket-flow__heading {
    margin: 0;
    font-size: var(--text-2xs);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--fg-muted);
  }

  .ticket-flow__stage-body {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  @container (inline-size < 640px) {
    .ticket-flow__stage {
      grid-template-columns: minmax(0, 1fr);
    }
  }

  .ticket-flow__text {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    color: var(--fg-default);
  }

  .ticket-flow__muted {
    margin: 0;
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .ticket-flow__fields {
    margin: 0;
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-0_5) var(--space-2);
  }

  .ticket-flow__fields dt {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .ticket-flow__fields dd {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .ticket-flow__rows,
  .ticket-flow__results {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .ticket-flow__row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-raised);
  }

  .ticket-flow__row-title {
    flex: 1 1 auto;
    min-width: 0;
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
    overflow-wrap: anywhere;
  }

  .ticket-flow__row-part {
    display: inline-flex;
    gap: var(--space-1);
    align-items: center;
  }

  .ticket-flow__row-action {
    margin-left: auto;
  }

  .ticket-flow__window-name {
    overflow-wrap: anywhere;
  }

  .ticket-flow__report {
    flex: 1 1 100%;
    display: flex;
    gap: var(--space-2);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .ticket-flow__outcome {
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
  }

  .ticket-flow__summary {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .ticket-flow__results li {
    display: flex;
    flex-direction: column;
    padding-left: var(--space-2);
    border-left: var(--line-width-strong) solid var(--line);
  }

  @media (forced-colors: active) {
    .ticket-flow__next[data-tone='approval'],
    .ticket-flow__next[data-tone='input'] {
      border-left-color: Highlight;
    }
  }
</style>
