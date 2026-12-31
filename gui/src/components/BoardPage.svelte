<script lang="ts">
  /**
   * The Board page, shown in the work area in place of the windows: one plan, its name, how
   * far it is and whose it is above its tasks. The name opens the list of plans.
   * It owns no IPC and no store: the shell holds the plan ledger and the
   * unapplied edits, and every change goes back out through its callbacks.
   */
  import type { ComponentProps } from 'svelte';

  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { PlanInfo, PlanSummary } from '../ipc/plan-boundary';
  import {
    ownerCandidates,
    planOwner,
    reviewBannerKind,
    type BoardWindow,
    type PlansAttention,
  } from '../plans/plan-board-model';
  import { otherPendingPlans, plansToChoose } from '../plans/plan-choice';
  import { progressOf, stageTasks } from '../plans/task-stages';
  import { buttons, hints, nav, plans } from '../ui-messages';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import PlanBoard from './PlanBoard.svelte';
  import PlanProgress from './PlanProgress.svelte';
  import PlansAttentionMark from './PlansAttentionMark.svelte';
  import PopupMenu from './PopupMenu.svelte';
  import { keepFocus, provideFocusRoot } from './focus-keeper';
  import type { Rect } from './menu-position';
  import { claimEscape } from './panel-focus';
  import { tooltip } from './tooltip';

  type BoardProps = ComponentProps<typeof PlanBoard>;

  export let onClose: () => void;
  /** What the plans flag, the same mark the sidebar's Board button shows. */
  export let plansAttention: PlansAttention;
  /** Every plan, the oldest first. */
  export let planList: PlanSummary[];
  export let selectedPlanId: string | null;
  /** The plan selected, `null` until it is read. */
  export let plan: PlanInfo | null;
  /** The name of the plan selected once it was deleted while it was shown, `null` otherwise. */
  export let gonePlanTitle: DisplayLine | null;
  export let rewrite: BoardProps['rewrite'];
  /** The plans read so far, for how far each is in the list. */
  export let knownPlans: ReadonlyMap<string, PlanInfo>;
  export let windows: readonly BoardWindow[];
  /** The windows the user has seen and put off, which no lamp is lit for. */
  export let seen: ReadonlySet<string>;
  export let nowMs: BoardProps['nowMs'];
  export let drafts: BoardProps['drafts'];
  /** The plans holding an unapplied edit, marked in the list. */
  export let unappliedPlanIds: ReadonlySet<string>;
  export let ownerAssignmentFailure: BoardProps['ownerAssignmentFailure'];
  export let onSelectPlan: (planId: string) => void;
  export let onLookAtTask: BoardProps['onLookAtTask'];
  export let onLookAtInstruction: BoardProps['onLookAtInstruction'];
  export let onDeletePlan: (planId: string) => void;
  export let onPutDraft: BoardProps['onPutDraft'];
  export let onDiscardDraft: BoardProps['onDiscardDraft'];
  export let onSetTaskAssignment: BoardProps['onSetTaskAssignment'];
  export let onClearTaskAssignment: BoardProps['onClearTaskAssignment'];
  export let onSetPlanOwner: (windowId: string) => void;
  export let onApprovePlan: BoardProps['onApprovePlan'];
  export let onGoToWindow: BoardProps['onGoToWindow'];
  export let profileOptions: BoardProps['profileOptions'];
  export let onReadAttachment: BoardProps['onReadAttachment'];
  export let onCopyText: BoardProps['onCopyText'];

  type MenuKind = 'plans' | 'actions' | 'owner';

  let titleButton: HTMLButtonElement | undefined;
  let actionsButton: HTMLButtonElement | undefined;
  let board: { stepBack: () => boolean } | undefined;
  let menu: { kind: MenuKind; anchor: Rect; planId: string | null } | null = null;

  $: summary = planList.find((entry) => entry.plan_id === selectedPlanId) ?? null;
  // The plan read comes before the list, which is read apart from it.
  $: title = plan?.title ?? summary?.title ?? (planList.length === 0 ? null : gonePlanTitle);
  $: isTitleWhole = (plan?.review ?? summary?.review) === 'pending';
  $: ticket = summary?.ticket_ref ?? null;
  $: stages = plan === null ? null : stageTasks(plan, windows, seen);
  $: progress = stages === null ? null : progressOf(stages);
  $: review = plan === null ? null : reviewBannerKind(plan);
  $: owner = plan === null ? null : planOwner(plan, windows);
  $: ownerId = owner !== null && owner.kind === 'live' ? owner.windowId : null;
  $: candidates = plan === null ? [] : ownerCandidates(plan, windows);
  $: othersPending = otherPendingPlans(planList, selectedPlanId);
  $: firstPending = othersPending[0] ?? null;
  // A menu about one plan does not outlive it, and one with nothing to choose has no use.
  $: if (
    menu !== null &&
    (menu.kind === 'plans'
      ? planList.length === 0
      : menu.planId !== (plan?.plan_id ?? null) ||
        (menu.kind === 'owner' && candidates.length === 0))
  ) {
    menu = null;
  }

  function openMenu(kind: MenuKind, button: HTMLButtonElement | undefined): void {
    const rect = button?.getBoundingClientRect();
    menu =
      rect === undefined
        ? null
        : {
            kind,
            anchor: { left: rect.left, top: rect.top, width: rect.width, height: rect.height },
            planId: plan?.plan_id ?? null,
          };
  }

  // A menu, not a <select>: on Windows a closed select's arrow keys change it at once.
  function toggleMenu(kind: 'plans' | 'actions', button: HTMLButtonElement | undefined): void {
    if (menu === null) {
      openMenu(kind, button);
    } else {
      menu = null;
    }
  }

  function closeMenu(kind: MenuKind): void {
    // The choice that opened another menu closes only its own.
    if (menu?.kind === kind) {
      menu = null;
    }
  }

  function howFar(
    entry: PlanSummary,
    known: ReadonlyMap<string, PlanInfo>,
    open: readonly BoardWindow[],
    seenWindows: ReadonlySet<string>
  ): UiText {
    const read = known.get(entry.plan_id);
    if (read === undefined) {
      return plans.taskCount(entry.task_count);
    }
    const { done, total } = progressOf(stageTasks(read, open, seenWindows));
    return plans.doneOfTotal(done, total);
  }

  /** Closes the innermost part open over the columns; `false` when there is none. */
  export function stepBack(): boolean {
    return board?.stepBack() ?? false;
  }

  /** Escape, wherever on the page: one step back, and off the page from the columns. */
  function leave(): void {
    if (!stepBack()) {
      onClose();
    }
  }

  function deleteShownPlan(): void {
    if (plan !== null) {
      onDeletePlan(plan.plan_id);
    }
  }

  provideFocusRoot();
  keepFocus();
</script>

<section class="board-page" data-focus-root="board" use:claimEscape={leave} aria-label={nav.board}>
  <header class="board-page__header" class:board-page__header--whole={isTitleWhole}>
    <div class="board-page__about">
      <div class="board-page__titles">
        <div class="board-page__name">
          <h1 class="board-page__heading" tabindex="-1" data-focus-heading>
            {#if title === null}
              <span class="board-page__untitled">{nav.board}</span>
            {:else}
              <button
                bind:this={titleButton}
                type="button"
                class="board-page__title"
                class:board-page__title--whole={isTitleWhole}
                data-focus-part="plans"
                aria-haspopup="menu"
                aria-expanded={menu?.kind === 'plans'}
                use:tooltip={{ text: plans.choosePlan, details: [title] }}
                on:click={() => toggleMenu('plans', titleButton)}
              >
                <span class="board-page__title-text">{title}</span>
                <Icon name="chevron-down" size="sm" />
              </button>
            {/if}
          </h1>
          {#if plansAttention !== null}
            <PlansAttentionMark attention={plansAttention} />
          {/if}
        </div>
        {#if progress !== null}
          <p class="board-page__line">
            <span>
              {plans.progress(progress.done, progress.total, progress.underWay, progress.waiting)}
            </span>
            {#if review === 'pending'}
              <span class="board-page__tag board-page__tag--pending">{plans.planPendingTag}</span>
            {:else if review === 'approved'}
              <span class="board-page__approved" tabindex="-1" data-focus-part="approve">
                <Icon name="check" size="sm" />
                {plans.planApproved}
              </span>
            {/if}
            {#if owner !== null && owner.kind === 'live'}
              <span>{plans.ownerLine(owner.displayName)}</span>
            {/if}
            {#if ticket !== null}
              <span>{ticket}</span>
            {/if}
          </p>
        {/if}
      </div>
      {#if firstPending !== null}
        <button
          type="button"
          class="board-page__others"
          data-focus-part="others"
          on:click={() => onSelectPlan(firstPending.plan_id)}
          >{plans.otherPending(othersPending.length)}</button
        >
      {/if}
      {#if progress !== null}
        <PlanProgress {progress} />
      {/if}
    </div>
    <div class="board-page__buttons">
      {#if plan !== null}
        <IconButton
          bind:element={actionsButton}
          class="board-page__icon"
          label={plans.planMenu}
          data-focus-part="actions"
          aria-haspopup="menu"
          aria-expanded={menu !== null && menu.kind !== 'plans'}
          on:click={() => toggleMenu('actions', actionsButton)}><Icon name="ellipsis" /></IconButton
        >
      {/if}
      <IconButton class="board-page__icon" label={buttons.close} on:click={onClose}
        ><Icon name="x" /></IconButton
      >
    </div>
  </header>

  <PopupMenu
    isOpen={menu?.kind === 'plans'}
    anchor={menu?.anchor ?? null}
    keepOpenWithin={titleButton}
    onClose={() => closeMenu('plans')}
  >
    {#each plansToChoose(planList) as entry (entry.plan_id)}
      <button
        type="button"
        class="popup-menu__item"
        role="menuitemradio"
        aria-checked={entry.plan_id === selectedPlanId}
        on:click={() => onSelectPlan(entry.plan_id)}
      >
        <span class="popup-menu__icon">
          {#if entry.plan_id === selectedPlanId}<Icon name="check" />{/if}
        </span>
        <span class="popup-menu__label plan-choice">
          <span class="plan-choice__title">{entry.title}</span>
          <span class="plan-choice__line">
            {#if entry.review === 'pending'}
              <span class="board-page__tag board-page__tag--pending">{plans.planPendingTag}</span>
            {/if}
            {#if entry.unseen_changes}
              <span class="board-page__tag">{plans.planUnseenTag}</span>
            {/if}
            {#if unappliedPlanIds.has(entry.plan_id)}
              <span class="board-page__tag">{plans.planUnappliedTag}</span>
            {/if}
            <span>{howFar(entry, knownPlans, windows, seen)}</span>
            {#if entry.ticket_ref !== null}
              <span class="plan-choice__ticket">{entry.ticket_ref}</span>
            {/if}
          </span>
        </span>
      </button>
    {/each}
  </PopupMenu>
  <PopupMenu
    isOpen={menu?.kind === 'actions'}
    anchor={menu?.anchor ?? null}
    keepOpenWithin={actionsButton}
    onClose={() => closeMenu('actions')}
  >
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={candidates.length === 0 ? 'true' : undefined}
      aria-describedby={candidates.length === 0 ? 'board-owner-block' : undefined}
      on:click={() => openMenu('owner', actionsButton)}
    >
      <span class="popup-menu__label">{plans.changeOwner}</span>
      {#if candidates.length === 0}
        <span id="board-owner-block" class="popup-menu__badge">{hints.noWindows}</span>
      {/if}
    </button>
    <button type="button" class="popup-menu__item" role="menuitem" on:click={deleteShownPlan}>
      <span class="popup-menu__label">{plans.deletePlanItem}</span>
    </button>
  </PopupMenu>
  <!-- It opens under the press that chose it, so the second of two presses must not choose a window. -->
  <PopupMenu
    isOpen={menu?.kind === 'owner'}
    guardedAs={candidates.map(({ windowId }) => windowId).join(' ')}
    anchor={menu?.anchor ?? null}
    keepOpenWithin={actionsButton}
    onClose={() => closeMenu('owner')}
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

  {#if gonePlanTitle !== null}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="board-page__panel board-page__panel--empty" tabindex="0" role="status">
      <h2 class="board-page__empty-title">{plans.planGoneTitle(gonePlanTitle)}</h2>
      <p class="board-page__empty-detail">
        {planList.length === 0 ? plans.noPlansDetail : plans.planGoneDetail}
      </p>
    </div>
  {:else if planList.length === 0}
    <!-- Nothing here takes focus, so the panel does and keyboard users reach its text. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="board-page__panel board-page__panel--empty" tabindex="0">
      <h2 class="board-page__empty-title">{plans.noPlansTitle}</h2>
      <p class="board-page__empty-detail">{plans.noPlansDetail}</p>
    </div>
  {:else}
    <div class="board-page__panel">
      {#if plan !== null && stages !== null}
        <PlanBoard
          bind:this={board}
          {plan}
          {rewrite}
          {stages}
          {windows}
          {nowMs}
          {drafts}
          {ownerAssignmentFailure}
          {onLookAtTask}
          {onLookAtInstruction}
          {onPutDraft}
          {onDiscardDraft}
          {onSetTaskAssignment}
          {onClearTaskAssignment}
          {onApprovePlan}
          {onGoToWindow}
          {profileOptions}
          {onReadAttachment}
          {onCopyText}
        />
      {/if}
    </div>
  {/if}
</section>

<style>
  /* Fills the work area in place of the windows; the notice lane stays below it. */
  .board-page {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    /* Only when the page is too low for its heading and two tasks. */
    overflow: hidden auto;
    background-color: var(--bg-canvas);
    container-type: inline-size;
  }

  .board-page__header {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-2) var(--space-4);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-4);
    border-bottom: var(--line-width) solid var(--line);
  }

  .board-page__about {
    display: flex;
    flex: 1 1 0;
    align-items: center;
    gap: var(--space-2) var(--space-4);
    min-width: 0;
  }

  /* However long the names in it are, there is room for the tasks: the rest of them scrolls, by
     the keyboard from the plan's name. The padding holds the focus ring, which would be cut off. */
  .board-page__titles {
    --ring-room: calc(var(--ring-width) + var(--ring-offset));
    /* The button of the name begins this much before the words below it. */
    --start-room: calc(var(--ring-room) + var(--space-1));

    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    box-sizing: border-box;
    min-width: 0;
    max-height: 30vh;
    margin: calc(-1 * var(--ring-room));
    margin-left: calc(-1 * var(--start-room));
    padding: var(--ring-room);
    padding-left: var(--start-room);
    overflow: hidden auto;
  }

  .board-page__titles > * {
    flex: 0 0 auto;
  }

  /* What the user is asked to approve is named whole. Names too long to stand beside the rest take
     the whole line, and the rest goes below them. */
  .board-page__header--whole .board-page__about {
    flex-wrap: wrap;
  }

  .board-page__header--whole .board-page__titles {
    flex-basis: auto;
    max-width: calc(100% + var(--start-room) + var(--ring-room));
  }

  .board-page__name {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }

  /* The name stands in line with the words below it, inside the frame of its button. */
  .board-page__heading {
    min-width: 0;
    margin: 0 0 0 calc(-1 * var(--space-1));
    border-radius: var(--radius-sm);
    color: var(--fg-default);
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }

  .board-page__title {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    max-width: 100%;
    padding: 0 var(--space-1);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .board-page__untitled {
    padding: 0 var(--space-1);
  }

  .board-page__title:hover {
    background-color: var(--bg-control);
  }

  /* The tooltip and the list of plans have the whole of a longer name. */
  .board-page__title-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .board-page__title--whole .board-page__title-text {
    overflow-wrap: anywhere;
    white-space: normal;
  }

  .board-page__heading:focus-visible,
  .board-page__title:focus-visible,
  .board-page__approved:focus-visible,
  .board-page__others:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .board-page__line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-3);
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
    overflow-wrap: anywhere;
  }

  .board-page__approved {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    border-radius: var(--radius-sm);
  }

  /* Told in words, so a mark does not rest on its colour. */
  .board-page__tag {
    padding: 0 var(--space-1);
    border: var(--line-width) solid currentColor;
    border-radius: var(--radius-sm);
    color: var(--fg-default);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .board-page__tag--pending {
    border-color: var(--lamp-weak-line);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .board-page__others {
    flex: 0 1 auto;
    min-height: var(--button-height);
    padding: 0 var(--space-3);
    border: var(--line-width) solid var(--lamp-weak-line);
    border-radius: var(--radius-md);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }

  .board-page__others:hover {
    border-color: currentColor;
  }

  .board-page__buttons {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--space-1);
  }

  .board-page__buttons > :global(.board-page__icon) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: var(--icon-button-size);
    min-height: var(--icon-button-size);
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-muted);
    cursor: pointer;
  }

  .board-page__buttons > :global(.board-page__icon:hover) {
    background-color: var(--bg-control);
  }

  /* Without room beside the name, what waits elsewhere and the progress go below it. */
  @container (inline-size < 720px) {
    .board-page__header {
      flex-wrap: wrap;
    }

    .board-page__about {
      display: contents;
    }

    /* Room that the rest does not take from it. */
    .board-page__titles {
      min-width: calc(60% + 2 * var(--ring-room));
    }

    /* Beside the two buttons. */
    .board-page__header--whole .board-page__titles {
      max-width: calc(
        100% + 2 * var(--ring-room) - 2 * var(--icon-button-size) - var(--space-1) - var(--space-4)
      );
    }

    .board-page__others,
    .board-page__about > :global(.plan-progress) {
      order: 1;
    }

    .board-page__about > :global(.plan-progress) {
      flex: 1 1 160px;
    }
  }

  .plan-choice {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    max-width: min(var(--menu-plan-max-width), 80vw);
  }

  .plan-choice__title {
    font-weight: var(--weight-semibold);
    overflow-wrap: anywhere;
  }

  .plan-choice__line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-2);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }

  /* The reference as the outside tracker wrote it. */
  .plan-choice__ticket {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .board-page__panel {
    display: flex;
    flex: 1 0 auto;
    flex-direction: column;
    padding: var(--space-3) var(--space-4);
    overflow: hidden;
  }

  .board-page__panel:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .board-page__panel--empty {
    gap: var(--space-1);
    padding-block: var(--space-6);
  }

  .board-page__empty-title {
    margin: 0;
    color: var(--fg-default);
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }

  .board-page__empty-detail {
    max-width: 480px;
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }
</style>
