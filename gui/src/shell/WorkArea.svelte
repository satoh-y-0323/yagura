<script lang="ts">
  /**
   * The work area: Focus fills it with the current window, Canvas floats every
   * window on screen. Every pane stays mounted in both modes, so switching
   * hides a terminal instead of attaching it again. What stands there while no
   * window is open comes in the slot `start`.
   */
  import ApprovalDialog from '../components/ApprovalDialog.svelte';
  import ApprovalEnded from '../components/ApprovalEnded.svelte';
  import type { BandFit } from '../components/band-fit';
  import ExitedCard from '../components/ExitedCard.svelte';
  import FirstScreen from '../components/FirstScreen.svelte';
  import FirstWindowListState from '../components/FirstWindowListState.svelte';
  import FloatWindow from '../components/FloatWindow.svelte';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { ApprovalRequest } from '../ipc/session-boundary';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import type { Keys } from '../keymap/keymap-model';
  import type { Size } from '../layout/float-layout';
  import type { ReopenOffer } from '../notices/notice-model';
  import type { EndedRequest } from '../session/approval-ended';
  import { isEveryWindowShown, isWindowVisibleFor, type WorkView } from '../session/current-window';
  import type { FirstWindowListState as FirstWindowList } from '../session/first-window-list';
  import type { Pane } from '../session/pane-plan';
  import type { StartupEnvFailure } from '../session/recovery-types';
  import type { ExitedCard as ExitedCardState } from '../session/shell-state';
  import type { WindowActions } from '../session/window-actions';
  import { waitAt } from '../sidebar/lamp';
  import {
    cliNameOf,
    statusBeganAtMs,
    type WindowEntry,
    type WindowRegistry,
  } from '../stores/window-registry';
  import type { ThemeStore } from '../theme/theme-store';
  import type { WindowTicketChip } from '../plans/owner-ticket-chip';
  import { keepFocus } from '../components/focus-keeper';

  keepFocus();

  /** What the band of the window `windowId` asks; see `ApprovalDialog`. */
  interface AskedInBand {
    windowId: string;
    request: ApprovalRequest;
    awaitingCount: number;
    totalCount: number;
    remainingMs: number | null;
    seenAs: string | null;
    isBehindModal: boolean;
    decisionFailure: UiText | DisplayLine | null;
    onDecide: (requestId: string, approved: boolean) => void;
    isShown: boolean;
    onFit: (requestId: string, fit: BandFit) => void;
  }

  /** What the band of the window `windowId` says of a request that is over; see `ApprovalEnded`. */
  interface EndedInBand {
    windowId: string;
    ended: EndedRequest;
    closeLabel: UiText;
    waitingCount: number;
    seenAs: string | null;
    isBehindModal: boolean;
    onClose: () => void;
    onLeave: () => void;
    onFit: (requestId: string, fit: BandFit) => void;
  }

  export let windows: readonly WindowEntry[];
  /** How far reading the first window list has got; until it was read, no window is known. */
  export let firstWindowList: FirstWindowList;
  /** Why start-up resolved no instance, `null` when it did. */
  export let startupEnvFailure: StartupEnvFailure | null;
  /** Tries again to read the first window list, starting the daemon. */
  export let onRetryFirstWindowList: () => void;
  /** The windows whose pane exists, in the order they render. */
  export let rendered: readonly { entry: WindowEntry; pane: Pane }[];
  export let workView: WorkView;
  export let currentWindowId: string | null;
  /** Size of the float area, measured by `trackArea`. */
  export let area: Size;
  export let layout: Pick<WindowRegistry, 'setWindowPosition' | 'setWindowSize'>;
  export let actions: WindowActions;
  export let themeStore: ThemeStore;
  /** Keeps `area` on the measured size of the element it is put on. */
  export let trackArea: (element: HTMLElement) => { destroy: () => void };
  /** The work area element, for tiling's measurement. */
  export let element: HTMLElement | undefined = undefined;
  /** What the CLI of each vendor is called, by vendor. */
  export let cliNames: ReadonlyMap<string, DisplayLine>;
  /** The windows the user has seen and put off, which no lamp is lit for. */
  export let seen: ReadonlySet<string>;
  /** The time now, for how long each window's status has lasted. */
  export let nowMs: number;
  /** Shows every window on the map, which starts at the one it is called for. */
  export let onSeeAll: (entry: WindowEntry) => void;
  /** Shows the window it is called for alone. */
  export let onShowOnly: (entry: WindowEntry) => void;
  /** What yagura asks, or would with room for it, in the band of a window; `null` if nothing. */
  export let band: AskedInBand | null;
  /** What the band says in place of that while the keyboard is on a request that is over. */
  export let endedBand: EndedInBand | null;
  export let onRename: (entry: WindowEntry) => void;
  export let onContinue: (entry: WindowEntry) => void;
  /** The reference of a plan each owner window's menu opens, by window id. */
  export let ticketChips: ReadonlyMap<string, WindowTicketChip>;
  /** Opens the plan of a reference in the Board. */
  export let onOpenTicketChip: (chip: WindowTicketChip) => void;
  /** Called once a press on a window has been released; see `FloatWindow`. */
  export let onPressed: (entry: WindowEntry, pressOnControl: boolean) => void;
  /** The card standing in for the window Focus showed, `null` while there is none. */
  export let exitedCard: ExitedCardState | null;
  /** Whether a daemon answers now, so that a window can be opened. */
  export let isConnected: boolean;
  /** The effective keys, for the keys the card shows. */
  export let keys: Keys;
  export let platform: KeyboardPlatform;
  /** The last session's windows on offer in the work area, `null` while none are. */
  export let reopen: ReopenOffer | null;
  export let onNewWindow: () => void;
  export let onChooseWindows: () => void;
  export let onExitedCardGoTo: () => void;

  $: fillsArea = workView.mode === 'focus';
  // Nothing at first, so a quick connection does not flicker.
  $: isFirstScreenShown =
    exitedCard !== null ||
    (windows.length === 0 && (firstWindowList.kind !== 'waiting' || firstWindowList.isSlow));
  // The sentence says when to look; it would only stand in the way of what ended or failed.
  $: hasLead = exitedCard === null && firstWindowList.kind !== 'failed';
  $: canOpenWindow = exitedCard === null && firstWindowList.kind === 'read' && isConnected;
  $: isAllShown = isEveryWindowShown(workView, windows);
</script>

<section class="main-content" bind:this={element}>
  <div class="float-area" use:trackArea>
    {#if isFirstScreenShown}
      <FirstScreen {hasLead} isLit={canOpenWindow}>
        {#if exitedCard !== null}
          <ExitedCard
            card={exitedCard}
            {keys}
            {platform}
            {reopen}
            onGoTo={onExitedCardGoTo}
            {onNewWindow}
            {onChooseWindows}
          />
        {:else if firstWindowList.kind === 'read'}
          <slot name="start" />
        {:else}
          <FirstWindowListState
            state={firstWindowList}
            {startupEnvFailure}
            onRetry={onRetryFirstWindowList}
          />
        {/if}
      </FirstScreen>
    {/if}
    {#each rendered as item (item.entry.windowId)}
      <FloatWindow
        entry={item.entry}
        {area}
        {layout}
        {actions}
        {themeStore}
        {fillsArea}
        controller={item.pane.controller}
        sessionStore={item.pane.sessionStore}
        isVisible={isWindowVisibleFor(workView, item.entry, windows)}
        isCurrent={item.entry.windowId === currentWindowId}
        cliName={cliNameOf(item.entry, cliNames)}
        {seen}
        elapsed={waitAt(statusBeganAtMs(item.entry), nowMs)}
        onSeeAll={() => onSeeAll(item.entry)}
        onShowOnly={isAllShown ? () => onShowOnly(item.entry) : null}
        onRename={() => onRename(item.entry)}
        onContinue={() => onContinue(item.entry)}
        ticketChip={ticketChips.get(item.entry.windowId) ?? null}
        {onOpenTicketChip}
        onPressed={(pressOnControl: boolean) => onPressed(item.entry, pressOnControl)}
      >
        <svelte:fragment slot="band">
          {#if endedBand !== null && endedBand.windowId === item.entry.windowId}
            {#key endedBand.ended.requestId}
              <ApprovalEnded
                ended={endedBand.ended}
                closeLabel={endedBand.closeLabel}
                waitingCount={endedBand.waitingCount}
                seenAs={endedBand.seenAs}
                isBehindModal={endedBand.isBehindModal}
                onClose={endedBand.onClose}
                onLeave={endedBand.onLeave}
                onFit={endedBand.onFit}
              />
            {/key}
          {:else if band !== null && band.windowId === item.entry.windowId}
            <!-- Drawn anew for the next request, so that no press on the last one answers it. -->
            {#key band.request.request_id}
              <ApprovalDialog
                request={band.request}
                awaitingCount={band.awaitingCount}
                totalCount={band.totalCount}
                remainingMs={band.remainingMs}
                seenAs={band.seenAs}
                isBehindModal={band.isBehindModal}
                decisionFailure={band.decisionFailure}
                onDecide={band.onDecide}
                isShown={band.isShown}
                onFit={band.onFit}
              />
            {/key}
          {/if}
        </svelte:fragment>
      </FloatWindow>
    {/each}
  </div>
</section>

<style>
  .main-content {
    display: flex;
    flex-direction: column;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
  }

  /* Windows are absolutely positioned against this element and their
     rectangles come from its measured size, so it establishes the containing
     block and never scrolls. */
  .float-area {
    position: relative;
    flex: 1 1 auto;
    min-height: 0;
    overflow: hidden;
    /* Keeps the windows' z-order from competing with the overlay layer. */
    isolation: isolate;
  }
</style>
