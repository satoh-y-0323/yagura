<script lang="ts">
  /**
   * The notice lane: one line at the foot of the work surface, in the layout
   * rather than over it; the counts get a second line only where they would leave
   * a lone card too little for a name. Display only: which cards show, in what order, and
   * how many are left over is the feed's; this draws them left to right and
   * calls back. While it holds nothing it stays as an empty band of the same
   * height and is no landmark.
   *
   * Focus moves only off a card that leaves. Closed with a pointer, it goes
   * back through `onReturnFocus`; closed from the keyboard, or gone for any
   * other reason while it held focus, to the close button of the next card
   * (else the one before), or back through `onReturnFocus` when none is left.
   * A card whose body was pressed is left alone, since its action moves focus.
   * Focus never lands on a card's body, where the next key typed would act.
   */
  import { beforeUpdate, tick } from 'svelte';
  import { cubicOut } from 'svelte/easing';

  import type { LaneItem, NoticeFeedOutput } from '../notices/notice-feed';
  import { keptFocusTarget, type FocusTreeReader } from '../session/focus-moves';
  import type { NoticeText } from '../notices/notice-model';
  import { STATUS_PRESENTATION } from '../status-presentation';
  import { banners } from '../ui-messages';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import LaneCard from './LaneCard.svelte';
  import { pressedByKeyboard } from './press-source';
  import { compareAfterFlush, keepFocus } from './focus-keeper';

  keepFocus();

  /** The waiting count's mark is `moreCallsStatus`: the most urgent status among the calls that did not fit. */
  export let lane: Pick<
    NoticeFeedOutput['lane'],
    'visible' | 'moreCalls' | 'moreCallsStatus' | 'moreNotices'
  >;
  /** The tooltip's line under each card's sentence, by card id; the shell decides what it says. */
  export let secondLines: ReadonlyMap<string, NoticeText> = new Map();
  /** False while the app is hidden or not focused; the shell decides. */
  export let timersRunning: boolean;
  /** A card's body was pressed; what that does is the shell's. */
  export let onPress: (item: LaneItem) => void;
  export let onDismiss: (item: LaneItem) => void;
  export let onExpire: (item: LaneItem) => void;
  /** Opens the sidebar's Needs you filter. */
  export let onShowWaiting: () => void;
  /** Opens the Notifications list. */
  export let onShowNotifications: () => void;
  /** Gives focus back to the home of what the work area shows now, leaving what it shows as it is. */
  export let onReturnFocus: () => void;
  /** The lane's element, for the shell to measure. */
  export let element: HTMLElement | undefined = undefined;

  /** The time a card takes to move, from the token; it is zero where motion is reduced. */
  function moveDurationMs(): number {
    const value = getComputedStyle(document.documentElement).getPropertyValue('--dur-move').trim();
    const amount = parseFloat(value);
    // A built stylesheet may write the token in seconds.
    return Number.isNaN(amount) ? 0 : amount * (value.endsWith('ms') ? 1 : 1000);
  }

  /** A card whose own press took it off; its action moves focus. */
  let pressedId: string | null = null;

  $: empty = lane.visible.length === 0 && lane.moreCalls === 0 && lane.moreNotices === 0;
  $: alone = lane.visible.length === 1;

  function cardElement(id: string): HTMLElement | null {
    return element?.querySelector<HTMLElement>(`[data-lane-card-id="${CSS.escape(id)}"]`) ?? null;
  }

  /** The cards as they are drawn now, which before an update is still the order they had. */
  function drawnOrder(): string[] {
    return Array.from(
      element?.querySelectorAll<HTMLElement>('[data-lane-card-id]') ?? [],
      (card) => card.dataset.laneCardId ?? ''
    );
  }

  function cardHoldingFocus(): string | null {
    const active = document.activeElement;
    const card = active?.closest<HTMLElement>('[data-lane-card-id]') ?? null;
    return card !== null && element?.contains(card) === true
      ? (card.dataset.laneCardId ?? null)
      : null;
  }

  const RETURN_FOCUS = 'return-focus';

  // Each card is a scope keyed by its id, and its close button is the card's home.
  // The bar itself has no home, so focus leaving the last card goes back through `onReturnFocus`.
  const laneTree: FocusTreeReader<HTMLElement> = {
    scope: (parent, id) => (parent === element ? cardElement(id) : null),
    part: () => null,
    home: (scope) =>
      scope.hasAttribute('data-lane-card-id')
        ? scope.querySelector<HTMLElement>('[data-lane-close]')
        : null,
    heading: () => null,
    isUsable: (target) => target.isConnected,
  };

  /** Focuses the close button of the card after `id` (else before it) in `order`, else gives focus back. */
  function focusCloseNear(order: readonly string[], id: string): void {
    const next =
      element === undefined
        ? null
        : keptFocusTarget(
            {
              root: element,
              scopes: [{ value: id, siblings: order }],
              part: null,
              portalReturn: null,
            },
            laneTree,
            RETURN_FOCUS
          );
    if (next === null || next === RETURN_FOCUS) {
      onReturnFocus();
    } else {
      next.focus();
    }
  }

  // Taken before the cards are redrawn: once a card is gone, nothing tells it held focus.
  beforeUpdate(
    compareAfterFlush(
      () => {
        const id = element === undefined ? null : cardHoldingFocus();
        return id === null ? null : { id, order: drawnOrder() };
      },
      (held) => {
        if (pressedId !== null && cardElement(pressedId) === null) {
          const pressed = pressedId;
          pressedId = null;
          if (held?.id === pressed) {
            return;
          }
        }
        if (held !== null && cardElement(held.id) === null) {
          focusCloseNear(held.order, held.id);
        }
      }
    )
  );

  function forgetPress(event: FocusEvent): void {
    const card =
      event.target instanceof Element
        ? event.target.closest<HTMLElement>('[data-lane-card-id]')
        : null;
    if (card?.dataset.laneCardId === pressedId) {
      pressedId = null;
    }
  }

  function press(item: LaneItem): void {
    pressedId = item.id;
    onPress(item);
  }

  async function dismiss(item: LaneItem, event: MouseEvent): Promise<void> {
    const holds = cardElement(item.id)?.contains(document.activeElement) ?? false;
    const order = drawnOrder();
    // The close press decides where focus goes, so the update it causes does not.
    pressedId = item.id;
    onDismiss(item);
    if (!holds) {
      return;
    }
    if (!pressedByKeyboard(event)) {
      onReturnFocus();
      return;
    }
    await tick();
    focusCloseNear(order, item.id);
  }

  /** Slides a card to where it now sits; only the position moves, so the text never stretches. */
  function glide(node: Element, { from, to }: { from: DOMRect; to: DOMRect }) {
    const dx = from.left - to.left;
    const dy = from.top - to.top;
    return {
      duration: dx === 0 && dy === 0 ? 0 : moveDurationMs(),
      easing: cubicOut,
      css: (_t: number, u: number) => `transform: translate(${u * dx}px, ${u * dy}px);`,
    };
  }
</script>

<!-- A section with an accessible name is a region landmark; an empty lane has no name. -->
<section
  class="notice-lane"
  class:notice-lane--alone={alone}
  aria-label={empty ? undefined : banners.noticeLane}
  bind:this={element}
  on:focusin={forgetPress}
>
  {#each lane.visible as item (item.id)}
    <div class="notice-lane__slot" class:notice-lane__slot--alone={alone} animate:glide>
      <LaneCard
        {item}
        secondLine={secondLines.get(item.id) ?? null}
        {timersRunning}
        onPress={() => press(item)}
        onDismiss={(event: MouseEvent) => void dismiss(item, event)}
        onExpire={() => onExpire(item)}
      />
    </div>
  {/each}
  {#if lane.moreCalls > 0 || lane.moreNotices > 0}
    <div class="notice-lane__more">
      {#if lane.moreCalls > 0}
        {@const presentation = STATUS_PRESENTATION[lane.moreCallsStatus]}
        <IconButton
          class="notice-lane__count"
          label={banners.waitingForYouMore(lane.moreCalls)}
          on:click={onShowWaiting}
        >
          <span class="notice-lane__mark notice-lane__mark--call"
            ><Icon name={presentation.icon} size="xs" /></span
          >
          {banners.laneCount(lane.moreCalls)}
        </IconButton>
      {/if}
      {#if lane.moreNotices > 0}
        <IconButton
          class="notice-lane__count"
          label={banners.notificationsMore(lane.moreNotices)}
          on:click={onShowNotifications}
        >
          <span class="notice-lane__mark"><Icon name="bell" size="xs" /></span>
          {banners.laneCount(lane.moreNotices)}
        </IconButton>
      {/if}
    </div>
  {/if}
</section>

<style>
  .notice-lane {
    display: flex;
    flex: 0 0 var(--notice-lane-height);
    align-items: center;
    gap: var(--lane-gap);
    box-sizing: border-box;
    height: var(--notice-lane-height);
    padding: 0 var(--lane-padding-inline);
    overflow: hidden;
    border-top: var(--line-width) solid var(--line);
    background-color: var(--bg-chrome);
  }

  /* The feed shows only as many cards as fit, so several never need to go below the minimum. */
  .notice-lane__slot {
    flex: 0 1 var(--lane-card-width);
    min-width: var(--lane-card-min-width);
  }

  .notice-lane--alone {
    flex: 0 0 auto;
    flex-wrap: wrap;
    align-content: center;
    row-gap: var(--space-1);
    height: auto;
    min-height: var(--notice-lane-height);
    /* Room for the focus ring of a card or a count, which the lane would clip. With the line on top
       it leaves one row of cards in the lane's own height. */
    padding-block: calc(var(--space-1) - var(--line-width)) var(--space-1);
  }

  /* Wraps the counts once they would leave it less than a card's minimum; alone on its line, it
     shrinks with the lane. */
  .notice-lane__slot--alone {
    flex: 1 1 var(--lane-card-min-width);
    min-width: 0;
    max-width: var(--lane-card-width);
  }

  .notice-lane__more {
    display: flex;
    flex: 0 0 auto;
    gap: var(--lane-gap);
    margin-inline-start: auto;
  }

  .notice-lane :global(.notice-lane__count) {
    display: inline-flex;
    flex: 0 0 var(--lane-chip-width);
    align-items: center;
    justify-content: center;
    gap: var(--space-1);
    box-sizing: border-box;
    width: var(--lane-chip-width);
    height: var(--icon-button-hit-min);
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-full);
    background-color: var(--bg-control);
    color: var(--fg-muted);
    font: inherit;
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    font-weight: var(--weight-medium);
    line-height: var(--leading);
    white-space: nowrap;
    cursor: pointer;
  }

  /* Beside a lone card every pixel goes to the name on it, so a count is no wider than its text. */
  .notice-lane__slot--alone + .notice-lane__more :global(.notice-lane__count) {
    flex-basis: auto;
    width: auto;
  }

  .notice-lane :global(.notice-lane__count:hover) {
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
  }

  .notice-lane :global(.notice-lane__count:focus-visible) {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: 0;
  }

  .notice-lane__mark {
    display: inline-flex;
    flex: 0 0 auto;
  }

  .notice-lane__mark--call {
    color: var(--on-lamp-weak);
  }

  @media (forced-colors: active) {
    .notice-lane {
      border-top-color: CanvasText;
    }

    .notice-lane :global(.notice-lane__count) {
      border-color: ButtonText;
    }
  }
</style>
