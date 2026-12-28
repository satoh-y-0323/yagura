<script lang="ts">
  /**
   * The plan the Board page shows: what waits for the user's review, and its tasks in three
   * columns -- under way, still to come, done. A task's details, and the text read from them,
   * open in the pane on the right.
   *
   * It owns no IPC: the plan, the windows and the unapplied edits are handed in, and every
   * change goes back out. Which task the pane shows is its only state of its own.
   */
  import { afterUpdate, beforeUpdate, tick } from 'svelte';

  import type { UiText } from '../display/ui-text';
  import type { AttachmentPart, PlanInfo, PlanTaskInfo } from '../ipc/plan-boundary';
  import {
    assignmentFromEditor,
    editorFieldsOf,
    planOwner,
    planScope,
    reviewBannerKind,
    taskOpenRefusal,
    unappliedTaskIds,
    type BoardWindow,
    type EditorFields,
  } from '../plans/plan-board-model';
  import {
    PANE_OVERLAY_BELOW,
    readingSourceOf,
    type ReadingKind,
    type ReadingSource,
  } from '../plans/reading-pane-model';
  import type { PlanRewrite } from '../plans/seen-plans';
  import {
    TASK_STAGES,
    dependenciesOf,
    startsLine,
    waitsForYou,
    type StagedTask,
    type StagedTasks,
    type TaskStage,
  } from '../plans/task-stages';
  import { mappedLaunchOptionValues } from '../profile/launch-profile-choices';
  import { waitAt, type LampLevel } from '../sidebar/lamp';
  import { plans } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';
  import BoardPane from './BoardPane.svelte';
  import ReadingPane from './ReadingPane.svelte';
  import TaskCard from './TaskCard.svelte';
  import TaskDetail from './TaskDetail.svelte';
  import { createButtonGuard } from './answer-guard';
  import { compareAfterFlush, keepFocus } from './focus-keeper';
  import { rowPlaces, slideRows, type RowPlaces } from './row-motion';

  keepFocus();

  type AssignmentView = ReturnType<typeof assignmentFromEditor>;

  export let plan: PlanInfo;
  /** How the plan differs from what the user has seen of it, while it waits for approval. */
  export let rewrite: PlanRewrite;
  /** The tasks of `plan` by column. */
  export let stages: StagedTasks;
  export let windows: readonly BoardWindow[];
  /** The time now, which how long a window has waited is read from. */
  export let nowMs: number;
  /** The plan's unapplied edits by task id; the shell holds them so they outlive the page. */
  export let drafts: Readonly<Record<string, EditorFields>>;
  /** Why naming the plan's owner failed, `null` when it did not. */
  export let ownerAssignmentFailure: UiText | null;
  /** Tells that the user opened the details of a task. */
  export let onLookAtTask: (planId: string, taskId: string) => void;
  export let onPutDraft: (planId: string, task: PlanTaskInfo, fields: EditorFields) => void;
  export let onDiscardDraft: (planId: string, taskId: string) => void;
  /** Applies `assignment`; `sent` is the editor text it came from, which a success ends. */
  export let onSetTaskAssignment: (
    planId: string,
    taskId: string,
    assignment: AssignmentView,
    sent: EditorFields
  ) => void;
  export let onClearTaskAssignment: (planId: string, taskId: string) => void;
  export let onApprovePlan: () => void;
  /** Takes the user to a task's window; the page closes as the window comes forward. */
  export let onGoToWindow: (windowId: string) => void;
  /** The launch profiles an assignment's profile is chosen from. */
  export let profileOptions: ProfileOption[];
  /** Reads part of an attachment for the pane. */
  export let onLookAtInstruction: (planId: string, taskId: string, source: ReadingSource) => void;
  export let onReadAttachment: (attachmentId: string, offset: number) => Promise<AttachmentPart>;
  /** Writes the clipboard; rejects when it cannot. */
  export let onCopyText: (text: string) => Promise<void>;

  const APPROVE_BLOCK_ID = 'plan-board-approve-block';
  const PANE_ID = 'board-pane';
  const PANE_HEADING_ID = 'board-pane-heading';
  const CARD = '[data-task-card]';

  const STAGE_TITLES: Readonly<Record<TaskStage, UiText>> = {
    now: plans.stageNow,
    next: plans.stageNext,
    done: plans.stageDone,
  };
  const STAGE_EMPTY: Readonly<Record<TaskStage, UiText>> = {
    now: plans.stageNowEmpty,
    next: plans.stageNextEmpty,
    done: plans.stageDoneEmpty,
  };

  /** The task the pane shows, and the text read from it while that is shown. */
  interface OpenedTask {
    planId: string;
    taskId: string;
    reading: { kind: ReadingKind; source: ReadingSource } | null;
    /** The text whose button takes focus as the details come back. */
    returnedFrom: ReadingKind | null;
  }

  const approveGuard = createButtonGuard();
  // The page above may have moved the button as well.
  afterUpdate(approveGuard.look);

  let opened: OpenedTask | null = null;
  let workElement: HTMLElement | undefined;
  /** The width the columns and the pane share, `null` until measured. */
  let workWidth: number | null = null;

  $: review = reviewBannerKind(plan);
  $: markedCount = Object.keys(rewrite.marks).length;
  $: rewrittenCount = markedCount + rewrite.removed.length;
  $: firstRemoved = rewrite.removed[0] ?? null;
  $: unapplied = unappliedTaskIds(plan, drafts);
  $: shownTask = openedEntry(opened, plan, stages);
  // Another plan, or a task no longer in it, leaves nothing to show beside the columns.
  $: dropStalePane(plan, stages);
  $: isOverlaid = workWidth !== null && workWidth < PANE_OVERLAY_BELOW;
  $: isCovered = isOverlaid && shownTask !== null;

  function openedEntry(
    current: OpenedTask | null,
    shownPlan: PlanInfo,
    staged: StagedTasks
  ): StagedTask | null {
    if (current === null || current.planId !== shownPlan.plan_id) {
      return null;
    }
    return (
      TASK_STAGES.flatMap((stage) => staged[stage]).find(
        ({ task }) => task.task_id === current.taskId
      ) ?? null
    );
  }

  function dropStalePane(shownPlan: PlanInfo, staged: StagedTasks): void {
    if (opened !== null && openedEntry(opened, shownPlan, staged) === null) {
      opened = null;
    }
  }

  function draftFor(
    current: Readonly<Record<string, EditorFields>>,
    task: PlanTaskInfo
  ): EditorFields {
    // A task id is daemon text: an inherited key such as `constructor` is no draft.
    const draft = Object.prototype.hasOwnProperty.call(current, task.task_id)
      ? current[task.task_id]
      : undefined;
    return draft ?? editorFieldsOf(task.resolved.assignment);
  }

  function apply(task: PlanTaskInfo, fields: EditorFields): void {
    const assignment = assignmentFromEditor({
      profile: fields.profile,
      ...mappedLaunchOptionValues(profileOptions, fields.profile, fields),
    });
    onSetTaskAssignment(plan.plan_id, task.task_id, assignment, fields);
  }

  function approve(event: MouseEvent): void {
    if (approveGuard.accepts(event)) {
      onApprovePlan();
    }
  }

  function lampOf(entry: StagedTask, now: number): LampLevel | null {
    return waitsForYou(entry) ? waitAt(entry.waitBeganAt, now).lamp : null;
  }

  function startsLineOf(
    { task }: StagedTask,
    staged: StagedTasks,
    isPending: boolean,
    profiles: ProfileOption[]
  ): UiText {
    return startsLine(task, staged, {
      isPending,
      isRefused: taskOpenRefusal(task, profiles) !== null,
    });
  }

  function cardOf(taskId: string): HTMLElement | null {
    return (
      workElement?.querySelector<HTMLElement>(`[data-task-card="${CSS.escape(taskId)}"]`) ?? null
    );
  }

  async function toggleDetails(taskId: string): Promise<void> {
    if (shownTask?.task.task_id === taskId) {
      await closePane();
      return;
    }
    opened = { planId: plan.plan_id, taskId, reading: null, returnedFrom: null };
    onLookAtTask(plan.plan_id, taskId);
    // Beside the pane the columns may follow one another, which takes the card elsewhere.
    await tick();
    cardOf(taskId)?.scrollIntoView({ block: 'nearest' });
  }

  function readText(kind: ReadingKind): void {
    const source = shownTask === null ? null : readingSourceOf(shownTask.task, kind);
    if (opened !== null && source !== null) {
      opened = { ...opened, reading: { kind, source } };
    }
  }

  /** One step back: from a text to the details, from the details to the columns; `false` in the columns. */
  export function stepBack(): boolean {
    if (opened === null) {
      return false;
    }
    if (opened.reading === null) {
      void closePane();
    } else {
      opened = { ...opened, reading: null, returnedFrom: opened.reading.kind };
    }
    return true;
  }

  async function closePane(): Promise<void> {
    const taskId = opened?.taskId;
    const { activeElement } = document;
    // Focus that is elsewhere on the page, such as on the plan's name, stays there.
    const isFocusOurs =
      activeElement === null ||
      activeElement === document.body ||
      workElement?.contains(activeElement) === true;
    opened = null;
    // The columns the pane lay over take focus again only once it is gone.
    await tick();
    if (taskId !== undefined && isFocusOurs) {
      cardOf(taskId)?.querySelector<HTMLElement>('[data-opens-details]')?.focus();
    }
  }

  /** Follows the width of the row the columns and the pane share. */
  function measureWork(node: HTMLElement): { destroy: () => void } {
    const measure = (): void => {
      // A row that is not laid out has no width to judge the pane by.
      workWidth = node.clientWidth > 0 ? node.clientWidth : null;
    };
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    measure();
    return { destroy: () => observer.disconnect() };
  }

  /** Which card is where, whatever its size: a card slides only when this changes. */
  function arrangementOf(staged: StagedTasks): string {
    return JSON.stringify(
      TASK_STAGES.map((stage) => staged[stage].map(({ task }) => task.task_id))
    );
  }

  const cardKey = (card: HTMLElement): string | null => card.dataset.taskCard ?? null;
  let drawn: { planId: string; arrangement: string } | null = null;

  beforeUpdate(
    compareAfterFlush(
      (): RowPlaces => rowPlaces(workElement, CARD, cardKey),
      (before) => {
        const last = drawn;
        drawn = { planId: plan.plan_id, arrangement: arrangementOf(stages) };
        if (last?.planId === drawn.planId && last.arrangement !== drawn.arrangement) {
          slideRows(workElement, CARD, cardKey, before);
        }
      }
    )
  );
</script>

<div class="plan-board">
  {#if review === 'pending'}
    <div class="plan-board__review">
      <p class="plan-board__review-text" role="status">
        {#if rewrittenCount > 0}
          <span class="plan-board__review-title">{plans.reviewRewrittenTitle(rewrittenCount)}</span>
          {#if markedCount > 0}{plans.reviewRewrittenDetail}{/if}
          {#if firstRemoved !== null}
            {plans.reviewRewrittenRemoved(firstRemoved, rewrite.removed.length - 1)}
          {/if}
        {:else}
          <span class="plan-board__review-title">{plans.reviewPendingTitle}</span>
          {plans.reviewPendingDetail}
        {/if}
      </p>
      <!-- The word for an approved plan beside its name has the same part, so focus follows to it.
           A press meant for what was here before, another plan or another version, does not approve. -->
      <button
        type="button"
        class="btn btn-primary"
        data-focus-part="approve"
        aria-disabled={unapplied.length > 0 ? 'true' : undefined}
        aria-describedby={unapplied.length > 0 ? APPROVE_BLOCK_ID : undefined}
        use:approveGuard.watch={`${plan.plan_id} ${plan.version}`}
        on:click={approve}>{plans.approvePlanButton}</button
      >
      {#if unapplied.length > 0}
        <p id={APPROVE_BLOCK_ID} class="plan-board__review-hint">{plans.approvePlanBlockedHint}</p>
      {/if}
    </div>
  {:else if review === 'changed'}
    <p class="plan-board__notice">
      <span class="plan-board__review-title">{plans.reviewChangedTitle}</span>
      {plans.reviewChangedDetail}
    </p>
  {/if}
  {#if planOwner(plan, windows).kind === 'none'}
    <p class="plan-board__notice" role="status">{plans.noOwnerBanner}</p>
  {/if}
  {#if ownerAssignmentFailure !== null}
    <p class="plan-board__refused" role="alert">{ownerAssignmentFailure}</p>
  {/if}

  <!-- The plan's scope names it for focus. -->
  <div
    class="plan-board__work"
    data-focus-scope={planScope(plan.plan_id)}
    bind:this={workElement}
    use:measureWork
  >
    <div class="plan-board__columns" inert={isCovered}>
      <div class="plan-board__scroller">
        {#each TASK_STAGES as stage (stage)}
          <section
            class="plan-board__column"
            data-column={stage}
            aria-labelledby="board-column-{stage}"
          >
            <h2 id="board-column-{stage}" class="plan-board__column-title">
              {STAGE_TITLES[stage]}
              <span class="plan-board__count">{stages[stage].length}</span>
            </h2>
            {#if stages[stage].length === 0}
              <p class="plan-board__nothing">{STAGE_EMPTY[stage]}</p>
            {:else}
              <ul class="plan-board__cards">
                {#each stages[stage] as entry (entry.task.task_id)}
                  <TaskCard
                    {entry}
                    startsLine={entry.stage === 'next'
                      ? startsLineOf(entry, stages, review === 'pending', profileOptions)
                      : null}
                    lamp={lampOf(entry, nowMs)}
                    isUnapplied={unapplied.includes(entry.task.task_id)}
                    isOpen={shownTask?.task.task_id === entry.task.task_id}
                    paneId={PANE_ID}
                    {onGoToWindow}
                    onToggleDetails={(taskId: string) => void toggleDetails(taskId)}
                  />
                {/each}
              </ul>
            {/if}
          </section>
        {/each}
      </div>
    </div>
    {#if opened !== null && shownTask !== null}
      {@const task = shownTask.task}
      <BoardPane id={PANE_ID} headingId={PANE_HEADING_ID} {isOverlaid} {workWidth}>
        {#key `${opened.reading?.kind ?? 'details'} ${task.task_id}`}
          {#if opened.reading !== null}
            <ReadingPane
              {task}
              kind={opened.reading.kind}
              source={opened.reading.source}
              headingId={PANE_HEADING_ID}
              onRead={onReadAttachment}
              onShown={(source: ReadingSource) => {
                if (opened?.reading?.kind === 'instruction') {
                  onLookAtInstruction(opened.planId, opened.taskId, source);
                }
              }}
              onCopy={onCopyText}
              onClose={() => void stepBack()}
            />
          {:else}
            <TaskDetail
              entry={shownTask}
              dependencies={dependenciesOf(task, stages)}
              headingId={PANE_HEADING_ID}
              returnedFrom={opened.returnedFrom}
              fields={draftFor(drafts, task)}
              isUnapplied={unapplied.includes(task.task_id)}
              isInstructionChanged={rewrite.instructions.has(task.task_id)}
              {profileOptions}
              onEdit={(fields: EditorFields) => onPutDraft(plan.plan_id, task, fields)}
              onApply={() => apply(task, draftFor(drafts, task))}
              onReset={() => onClearTaskAssignment(plan.plan_id, task.task_id)}
              onDiscard={() => onDiscardDraft(plan.plan_id, task.task_id)}
              {onGoToWindow}
              onReadText={readText}
              onClose={() => void closePane()}
            />
          {/if}
        {/key}
      </BoardPane>
    {/if}
  </div>
</div>

<style>
  .plan-board {
    /* How far outside its box a card draws its focus ring, and how much farther the glow of a lit
       one goes: a column cuts off what leaves it. */
    --card-reach: var(--space-2);
    --glow-room: var(--space-2);

    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: var(--space-3);
    min-height: 0;
    font-size: var(--text-sm);
  }

  .plan-board__review {
    display: flex;
    flex: 0 0 auto;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-3);
    padding: var(--space-2) var(--space-3);
    border: var(--line-width) solid var(--lamp-weak-line);
    border-radius: var(--radius-md);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .plan-board__review-text {
    flex: 1 1 280px;
    min-width: 0;
    margin: 0;
  }

  .plan-board__review-title {
    font-weight: var(--weight-semibold);
  }

  .plan-board__review-hint {
    flex: 1 1 100%;
    margin: 0;
  }

  .plan-board__notice {
    flex: 0 0 auto;
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    background-color: var(--bg-control);
    color: var(--fg-default);
  }

  .plan-board__refused {
    flex: 0 0 auto;
    margin: 0;
    color: var(--danger);
  }

  /* The columns and the pane; the pane narrows the columns, or lies over them. */
  .plan-board__work {
    position: relative;
    display: flex;
    flex: 1 1 0;
    gap: var(--space-3);
    /* The name of a column and two tasks; the page scrolls where that has no room. */
    min-height: 180px;
  }

  .plan-board__columns {
    display: flex;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    container-type: inline-size;
  }

  .plan-board__scroller {
    display: grid;
    flex: 1 1 auto;
    grid-template-rows: minmax(0, 1fr);
    grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr) minmax(0, 1fr);
    gap: var(--space-2);
    min-width: 0;
    min-height: 0;
  }

  .plan-board__column {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }

  .plan-board__column-title {
    flex: 0 0 auto;
    margin: 0;
    padding: 0 var(--card-reach) var(--space-1);
    color: var(--fg-default);
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
  }

  .plan-board__count {
    margin-left: var(--space-1);
    color: var(--fg-muted);
    font-weight: var(--weight-regular);
    font-variant-numeric: tabular-nums;
  }

  .plan-board__nothing {
    margin: 0;
    padding: var(--space-1) var(--card-reach);
    color: var(--fg-muted);
  }

  /* Each column scrolls by itself, below its name. */
  .plan-board__cards {
    display: flex;
    flex: 0 1 auto;
    flex-direction: column;
    gap: var(--space-2);
    min-height: 0;
    margin: 0 calc(-1 * var(--glow-room));
    padding: var(--card-reach) calc(var(--card-reach) + var(--glow-room));
    overflow: hidden auto;
    scroll-padding: var(--card-reach);
    list-style: none;
  }

  /* Without room for three columns they follow one another, each name staying while its tasks pass. */
  @container (inline-size < 560px) {
    .plan-board__scroller {
      display: block;
      overflow: hidden auto;
      scroll-padding: var(--space-10) 0 var(--card-reach);
    }

    .plan-board__column + .plan-board__column {
      margin-top: var(--space-3);
    }

    .plan-board__column-title {
      position: sticky;
      top: 0;
      z-index: 2;
      background-color: var(--bg-canvas);
    }

    .plan-board__cards {
      overflow: visible;
    }
  }
</style>
