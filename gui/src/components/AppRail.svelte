<script lang="ts">
  import { banners, chat, describeAttentionBadge, nav, plans } from '../ui-messages';
  import type { WindowStatusSummary } from '../status-tone';
  import StatusBadge from './StatusBadge.svelte';
  import PlansAttentionMark from './PlansAttentionMark.svelte';
  import type { PlansAttention } from '../plans/plan-board-model';
  import type { Surface } from '../session/shell-state';
  import IconButton from './IconButton.svelte';
  // The small-size glyph the .ico also uses at 16-32px; the master icon blurs at rail size.
  import appMark from '../../src-tauri/icons/icon-small.svg';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /**
   * The rail carries navigation only: what the work area shows, whether the
   * Chat drawer is open, and the "needs you" count. It owns no IPC and no
   * store: the count is derived upstream and handed in as a prop.
   */
  export let windowsSummary: WindowStatusSummary;
  /** Names the windows: the work area turns back to them, and the keyboard goes to the current one. */
  export let onWindowsSelect: () => void;
  /** Whether the chat room is asking for the user; its own badge. */
  export let chatNeedsUser: boolean;
  export let onChatToggle: () => void;
  export let onPlansToggle: () => void;
  /** Whether the Chat drawer is open, shown as the pressed state of its button. */
  export let isChatOpen: boolean;
  /** What the work area shows: the windows or one page, told as the current place. */
  export let surface: Surface;
  /** Whether a plan holds an assignment edit not applied yet, told on the Board button. */
  export let hasUnappliedPlans: boolean;
  /** What the Plans button's own badge flags, `null` for nothing. */
  export let plansAttention: PlansAttention;
  export let onSettingsToggle: () => void;
  /** Whether an edit in Settings is not saved yet, told on the Settings button. */
  export let hasUnsavedSettings: boolean;
  /** Notifications that came after the list was last opened. */
  export let notificationsUnseen: number;
  export let isNotificationsOpen: boolean;
  export let onNotificationsToggle: () => void;
  /** Hands up the bell, which the Notifications list opens beside and gives focus back to. */
  export let onNotificationsButton: (element: HTMLButtonElement | undefined) => void;

  let notificationsButton: HTMLButtonElement | undefined;
  $: onNotificationsButton(notificationsButton);

  // The badge shows only a number, so the button itself carries the reason as a
  // hover tooltip; an aria-label alone is never shown to a sighted user.
  $: plansAttentionText =
    plansAttention === null
      ? null
      : plans.plansAttentionBadge(plansAttention.kind === 'pending', plansAttention.count);
  // The button's own name replaces the badge's, so the count is described instead.
  $: windowsHint =
    windowsSummary.count > 0 ? describeAttentionBadge(windowsSummary.count) : undefined;
  $: hasWindowsMark =
    windowsSummary.unknownOnly || (windowsSummary.count > 0 && windowsSummary.mark !== null);
  $: notificationsLabel =
    notificationsUnseen > 0
      ? banners.notificationsUnseen(notificationsUnseen)
      : banners.notifications;
</script>

<nav class="app-rail">
  <img class="app-rail__mark" src={appMark} alt="" aria-hidden="true" />

  <!-- The windows and the pages take turns in the work area, so one of them is the current place. -->
  <IconButton
    class="app-rail__button"
    label={nav.windows}
    hint={windowsHint}
    aria-current={surface === 'windows' ? 'page' : undefined}
    on:click={onWindowsSelect}
  >
    <svg
      class="app-rail__icon"
      class:app-rail__icon--below-mark={hasWindowsMark}
      viewBox="0 0 24 24"
      aria-hidden="true"
      focusable="false"
    >
      <rect
        x="3"
        y="4"
        width="18"
        height="16"
        rx="2"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
      />
      <line x1="3" y1="9" x2="21" y2="9" stroke="currentColor" stroke-width="2" />
    </svg>
    {#if windowsSummary.count > 0 && windowsSummary.mark !== null}
      <span class="app-rail__badge">
        <StatusBadge
          status={windowsSummary.mark}
          variant="count"
          needsYou
          count={windowsSummary.count}
        />
      </span>
    {:else if windowsSummary.unknownOnly}
      <span class="app-rail__badge"><StatusBadge status="unknown" variant="icon" /></span>
    {/if}
  </IconButton>

  <!-- The dot is drawn only; the label says the same in words, as the Settings button does. -->
  <IconButton
    class="app-rail__button"
    label={hasUnappliedPlans ? nav.boardUnapplied : nav.board}
    hint={plansAttentionText ?? undefined}
    aria-current={surface === 'board' ? 'page' : undefined}
    on:click={onPlansToggle}
  >
    <svg
      class="app-rail__icon"
      class:app-rail__icon--below-mark={plansAttention !== null}
      viewBox="0 0 24 24"
      aria-hidden="true"
      focusable="false"
    >
      <rect
        x="3"
        y="4"
        width="5"
        height="16"
        rx="1"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
      />
      <rect
        x="10"
        y="4"
        width="5"
        height="10"
        rx="1"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
      />
      <rect
        x="17"
        y="4"
        width="4"
        height="13"
        rx="1"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
      />
    </svg>
    {#if plansAttention !== null}
      <span class="app-rail__badge"><PlansAttentionMark attention={plansAttention} /></span>
    {/if}
    {#if hasUnappliedPlans}
      <span
        class="app-rail__badge app-rail__badge--dot app-rail__unsaved app-rail__unapplied"
        aria-hidden="true"
      ></span>
    {/if}
  </IconButton>

  <IconButton
    class="app-rail__button"
    label={nav.chat}
    aria-pressed={isChatOpen}
    on:click={onChatToggle}
  >
    <svg class="app-rail__icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      <path
        d="M4 5h16v11H9l-4 4V5z"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linejoin="round"
      />
    </svg>
    {#if chatNeedsUser}
      <span class="app-rail__badge app-rail__badge--dot" aria-label={chat.needsYouBadge}></span>
    {/if}
  </IconButton>

  <div class="app-rail__spacer"></div>

  <div class="app-rail__divider"></div>

  <IconButton
    class="app-rail__button"
    label={notificationsLabel}
    aria-expanded={isNotificationsOpen}
    bind:element={notificationsButton}
    on:click={onNotificationsToggle}
  >
    <svg class="app-rail__icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      <path
        d="M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 2H4.5z"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linejoin="round"
      />
      <path
        d="M10 20.5a2.2 2.2 0 0 0 4 0"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
      />
    </svg>
    {#if notificationsUnseen > 0}
      <!-- The button's name carries the count, so the badge is not read twice. -->
      <span class="app-rail__badge app-rail__count" aria-hidden="true">
        {notificationsUnseen}
      </span>
    {/if}
  </IconButton>

  <!-- The dot is drawn only; the label says the same in words, as the name and the tooltip alike. -->
  <IconButton
    class="app-rail__button"
    label={hasUnsavedSettings ? nav.settingsUnsaved : nav.settings}
    aria-current={surface === 'settings' ? 'page' : undefined}
    on:click={onSettingsToggle}
  >
    <svg class="app-rail__icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      <circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="2" />
      <path
        d="M19 12c0-.4 0-.7-.1-1.1l2-1.5-2-3.4-2.3.9c-.6-.5-1.2-.8-1.9-1.1L14.3 3h-4.6l-.4 2.8c-.7.3-1.3.6-1.9 1.1l-2.3-.9-2 3.4 2 1.5c-.1.4-.1.7-.1 1.1s0 .7.1 1.1l-2 1.5 2 3.4 2.3-.9c.6.5 1.2.8 1.9 1.1l.4 2.8h4.6l.4-2.8c.7-.3 1.3-.6 1.9-1.1l2.3.9 2-3.4-2-1.5c.1-.4.1-.7.1-1.1z"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        stroke-linejoin="round"
      />
    </svg>
    {#if hasUnsavedSettings}
      <span class="app-rail__badge app-rail__badge--dot app-rail__unsaved" aria-hidden="true"
      ></span>
    {/if}
  </IconButton>
</nav>

<style>
  .app-rail {
    flex: 0 0 var(--rail-width);
    width: var(--rail-width);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-1) 0;
    background-color: var(--bg-chrome);
    border-right: var(--line-width) solid var(--line);
  }

  .app-rail__mark {
    flex: 0 0 auto;
    width: 28px;
    height: 28px;
    margin: 0 0 var(--space-2);
  }

  :global(.app-rail__button) {
    position: relative;
    flex: 0 0 auto;
    width: var(--rail-button-size);
    height: var(--rail-button-size);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-muted);
    cursor: pointer;
  }

  :global(.app-rail__button:hover) {
    background-color: var(--bg-control-strong);
  }

  :global(.app-rail__button:focus-visible) {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: 0;
  }

  /* The Chat drawer sits beside the work surface rather than replacing it, so
     it is shown pressed, never with the bar that marks the current place. */
  :global(.app-rail__button[aria-pressed='true']) {
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
  }

  :global(.app-rail__button[aria-current='page']) {
    color: var(--fg-default);
  }

  /* The bar sits on the rail's own edge, so the place is not told by colour alone. */
  :global(.app-rail__button[aria-current='page']::before) {
    content: '';
    position: absolute;
    top: 7px;
    bottom: 7px;
    left: calc((var(--rail-width) - var(--rail-button-size)) / -2);
    width: var(--line-width-strong);
    border-radius: var(--radius-full);
    background-color: var(--fg-default);
  }

  .app-rail__icon {
    width: 18px;
    height: 18px;
  }

  /* A mark as tall as a line of text takes the top of the button; the icon makes room for it. */
  .app-rail__icon--below-mark {
    transform: translateY(6px);
  }

  .app-rail__badge {
    position: absolute;
    top: -4px;
    right: -3px;
    display: flex;
  }

  /* The chat asks for the user: a bare dot lit in the lamp's colour, in the corner beside the icon. */
  .app-rail__badge--dot {
    top: 0;
    right: 0;
    width: 8px;
    height: 8px;
    border: var(--line-width) solid var(--lamp-weak-line);
    border-radius: var(--radius-full);
    background-color: var(--lamp);
    box-shadow: 0 0 0 var(--line-width-strong) var(--bg-chrome);
  }

  /* An unsaved Settings edit: a bare dot in the ink of the text, as nobody is waiting. */
  .app-rail__unsaved {
    border-color: transparent;
    background-color: var(--fg-default);
  }

  /* The plans' attention mark holds the top corner, so this dot takes the bottom one. */
  .app-rail__unapplied {
    top: auto;
    bottom: 0;
  }

  .app-rail__count {
    min-width: 18px;
    height: 18px;
    justify-content: center;
    align-items: center;
    padding: 0 var(--space-1);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-full);
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
  }

  .app-rail__spacer {
    flex: 1 1 auto;
  }

  .app-rail__divider {
    flex: 0 0 auto;
    width: 24px;
    height: var(--line-width);
    background-color: var(--line);
  }

  /* Forced colours drop a dot's fill, so the dot fills itself in system colours. */
  @media (forced-colors: active) {
    .app-rail__badge--dot {
      forced-color-adjust: none;
      background-color: CanvasText;
      box-shadow: 0 0 0 var(--line-width-strong) Canvas;
    }
  }
</style>
