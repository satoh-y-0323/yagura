<script lang="ts">
  /**
   * What the work area can show -- the windows or the Board -- and Chat beside
   * it. Words on top of the list, icons in the strip.
   */
  import type { PlansAttention } from '../plans/plan-board-model';
  import type { Surface } from '../session/shell-state';
  import { chat, nav, plans, sidebar } from '../ui-messages';
  import { keepFocus } from './focus-keeper';
  import PlaceButton from './PlaceButton.svelte';
  import PlaceMark from './PlaceMark.svelte';
  import PlansAttentionMark from './PlansAttentionMark.svelte';
  import StatusBadge from './StatusBadge.svelte';

  keepFocus();

  /** Whether there is room for icons only. */
  export let isIconOnly: boolean;
  /** Whether a window's status is unknown and nothing drawn beside this says so. */
  export let hasUntoldUnknown: boolean;
  /** What the work area shows, told as the current place. */
  export let surface: Surface;
  /** Names the windows: the work area turns back to them, and the keyboard goes to the current one. */
  export let onWindowsSelect: () => void;
  /** What the plans ask of the user, `null` for nothing. */
  export let plansAttention: PlansAttention;
  /** Whether a plan holds an assignment edit not applied yet. */
  export let hasUnappliedPlans: boolean;
  export let onBoardToggle: () => void;
  /** Whether a chat room is asking for the user. */
  export let chatNeedsUser: boolean;
  export let isChatOpen: boolean;
  export let onChatToggle: () => void;

  $: plansHint =
    plansAttention === null
      ? undefined
      : plans.plansAttentionBadge(plansAttention.kind === 'pending', plansAttention.count);
</script>

<nav class="sidebar-places" class:sidebar-places--icons={isIconOnly}>
  <PlaceButton
    place="windows"
    icon="panel-top"
    word={isIconOnly ? null : nav.windows}
    label={nav.windows}
    hint={hasUntoldUnknown ? sidebar.statusUnknown : undefined}
    hasTallMark={hasUntoldUnknown}
    isCurrent={surface === 'windows' || surface === 'map'}
    onPress={onWindowsSelect}
  >
    {#if hasUntoldUnknown}
      <PlaceMark look="pill" isOnIcon={isIconOnly}
        ><StatusBadge status="unknown" variant="icon" /></PlaceMark
      >
    {/if}
  </PlaceButton>

  <PlaceButton
    place="board"
    icon="square-kanban"
    word={isIconOnly ? null : nav.board}
    label={hasUnappliedPlans ? nav.boardUnapplied : nav.board}
    hint={plansHint}
    hasTallMark={plansAttention !== null}
    isCurrent={surface === 'board'}
    onPress={onBoardToggle}
  >
    {#if plansAttention !== null}
      <PlaceMark look="pill" isOnIcon={isIconOnly}
        ><PlansAttentionMark attention={plansAttention} /></PlaceMark
      >
    {/if}
    {#if hasUnappliedPlans}
      <PlaceMark look="ink" isOnIcon={isIconOnly} corner="bottom" />
    {/if}
  </PlaceButton>

  <PlaceButton
    place="chat"
    icon="message-square"
    word={isIconOnly ? null : nav.chat}
    label={nav.chat}
    hint={chatNeedsUser ? chat.needsYouBadge : undefined}
    isPressed={isChatOpen}
    onPress={onChatToggle}
  >
    {#if chatNeedsUser}
      <PlaceMark look="lamp" isOnIcon={isIconOnly} label={chat.needsYouBadge} />
    {/if}
  </PlaceButton>
</nav>

<style>
  /* A row with every mark at once can be too long for the narrowest list; it takes a second line then. */
  .sidebar-places {
    display: flex;
    flex: 0 1 auto;
    flex-wrap: wrap;
    align-items: center;
    min-width: 0;
  }

  .sidebar-places--icons {
    flex: 0 0 auto;
    flex-flow: column nowrap;
    gap: var(--space-1);
  }
</style>
