<script lang="ts">
  /**
   * The plans on the Board page: the list of plans beside the board of
   * the one selected, with its review banner, owner nomination and one column
   * per wave with a card per task.
   *
   * It owns no IPC: the plans, the window list and the unapplied assignment
   * edits are handed in, and every change goes back out through the callbacks
   * the shell supplies. Its one state of its own is which task's text the
   * reading pane shows. Liveness and the owner candidates come from the window
   * list, not from the plan.
   */
  import { tick } from 'svelte';

  import type { UiText } from '../display/ui-text';
  import type { AttachmentPart, PlanSummary } from '../ipc/plan-boundary';
  import {
    PLAN_LIST_SCOPE,
    assignmentFromEditor,
    assignmentLine,
    assignmentSourceKey,
    buildWaveColumns,
    editorFieldsOf,
    isUnassigned,
    ownerCandidates,
    planOwner,
    planRowScope,
    planScope,
    reportOutcomeKey,
    reviewBannerKind,
    taskOpenRefusal,
    unappliedTaskIds,
    type BoardWindow,
    type EditorFields,
    type TaskCard,
  } from '../plans/plan-board-model';
  import {
    READER_OVERLAY_BELOW,
    readingSourceOf,
    type ReadingKind,
    type ReadingSource,
  } from '../plans/reading-pane-model';
  import { mappedLaunchOptionValues } from '../profile/launch-profile-choices';
  import { hints, nav, plans } from '../ui-messages';
  import type { ProfileOption } from './add-window-dialog-types';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import LaunchProfileFields from './LaunchProfileFields.svelte';
  import { tooltip } from './tooltip';
  import PopupMenu from './PopupMenu.svelte';
  import ReadingPane from './ReadingPane.svelte';
  import { claimEscape } from './panel-focus';
  import StatusBadge from './StatusBadge.svelte';
  import { keepFocus } from './focus-keeper';
  import type { Rect } from './menu-position';

  keepFocus();

  type PlanView = Parameters<typeof buildWaveColumns>[0];
  type TaskView = TaskCard['task'];
  type AssignmentView = ReturnType<typeof assignmentFromEditor>;

  export let planList: PlanSummary[];
  export let selectedPlanId: string | null;
  export let plan: PlanView | null;
  export let windows: readonly BoardWindow[];
  /** The shown plan's unapplied edits by task id; the shell holds them so they outlive the page. */
  export let drafts: Readonly<Record<string, EditorFields>>;
  /** The plans holding an unapplied edit, marked on their rows. */
  export let unappliedPlanIds: ReadonlySet<string>;
  /** Why naming the owner of the shown plan failed, `null` when it did not. */
  export let ownerAssignmentFailure: UiText | null;
  export let onSelectPlan: (planId: string) => void;
  export let onDeletePlan: (planId: string) => void;
  export let onPutDraft: (planId: string, task: TaskView, fields: EditorFields) => void;
  export let onDiscardDraft: (planId: string, taskId: string) => void;
  /** Applies `assignment`; `sent` is the editor text it came from, which a success ends. */
  export let onSetTaskAssignment: (
    planId: string,
    taskId: string,
    assignment: AssignmentView,
    sent: EditorFields
  ) => void;
  export let onClearTaskAssignment: (planId: string, taskId: string) => void;
  export let onSetPlanOwner: (windowId: string) => void;
  /** Approves the selected plan. */
  export let onApprovePlan: () => void;
  /** Takes the user to a task's window; the page closes as the window comes forward. */
  export let onGoToWindow: (windowId: string) => void;
  /** The launch profiles an assignment's profile is chosen from. */
  export let profileOptions: ProfileOption[];
  /** Reads part of an attachment for the reading pane. */
  export let onReadAttachment: (attachmentId: string, offset: number) => Promise<AttachmentPart>;
  /** Writes the clipboard; rejects when it cannot. */
  export let onCopyText: (text: string) => Promise<void>;

  const APPROVE_BLOCK_ID = 'plan-board-approve-block';
  const OWNER_BLOCK_ID = 'plan-board-owner-block';

  let ownerButton: HTMLButtonElement | undefined;
  let ownerMenuAnchor: Rect | null = null;
  /** The plan the owner menu was opened for: its choices name that plan's owner only. */
  let ownerMenuPlanId: string | null = null;

  $: owner = plan === null ? null : planOwner(plan, windows);
  $: candidates = plan === null ? [] : ownerCandidates(plan, windows);
  $: ownerId = owner !== null && owner.kind === 'live' ? owner.windowId : null;
  $: if (
    ownerMenuAnchor !== null &&
    (plan === null || plan.plan_id !== ownerMenuPlanId || candidates.length === 0)
  ) {
    closeOwnerMenu();
  }

  // A menu, not a <select>: on Windows a closed select's arrow keys change it at once.
  function toggleOwnerMenu(): void {
    const rect = ownerButton?.getBoundingClientRect();
    ownerMenuPlanId = plan?.plan_id ?? null;
    ownerMenuAnchor =
      ownerMenuAnchor !== null || rect === undefined
        ? null
        : { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
  }

  function closeOwnerMenu(): void {
    ownerMenuAnchor = null;
    ownerMenuPlanId = null;
  }

  function draftFor(current: Readonly<Record<string, EditorFields>>, task: TaskView): EditorFields {
    // A task id is daemon text: an inherited key such as `constructor` is no draft.
    const draft = Object.prototype.hasOwnProperty.call(current, task.task_id)
      ? current[task.task_id]
      : undefined;
    return draft ?? editorFieldsOf(task.resolved.assignment);
  }

  function editDraft(
    planId: string,
    task: TaskView,
    field: keyof EditorFields,
    value: string
  ): void {
    onPutDraft(planId, task, { ...draftFor(drafts, task), [field]: value });
  }

  function assignmentOf(fields: EditorFields): AssignmentView {
    return assignmentFromEditor({
      profile: fields.profile,
      ...mappedLaunchOptionValues(profileOptions, fields.profile, fields),
    });
  }

  function isPlansKey(key: string): key is keyof typeof plans {
    return Object.prototype.hasOwnProperty.call(plans, key);
  }

  // `plans` also holds function-valued entries (e.g. the sidebar badge's
  // tooltip), so a key looked up dynamically here is not always a string.
  function plansLabel(key: string): UiText | null {
    if (!isPlansKey(key)) {
      return null;
    }
    const value = plans[key];
    return typeof value === 'string' ? value : null;
  }

  /** What the reading pane was opened on. */
  interface OpenedText {
    planId: string;
    taskId: string;
    kind: ReadingKind;
    source: ReadingSource;
  }

  let opened: OpenedText | null = null;
  let isTextGone = false;
  let opener: HTMLButtonElement | null = null;
  let workElement: HTMLElement | undefined;
  /** The width the waves and the pane share, `null` until measured. */
  let workWidth: number | null = null;

  $: openedTask =
    opened === null || plan === null || plan.plan_id !== opened.planId
      ? undefined
      : plan.tasks.find((task) => task.task_id === opened?.taskId);
  $: dropStaleReading(plan);
  $: isOverlaid = workWidth !== null && workWidth < READER_OVERLAY_BELOW;

  // Another plan, or a task no longer in it, leaves nothing to read beside the board.
  function dropStaleReading(current: PlanView | null): void {
    if (
      opened !== null &&
      (current === null ||
        current.plan_id !== opened.planId ||
        !current.tasks.some((task) => task.task_id === opened?.taskId))
    ) {
      opened = null;
    }
  }

  function isShown(current: OpenedText | null, taskId: string, kind: ReadingKind): boolean {
    return current !== null && current.taskId === taskId && current.kind === kind;
  }

  function toggleReader(
    planId: string,
    task: TaskView,
    kind: ReadingKind,
    event: MouseEvent
  ): void {
    if (isShown(opened, task.task_id, kind)) {
      void closeReader();
      return;
    }
    const source = readingSourceOf(task, kind);
    if (source === null) {
      return;
    }
    opener = event.currentTarget instanceof HTMLButtonElement ? event.currentTarget : null;
    isTextGone = false;
    opened = { planId, taskId: task.task_id, kind, source };
  }

  function setTextGone(isGone: boolean): void {
    isTextGone = isGone;
  }

  async function closeReader(): Promise<void> {
    opened = null;
    // The columns the pane lay over take focus again only once it is gone.
    await tick();
    if (opener?.isConnected === true) {
      opener.focus();
    }
  }

  /** Follows the width of the row the waves and the pane share. */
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

  function deleteShownPlan(): void {
    if (plan !== null) {
      onDeletePlan(plan.plan_id);
    }
  }
</script>

<div class="plan-board" use:claimEscape={opened === null ? null : () => void closeReader()}>
  {#if planList.length === 0}
    <div class="plan-board__empty" data-focus-scope={PLAN_LIST_SCOPE}>
      <h2 class="plan-board__empty-title" tabindex="-1" data-focus-heading>
        {plans.noPlansTitle}
      </h2>
      <p class="plan-board__empty-detail">{plans.noPlansDetail}</p>
    </div>
  {:else}
    <ul
      class="plan-board__list ring-room"
      data-focus-scope={PLAN_LIST_SCOPE}
      aria-label={nav.plans}
    >
      {#each planList as entry (entry.plan_id)}
        <li data-focus-scope={planRowScope(entry.plan_id)}>
          <button
            type="button"
            class="plan-row"
            data-focus-home
            aria-current={entry.plan_id === selectedPlanId ? 'true' : undefined}
            on:click={() => onSelectPlan(entry.plan_id)}
          >
            <span class="plan-row__title">{entry.title}</span>
            {#if entry.ticket_ref !== null}
              <span class="plan-row__ticket" use:tooltip={{ text: entry.ticket_ref }}
                >{entry.ticket_ref}</span
              >
            {/if}
            {#if entry.review === 'pending' || entry.unseen_changes || unappliedPlanIds.has(entry.plan_id)}
              <span class="plan-row__marks">
                {#if entry.review === 'pending'}
                  <span class="plan-row__mark plan-row__mark--pending">{plans.planPendingTag}</span>
                {/if}
                {#if entry.unseen_changes}
                  <span class="plan-row__mark">{plans.planUnseenTag}</span>
                {/if}
                {#if unappliedPlanIds.has(entry.plan_id)}
                  <span class="plan-row__mark">{plans.planUnappliedTag}</span>
                {/if}
              </span>
            {/if}
          </button>
        </li>
      {/each}
    </ul>

    <div class="plan-board__detail ring-room">
      {#if plan !== null}
        {@const planId = plan.plan_id}
        <div class="plan-board__plan" data-focus-scope={planScope(planId)}>
          <div class="plan-board__head">
            <h2 class="plan-board__title" tabindex="-1" data-focus-heading data-focus-home>
              {plan.title}
            </h2>
            <button type="button" class="btn btn-danger" on:click={deleteShownPlan}
              >{plans.deletePlanButton}</button
            >
          </div>
          {#if reviewBannerKind(plan) === 'pending'}
            <div class="plan-board__review" data-tone="pending">
              <div class="plan-board__review-text">
                <p class="plan-board__review-title">{plans.reviewPendingTitle}</p>
                <p class="plan-board__review-detail">{plans.reviewPendingDetail}</p>
              </div>
              <!-- The approved title below carries the same part, so focus follows the approval to it. -->
              <button
                type="button"
                class="btn btn-primary"
                data-focus-part="approve"
                aria-disabled={unappliedTaskIds(plan, drafts).length > 0 ? 'true' : undefined}
                aria-describedby={unappliedTaskIds(plan, drafts).length > 0
                  ? APPROVE_BLOCK_ID
                  : undefined}
                on:click={() => onApprovePlan()}>{plans.approvePlanButton}</button
              >
              {#if unappliedTaskIds(plan, drafts).length > 0}
                <p id={APPROVE_BLOCK_ID} class="plan-board__review-hint">
                  {plans.approvePlanBlockedHint}
                </p>
              {/if}
            </div>
          {/if}
          {#if reviewBannerKind(plan) === 'approved'}
            <div class="plan-board__review" data-tone="approved">
              <p class="plan-board__review-title" tabindex="-1" data-focus-part="approve">
                {plans.reviewApprovedTitle}
              </p>
              <p class="plan-board__review-detail">{plans.reviewApprovedDetail}</p>
            </div>
          {/if}
          {#if reviewBannerKind(plan) === 'changed'}
            <div class="plan-board__review" data-tone="changed">
              <p class="plan-board__review-title">{plans.reviewChangedTitle}</p>
              <p class="plan-board__review-detail">{plans.reviewChangedDetail}</p>
            </div>
          {/if}

          {#if planOwner(plan, windows).kind === 'none'}
            <p class="plan-board__banner" role="status">{plans.noOwnerBanner}</p>
          {/if}

          <div class="plan-board__owner" data-focus-scope="owner">
            <button
              bind:this={ownerButton}
              type="button"
              class="btn btn-secondary plan-board__owner-button"
              data-focus-home
              aria-haspopup="menu"
              aria-expanded={ownerMenuAnchor !== null}
              aria-disabled={candidates.length === 0 ? 'true' : undefined}
              aria-describedby={candidates.length === 0 ? OWNER_BLOCK_ID : undefined}
              on:click={toggleOwnerMenu}
            >
              <span class="plan-board__owner-name"
                >{owner !== null && owner.kind === 'live'
                  ? plans.ownerButton(owner.displayName)
                  : plans.ownerButtonNone}</span
              >
              <Icon name="chevron-down" size="xs" />
            </button>
            {#if candidates.length === 0}
              <span id={OWNER_BLOCK_ID} class="plan-board__muted">{hints.noWindows}</span>
            {/if}
          </div>
          <PopupMenu
            isOpen={ownerMenuAnchor !== null}
            anchor={ownerMenuAnchor}
            keepOpenWithin={ownerButton}
            onClose={closeOwnerMenu}
          >
            {#each candidates as candidate (candidate.windowId)}
              <button
                type="button"
                class="popup-menu__item"
                role="menuitemradio"
                aria-checked={candidate.windowId === ownerId}
                on:click={() => onSetPlanOwner(candidate.windowId)}
              >
                <span class="popup-menu__icon">
                  {#if candidate.windowId === ownerId}<Icon name="check" />{/if}
                </span>
                <span class="popup-menu__label">{candidate.displayName}</span>
              </button>
            {/each}
          </PopupMenu>
          {#if ownerAssignmentFailure !== null}
            <p class="plan-board__refused" role="alert">{ownerAssignmentFailure}</p>
          {/if}

          <div class="plan-board__work" bind:this={workElement} use:measureWork>
            <div
              class="plan-board__columns ring-room"
              class:plan-board__columns--covered={isOverlaid && opened !== null}
              inert={isOverlaid && opened !== null}
            >
              {#each buildWaveColumns(plan, windows) as column (column.wave)}
                <section class="plan-board__column">
                  <h3 class="plan-board__wave">{column.wave + 1}</h3>
                  <ul class="plan-board__cards">
                    {#each column.cards as card (card.task.task_id)}
                      {@const fields = draftFor(drafts, card.task)}
                      {@const refusal = taskOpenRefusal(card.task, profileOptions)}
                      <li
                        class="plan-card"
                        data-reading={opened?.taskId === card.task.task_id ? 'true' : undefined}
                        data-focus-scope="task:{card.task.task_id}"
                        data-unassigned={isUnassigned(card.task.resolved)}
                        data-review-mark={card.task.review_mark}
                      >
                        {#if card.task.review_mark === 'new'}
                          <span class="plan-card__mark" data-mark="new">{plans.reviewMarkNew}</span>
                        {:else if card.task.review_mark === 'changed'}
                          <span class="plan-card__mark" data-mark="changed"
                            >{plans.reviewMarkChanged}</span
                          >
                        {/if}
                        <div class="plan-card__head">
                          <!-- The card's home: a key pressed on its title changes nothing. -->
                          <span class="plan-card__title" tabindex="-1" data-focus-home
                            >{card.task.title}</span
                          >
                          {#if card.task.role !== null}
                            <span class="plan-card__role">{card.task.role}</span>
                          {/if}
                        </div>
                        <div class="plan-card__assignment">
                          <span>{assignmentLine(card.task.resolved.assignment)}</span>
                          <span class="plan-card__source" data-source={card.task.resolved.source}
                            >{plansLabel(assignmentSourceKey(card.task.resolved.source))}</span
                          >
                        </div>
                        {#if refusal !== null}
                          <div class="plan-card__refusal">{refusal}</div>
                        {/if}
                        {#if card.task.writes.length > 0}
                          <div class="plan-card__writes">
                            {plans.taskWritesLine(card.task.writes)}
                          </div>
                        {/if}
                        {#if card.task.depends_on.length > 0}
                          <div class="plan-card__depends">
                            {plans.taskDependsOnLine(card.task.depends_on)}
                          </div>
                        {/if}
                        {#if card.task.has_instruction}
                          {@const isOpen = isShown(opened, card.task.task_id, 'instruction')}
                          <button
                            type="button"
                            class="plan-card__open"
                            data-focus-part="instruction"
                            data-gone={isOpen && isTextGone ? 'true' : undefined}
                            aria-expanded={isOpen}
                            aria-controls={isOpen ? 'reading-pane' : undefined}
                            use:tooltip={{
                              text:
                                isOpen && isTextGone
                                  ? plans.textGoneHint
                                  : plans.openInstructionHint,
                            }}
                            on:click={(event) =>
                              toggleReader(planId, card.task, 'instruction', event)}
                          >
                            <Icon
                              name={isOpen && isTextGone ? 'file-x' : 'scroll-text'}
                              size="sm"
                            />
                            <span>{plans.openInstructionButton}</span>
                          </button>
                        {/if}
                        {#if card.window.kind === 'live'}
                          {@const windowId = card.window.windowId}
                          <button
                            type="button"
                            class="plan-card__window"
                            on:click={() => onGoToWindow(windowId)}
                          >
                            <StatusBadge
                              status={card.window.detected.status}
                              variant="icon"
                              needsYou={card.window.needsYou}
                            />
                            <span class="plan-card__window-name">{card.window.displayName}</span>
                          </button>
                        {:else if card.task.window_id !== null}
                          <div class="plan-card__no-window plan-board__muted">—</div>
                        {/if}
                        {#if card.task.report !== null}
                          <div class="plan-card__report" data-outcome={card.task.report.outcome}>
                            <span class="plan-card__outcome"
                              >{plansLabel(reportOutcomeKey(card.task.report.outcome))}</span
                            >
                            <p class="plan-card__summary">{card.task.report.summary}</p>
                            {#if card.task.report.attachment_id !== null}
                              {@const isOpen = isShown(opened, card.task.task_id, 'report')}
                              <button
                                type="button"
                                class="plan-card__open"
                                data-focus-part="report"
                                data-gone={isOpen && isTextGone ? 'true' : undefined}
                                aria-expanded={isOpen}
                                aria-controls={isOpen ? 'reading-pane' : undefined}
                                use:tooltip={{
                                  text:
                                    isOpen && isTextGone
                                      ? plans.textGoneHint
                                      : plans.openReportHint,
                                }}
                                on:click={(event) =>
                                  toggleReader(planId, card.task, 'report', event)}
                              >
                                <Icon
                                  name={isOpen && isTextGone ? 'file-x' : 'file-text'}
                                  size="sm"
                                />
                                <span>{plans.openReportButton}</span>
                              </button>
                            {/if}
                          </div>
                        {/if}
                        <div class="plan-card__editor">
                          <LaunchProfileFields
                            {profileOptions}
                            profileValue={fields.profile}
                            onProfileChange={(value: string) =>
                              editDraft(planId, card.task, 'profile', value)}
                            modelValue={fields.model}
                            onModelChange={(value: string) =>
                              editDraft(planId, card.task, 'model', value)}
                            effortValue={fields.effort}
                            onEffortChange={(value: string) =>
                              editDraft(planId, card.task, 'effort', value)}
                            customOptionLabel={plans.sourceUnassigned}
                          />
                          <div class="plan-card__actions">
                            <IconButton
                              class="btn btn-primary plan-card__icon-button"
                              label={plans.applyAssignmentButton}
                              data-focus-part="assign"
                              disabledReason={fields.profile === ''
                                ? plans.applyNeedsProfile
                                : undefined}
                              on:click={() =>
                                onSetTaskAssignment(
                                  planId,
                                  card.task.task_id,
                                  assignmentOf(fields),
                                  fields
                                )}
                            >
                              <svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">
                                <path d="M20 6 9 17l-5-5" />
                              </svg>
                            </IconButton>
                            <IconButton
                              class="btn btn-secondary plan-card__icon-button"
                              label={plans.clearAssignmentButton}
                              data-focus-part="clear"
                              disabledReason={card.task.user === null
                                ? plans.nothingToReset
                                : undefined}
                              on:click={() => onClearTaskAssignment(planId, card.task.task_id)}
                            >
                              <svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">
                                <path d="M3 12a9 9 0 1 0 3-6.7L3 8" />
                                <path d="M3 3v5h5" />
                              </svg>
                            </IconButton>
                            <IconButton
                              class="btn btn-secondary plan-card__icon-button"
                              label={plans.discardAssignmentButton}
                              data-focus-part="discard"
                              disabledReason={unappliedTaskIds(plan, drafts).includes(
                                card.task.task_id
                              )
                                ? undefined
                                : plans.nothingToDiscard}
                              on:click={() => onDiscardDraft(planId, card.task.task_id)}
                            >
                              <svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">
                                <path d="M18 6 6 18" />
                                <path d="m6 6 12 12" />
                              </svg>
                            </IconButton>
                          </div>
                        </div>
                      </li>
                    {/each}
                  </ul>
                </section>
              {/each}
            </div>
            {#if opened !== null && openedTask !== undefined}
              {#key `${opened.taskId} ${opened.kind}`}
                <ReadingPane
                  task={openedTask}
                  kind={opened.kind}
                  source={opened.source}
                  {isOverlaid}
                  {workWidth}
                  onRead={onReadAttachment}
                  onCopy={onCopyText}
                  onClose={() => void closeReader()}
                  onGoneChange={setTextGone}
                />
              {/key}
            {/if}
          </div>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  /* The list beside the board; a narrow page stacks the list above it. */
  .plan-board {
    flex: 1 1 auto;
    min-height: 0;
    display: grid;
    grid-template-columns: 240px minmax(0, 1fr);
    gap: var(--space-4);
  }

  .plan-board__empty {
    grid-column: 1 / -1;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    max-width: 480px;
    padding: var(--space-6) 0;
  }

  .plan-board__empty-title {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
  }

  .plan-board__empty-detail {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }

  .plan-board__list {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    overflow-y: auto;
    list-style: none;
  }

  .plan-row {
    position: relative;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-1) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-default);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }

  .plan-row:hover {
    background-color: var(--bg-control);
  }

  .plan-row:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .plan-row[aria-current='true'] {
    background-color: var(--bg-control-strong);
  }

  /* The line beside the row tells the plan shown without relying on its fill. */
  .plan-row[aria-current='true']::before {
    content: '';
    position: absolute;
    top: var(--space-1);
    bottom: var(--space-1);
    left: 0;
    width: var(--line-width-strong);
    border-radius: var(--radius-full);
    background-color: var(--accent);
  }

  .plan-row__title {
    font-weight: var(--weight-semibold);
    overflow-wrap: anywhere;
  }

  /* The reference as the outside tracker wrote it; the tooltip carries the whole of a long one. */
  .plan-row__ticket {
    font-size: var(--text-xs);
    color: var(--fg-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .plan-row__marks {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  /* Told in words, so a mark does not rest on its colour. */
  .plan-row__mark {
    padding: 0 var(--space-1);
    border: var(--line-width) solid currentColor;
    border-radius: var(--radius-sm);
    color: var(--fg-default);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .plan-row__mark--pending {
    border-color: var(--lamp-weak-line);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .plan-board__detail {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    overflow: auto;
  }

  .plan-board__head {
    display: flex;
    gap: var(--space-3);
    align-items: center;
    justify-content: space-between;
  }

  @container (inline-size < 640px) {
    .plan-board {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr);
    }

    .plan-board__list {
      max-height: 30vh;
    }
  }

  @media (forced-colors: active) {
    .plan-row[aria-current='true']::before {
      background-color: Highlight;
    }
  }

  /* The plan's scope only names it for focus; its parts lay out as the board's own. */
  .plan-board__plan {
    display: contents;
  }

  .plan-board__title {
    margin: 0;
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
    overflow-wrap: anywhere;
  }

  .plan-board__title:focus-visible,
  .plan-board__review-title:focus-visible,
  .plan-card__title:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .plan-board__banner {
    margin: 0;
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-sm);
    background-color: var(--bg-control);
    color: var(--fg-default);
    font-size: var(--text-md);
  }

  .plan-board__review {
    margin: 0;
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-sm);
    border-left: 3px solid var(--line);
    background-color: var(--bg-chrome);
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    font-size: var(--text-md);
  }

  .plan-board__review[data-tone='pending'] {
    border-left-color: var(--lamp);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .plan-board__review[data-tone='approved'] {
    border-left-color: var(--fg-success);
  }

  .plan-board__review[data-tone='changed'] {
    border-left-color: var(--accent);
  }

  /* The pending banner is one row: its words, then the approve button at its own width. */
  .plan-board__review[data-tone='pending'] {
    flex-direction: row;
    flex-wrap: wrap;
    align-items: center;
    column-gap: var(--space-3);
  }

  .plan-board__review-text {
    flex: 1 1 240px;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--space-1);
  }

  .plan-board__review[data-tone='pending']
    :is(.plan-board__review-title, .plan-board__review-detail, .plan-board__review-hint) {
    color: inherit;
  }

  .plan-board__review[data-tone='pending'] .plan-board__review-hint {
    flex: 1 1 100%;
  }

  .plan-board__review-title {
    margin: 0;
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
  }

  .plan-board__review-detail {
    margin: 0;
    color: var(--fg-muted);
  }

  .plan-board__review-hint {
    margin: 0;
    color: var(--fg-default);
  }

  .plan-board__owner {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
    font-size: var(--text-md);
  }

  .plan-board__owner-button {
    display: inline-flex;
    gap: var(--space-1);
    align-items: center;
    max-width: 100%;
  }

  .plan-board__owner-name {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .plan-board__refused {
    margin: 0;
    color: var(--danger);
    font-size: var(--text-md);
  }

  .plan-board__muted {
    color: var(--fg-muted);
  }

  /* The waves and the reading pane; the pane narrows the waves, or lies over them. */
  .plan-board__work {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    gap: var(--space-3);
    position: relative;
  }

  .plan-board__columns--covered {
    opacity: 0.5;
  }

  .plan-board__columns {
    min-width: 0;
    flex: 1 1 auto;
    display: flex;
    gap: var(--space-2);
    overflow: auto;
    min-height: 0;
  }

  .plan-board__column {
    flex: 0 0 240px;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .plan-board__wave {
    margin: 0;
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .plan-board__cards {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .plan-card {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
    font-size: var(--text-md);
  }

  /* The card the pane shows: told by its frame and its button's `aria-expanded`. */
  .plan-card[data-reading='true'] {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .plan-card__open {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    max-width: 100%;
    min-height: 24px;
    padding: 0 var(--space-2) 0 var(--space-1);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-default);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .plan-card__open:hover {
    background-color: var(--bg-control-strong);
  }

  .plan-card__open:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .plan-card__open[aria-expanded='true'] {
    border-color: var(--accent);
    background-color: var(--bg-mark);
  }

  .plan-card__open > :global(.icon) {
    color: var(--fg-muted);
  }

  .plan-card__open[aria-expanded='true'] > :global(.icon) {
    color: var(--accent);
  }

  .plan-card__open[data-gone='true'] {
    color: var(--fg-muted);
    border-style: dashed;
  }

  @media (forced-colors: active) {
    .plan-card[data-reading='true'],
    .plan-card__open[aria-expanded='true'] {
      border-color: Highlight;
    }
  }

  .plan-card[data-unassigned='true'],
  .plan-card[data-review-mark] {
    border-left: 3px solid var(--fg-default);
  }

  .plan-card__mark {
    align-self: flex-start;
    padding: 0 var(--space-1);
    border-radius: var(--radius-sm);
    background-color: var(--bg-control);
    color: var(--fg-default);
    box-shadow: inset 0 0 0 var(--line-width) var(--line-strong);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .plan-card__head {
    display: flex;
    gap: var(--space-1);
    align-items: baseline;
    justify-content: space-between;
  }

  .plan-card__title {
    font-weight: var(--weight-semibold);
    color: var(--fg-default);
  }

  .plan-card__role,
  .plan-card__source {
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  .plan-card__assignment {
    display: flex;
    gap: var(--space-1);
    justify-content: space-between;
  }

  .plan-card__refusal {
    font-size: var(--text-xs);
    color: var(--fg-default);
    overflow-wrap: anywhere;
  }

  .plan-card__window {
    align-self: flex-start;
    display: inline-flex;
    gap: var(--space-1);
    align-items: center;
    max-width: 100%;
    padding: 0 var(--space-1);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-default);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .plan-card__window:hover {
    background-color: var(--bg-control-strong);
  }

  .plan-card__window:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .plan-card__window-name {
    overflow-wrap: anywhere;
  }

  .plan-card__writes,
  .plan-card__depends {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    color: var(--fg-muted);
    overflow-wrap: anywhere;
  }

  .plan-card__report {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding-left: var(--space-1);
    border-left: 3px solid var(--line);
  }

  .plan-card__report[data-outcome='succeeded'] {
    border-left-color: var(--fg-success);
  }

  .plan-card__report[data-outcome='failed'] {
    border-left-color: var(--danger);
  }

  .plan-card__outcome {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--fg-muted);
  }

  .plan-card__summary {
    margin: 0;
    color: var(--fg-default);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .plan-card__editor {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .plan-card__actions {
    display: flex;
    gap: var(--space-1);
  }

  /* Icon-only so the three actions always fit one row and a card keeps
     the same height whether or not it holds an unapplied edit. */
  :global(.btn.plan-card__icon-button) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: var(--space-1) var(--space-2);
  }

  :global(.btn.plan-card__icon-button) svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
