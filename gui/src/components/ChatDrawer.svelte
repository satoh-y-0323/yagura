<script lang="ts">
  /**
   * The chat room as a drawer on the right of the work area: it narrows the
   * work area instead of covering windows. The header switches rooms; below
   * are who takes part, what has been said (following the newest message while
   * the list is at its bottom), and the composer with its `@` completion.
   *
   * It owns no IPC: the room state is handed in, and posting goes back out
   * through the callbacks the shell supplies. Only the drawer's width is kept
   * here, through `layout/stored-width` with `CHAT_DRAWER_WIDTH`.
   */
  import { afterUpdate, tick } from 'svelte';

  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import PopupMenu from './PopupMenu.svelte';
  import StatusBadge from './StatusBadge.svelte';
  import type { Rect } from './menu-position';
  import { keepFocus, provideFocusRoot } from './focus-keeper';
  import { closeOnEscape } from './panel-focus';
  import { pointerDrag, type PointerDragOptions } from './pointer-drag';
  import { tooltip } from './tooltip';
  import { isImeKey } from '../keymap/key-chord';
  import { ENTER_ACTS_ATTRIBUTE } from '../keymap/shortcut-dispatcher';
  import {
    namedRooms,
    resolveDisplayName,
    roomDisplayName,
    type ChatRoomState,
    type NamedChatRoom,
  } from '../chat/chat-store';
  import { CHAT_DRAWER_WIDTH } from '../chat/chat-drawer-width';
  import {
    followArrived,
    followScrolled,
    followShown,
    isAtBottom,
    type ChatFollow,
    type FollowStep,
  } from '../chat/chat-follow';
  import { splitPreparedForMiddleEllipsis } from '../chat/middle-ellipsis';
  import { describeUnresolved } from '../chat/unresolved-notice';
  import {
    dismissMention,
    filterMentionCandidates,
    insertMention,
    keepMentionSelection,
    openMention,
    type DismissedMention,
    type MentionCandidate,
    type MentionQuery,
  } from '../chat/mention-input';
  import { roomDeleteNote } from '../chat/room-actions';
  import {
    clampStoredWidth,
    createStoredWidth,
    stepStoredWidth,
    storedWidthRange,
  } from '../layout/stored-width';
  import { sliceDisplayText, type DisplayBlock, type DisplayLine } from '../display/untrusted-text';
  import type { UiText } from '../display/ui-text';
  import type {
    ChatDeliveryState,
    ChatMessage,
    ChatParticipant,
    ChatMessageFromKind,
    ChatPosted,
    ChatRoomInfo,
    WindowStatus,
  } from '../ipc/session-boundary';
  import {
    chat,
    describeChatPostedAt,
    describeDeliveryState,
    describeHaltReason,
    describeUndeliveredUnknownReason,
    hints,
  } from '../ui-messages';

  /** One run of the message body: a mention, or the plain text around it. */
  interface BodyRun {
    text: DisplayBlock;
    isMention: boolean;
  }

  export let room: ChatRoomState;
  export let onClose: () => void;
  /** Posts the body as written; resolves to the daemon's reply once it is on its way, else `null`. */
  export let onSend: (body: string) => Promise<ChatPosted | null>;
  /** Posts the body to every participant; resolves like {@link onSend}. */
  export let onBroadcast: (body: string) => Promise<ChatPosted | null>;
  /** The room list, in wire order, for the room switch. */
  export let rooms: ChatRoomInfo[];
  /** The room the drawer shows. */
  export let currentRoomId: string;
  /** Called with a room's id when it is chosen in the room switch. */
  export let onSelectRoom: (roomId: string) => void;
  /** Reads the room list again; the room menu waits for it so it decides from fresh rows. */
  export let onRefreshRooms: () => Promise<void>;
  /** Asks to clear the history of the room shown. */
  export let onClearRoom: (room: NamedChatRoom) => void;
  /** Asks to delete the room shown. */
  export let onDeleteRoom: (room: NamedChatRoom) => void;
  /** Each window's status, for the mark beside a window's name. */
  export let windowStatuses: ReadonlyMap<string, WindowStatus>;
  /** Whether the sidebar lists a window of the room shown. */
  export let roomHasWindows: boolean;
  /** Shows the room's windows in the sidebar. */
  export let onShowWindows: (roomId: string) => void;

  provideFocusRoot();
  keepFocus();

  const MENTION_PATTERN = /@(?:"[^"]*"|[^\s]+)/g;
  // Ties each explanatory sentence to the control it explains.
  const ROOM_MENU_NOTE_ID = 'chat-room-menu-note';
  const POST_HINT_ID = 'chat-post-hint';
  const SHOW_WINDOWS_BLOCK_ID = 'chat-show-windows-block';
  const INPUT_ID = 'chat-input';

  const widthStorage = createStoredWidth(CHAT_DRAWER_WIDTH);
  /** The width the user chose; a narrower work area draws the drawer narrower without changing it. */
  let storedWidth = widthStorage.load();
  /** The width the drawer shares with the work area, `null` until measured. */
  let contextWidth: number | null = null;
  let isResizing = false;

  let draft = '';
  let isPosting = false;
  let inputElement: HTMLTextAreaElement | undefined;
  let fittedDraft: string | null = null;
  let mention: MentionQuery | null = null;
  /** The mention last closed with Escape, kept closed until the text or the caret leaves it. */
  let dismissed: DismissedMention | null = null;
  let candidates: MentionCandidate[] = [];
  let activeCandidate = 0;
  /** The last post's mentions that reached no one, kept with the room it went to. */
  let unresolvedNotice: { roomId: string; text: UiText } | null = null;

  /** The rooms listed when the room switch opened, `null` while it is closed. */
  let switchMenu: { roomIds: readonly string[]; anchor: Rect } | null = null;
  let switchButton: HTMLButtonElement | undefined;
  /** The room the room menu was opened on, `null` while it is closed. */
  let actionsMenu: { roomId: string; anchor: Rect } | null = null;
  let actionsButton: HTMLButtonElement | undefined;
  let sendMenuAnchor: Rect | null = null;
  let sendMenuButton: HTMLButtonElement | undefined;

  let listElement: HTMLElement | undefined;
  let follow: ChatFollow = followShown([]).follow;
  let unread = 0;
  let shownRoomId: string | null = null;
  let shownMessages: readonly ChatMessage[] | null = null;
  let isLatestPending = false;

  $: shownWidth = clampStoredWidth(CHAT_DRAWER_WIDTH, storedWidth, contextWidth ?? undefined);
  $: widthRange = storedWidthRange(CHAT_DRAWER_WIDTH, contextWidth ?? undefined);
  $: halt = room.halted;
  $: shownUnresolved =
    unresolvedNotice !== null && unresolvedNotice.roomId === currentRoomId
      ? unresolvedNotice.text
      : null;
  $: refreshOpenMention(room.roster);
  $: isMentionOpen = mention !== null && candidates.length > 0;
  $: postBlock = postBlockOf(draft, isPosting);
  $: currentRoom = rooms.find((entry) => entry.room_id === currentRoomId);
  $: currentRoomName = roomDisplayName(currentRoom, currentRoomId);
  $: listedRooms = namedRooms(rooms);
  $: listedIds = new Set(listedRooms.map((row) => row.room_id));
  // A room that left the list while a menu named it takes the menu with it.
  $: isSwitchShown =
    switchMenu !== null && switchMenu.roomIds.every((roomId) => listedIds.has(roomId));
  $: actionsRoom =
    actionsMenu === null || actionsMenu.roomId !== currentRoomId
      ? undefined
      : listedRooms.find((row) => row.room_id === actionsMenu?.roomId);
  $: deleteNote = actionsRoom === undefined ? null : roomDeleteNote(actionsRoom);
  $: showWindowsBlock = roomHasWindows ? null : chat.noWindowsInRoom;
  $: trackMessages(room);

  afterUpdate(() => {
    if (isLatestPending) {
      isLatestPending = false;
      showLatest();
    }
    if (draft !== fittedDraft) {
      fittedDraft = draft;
      fitInputHeight();
    }
  });

  /** Keeps `contextWidth` on the width of the row the drawer shares with the work area. */
  function measureContext(node: HTMLElement): { destroy: () => void } {
    const row = node.parentElement;
    if (row === null) {
      return { destroy: () => {} };
    }
    const measure = (): void => {
      // A row that is not laid out has no width to bound the drawer with.
      contextWidth = row.clientWidth > 0 ? row.clientWidth : null;
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(row);
    return { destroy: () => observer.disconnect() };
  }

  // The handle is on the drawer's left edge, so moving left widens it.
  const widthDrag: PointerDragOptions<number> = {
    start: () => {
      isResizing = true;
      return shownWidth;
    },
    move: (startWidth, { dx }) => {
      storedWidth = clampStoredWidth(CHAT_DRAWER_WIDTH, startWidth - dx, contextWidth ?? undefined);
    },
    end: () => {
      isResizing = false;
      widthStorage.save(storedWidth);
    },
  };

  function handleHandleKeydown(event: KeyboardEvent): void {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') {
      return;
    }
    event.preventDefault();
    storedWidth = stepStoredWidth(
      CHAT_DRAWER_WIDTH,
      shownWidth,
      event.key === 'ArrowLeft' ? 'wider' : 'narrower',
      contextWidth ?? undefined
    );
    widthStorage.save(storedWidth);
  }

  function applyFollow(step: FollowStep): void {
    follow = step.follow;
    unread = step.unread;
    if (step.scrollToLatest) {
      isLatestPending = true;
    }
  }

  /** A room switched to shows its latest message; messages arriving in the room shown are followed. */
  function trackMessages(next: ChatRoomState): void {
    if (next.roomId !== shownRoomId) {
      shownRoomId = next.roomId;
      shownMessages = next.messages;
      applyFollow(followShown(next.messages));
      return;
    }
    if (next.messages !== shownMessages) {
      shownMessages = next.messages;
      applyFollow(followArrived(follow, next.messages));
    }
  }

  function handleListScroll(): void {
    if (listElement !== undefined) {
      applyFollow(followScrolled(follow, isAtBottom(listElement), room.messages));
    }
  }

  // Scrolling only: focus stays where it is.
  function showLatest(): void {
    listElement?.lastElementChild?.scrollIntoView({ block: 'end', inline: 'nearest' });
  }

  /** Grows the composer with its text, up to the height its style allows. */
  function fitInputHeight(): void {
    if (inputElement === undefined) {
      return;
    }
    inputElement.style.height = 'auto';
    inputElement.style.height = `${inputElement.scrollHeight}px`;
  }

  function describeFromKind(kind: ChatMessageFromKind): UiText {
    switch (kind) {
      case 'user':
        return chat.fromKindUser;
      case 'window':
        return chat.fromKindWindow;
      case 'system':
        return chat.fromKindSystem;
      case 'external':
        return chat.fromKindExternal;
      default: {
        const unreachable: never = kind;
        return unreachable;
      }
    }
  }

  /** The status tone vocabulary the delivery chip is coloured from. */
  function deliveryTone(state: ChatDeliveryState): string {
    switch (state) {
      case 'delivered':
        return 'active';
      case 'queued':
        return 'quiet';
      default:
        return 'unknown';
    }
  }

  /** The participant's name for a delivery, falling back to the window id. */
  function deliveryTarget(windowId: string): DisplayLine {
    return resolveDisplayName(room, windowId);
  }

  function senderStatus(message: ChatMessage): WindowStatus | undefined {
    return message.from_window_id === null ? undefined : windowStatuses.get(message.from_window_id);
  }

  /**
   * Splits a prepared body so its mentions can be drawn apart from the text.
   * No written-out character holds `@`, `"` or a space, so a mention never
   * starts or ends inside one.
   */
  function bodyRuns(body: DisplayBlock): BodyRun[] {
    const runs: BodyRun[] = [];
    let cursor = 0;
    MENTION_PATTERN.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = MENTION_PATTERN.exec(body)) !== null) {
      const end = match.index + match[0].length;
      if (match.index > cursor) {
        runs.push({ text: sliceDisplayText(body, cursor, match.index), isMention: false });
      }
      runs.push({ text: sliceDisplayText(body, match.index, end), isMention: true });
      cursor = end;
    }
    if (cursor < body.length) {
      runs.push({ text: sliceDisplayText(body, cursor), isMention: false });
    }
    return runs;
  }

  function anchorOf(element: HTMLElement | undefined): Rect | null {
    const rect = element?.getBoundingClientRect();
    return rect === undefined
      ? null
      : { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
  }

  function toggleSwitchMenu(): void {
    const anchor = anchorOf(switchButton);
    switchMenu =
      isSwitchShown || anchor === null
        ? null
        : { roomIds: listedRooms.map((row) => row.room_id), anchor };
  }

  function closeSwitchMenu(): void {
    switchMenu = null;
  }

  async function toggleActionsMenu(): Promise<void> {
    if (actionsRoom !== undefined) {
      actionsMenu = null;
      return;
    }
    const roomId = currentRoomId;
    // Opening a window does not always push a chat change, so whether the
    // room may be deleted is read again before the menu shows it.
    await onRefreshRooms();
    const anchor = anchorOf(actionsButton);
    actionsMenu = anchor === null ? null : { roomId, anchor };
  }

  function closeActionsMenu(): void {
    actionsMenu = null;
  }

  function chooseRoomAction(action: (room: NamedChatRoom) => void): void {
    if (actionsRoom !== undefined) {
      action(actionsRoom);
    }
  }

  function toggleSendMenu(): void {
    sendMenuAnchor = sendMenuAnchor === null ? anchorOf(sendMenuButton) : null;
  }

  function closeSendMenu(): void {
    sendMenuAnchor = null;
  }

  function keepFocusOnPress(event: MouseEvent): void {
    event.preventDefault();
  }

  function closeMention(): void {
    mention = null;
    candidates = [];
    activeCandidate = 0;
  }

  /** Re-reads the mention the caret sits in, after every edit or caret move. */
  function syncMention(): void {
    const element = inputElement;
    if (element === undefined) {
      closeMention();
      return;
    }
    const next = openMention(draft, element.selectionStart, dismissed);
    dismissed = next.dismissed;
    const found = next.mention;
    if (found === null) {
      closeMention();
      return;
    }
    placeMention(found, room.roster);
  }

  /** Offers `found`'s candidates from `roster`, keeping the highlight on the same candidate. */
  function placeMention(found: MentionQuery, roster: ChatParticipant[]): void {
    const nextCandidates = filterMentionCandidates(roster, found.query);
    activeCandidate = keepMentionSelection(
      { mention, candidates, active: activeCandidate },
      { mention: found, candidates: nextCandidates }
    );
    mention = found;
    candidates = nextCandidates;
  }

  /** A roster that changed under an open mention changes what it offers. */
  function refreshOpenMention(roster: ChatParticipant[]): void {
    if (mention !== null) {
      placeMention(mention, roster);
    }
  }

  async function applyCandidate(candidate: MentionCandidate): Promise<void> {
    const current = mention;
    if (current === null) {
      return;
    }
    const next = insertMention(draft, current, candidate.name);
    draft = next.text;
    closeMention();
    await tick();
    inputElement?.focus();
    inputElement?.setSelectionRange(next.caret, next.caret);
  }

  /** Why Send and Send to everyone cannot act now, or null while they can. */
  function postBlockOf(text: string, posting: boolean): UiText | null {
    if (posting) {
      return chat.sending;
    }
    return text.trim() === '' ? chat.writeFirst : null;
  }

  async function post(broadcast: boolean): Promise<void> {
    // Judged from the current values, not `postBlock`, which updates only on the next flush.
    if (postBlockOf(draft, isPosting) !== null) {
      return;
    }
    const body = draft.trim();
    isPosting = true;
    unresolvedNotice = null;
    const roomId = currentRoomId;
    try {
      const posted = broadcast ? await onBroadcast(body) : await onSend(body);
      if (posted !== null) {
        draft = '';
        closeMention();
        const text = describeUnresolved(posted.unresolved);
        unresolvedNotice = text === null ? null : { roomId, text };
      }
    } finally {
      isPosting = false;
    }
  }

  function handleInputKeydown(event: KeyboardEvent): void {
    // The input method owns the Enter that confirms and the Esc that cancels.
    if (isImeKey(event)) {
      return;
    }
    if (isMentionOpen) {
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        const step = event.key === 'ArrowDown' ? 1 : candidates.length - 1;
        activeCandidate = (activeCandidate + step) % candidates.length;
        event.preventDefault();
        return;
      }
      if (event.key === 'Enter' || event.key === 'Tab') {
        const candidate = candidates[activeCandidate];
        if (candidate !== undefined) {
          event.preventDefault();
          void applyCandidate(candidate);
        }
        return;
      }
      if (event.key === 'Escape') {
        if (mention !== null) {
          dismissed = dismissMention(draft, mention);
        }
        closeMention();
        event.preventDefault();
        return;
      }
    }
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault();
      void post(false);
    }
  }
</script>

<aside
  class="chat-drawer"
  data-focus-root="chat"
  aria-label={chat.panelTitle}
  style:width="{shownWidth}px"
  use:closeOnEscape={onClose}
  use:measureContext
>
  <!-- A focusable separator is a widget (WAI-ARIA window splitter); the check reads the role as static. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex a11y_no_noninteractive_element_interactions -->
  <div
    class="chat-drawer__handle"
    class:chat-drawer__handle--active={isResizing}
    role="separator"
    aria-orientation="vertical"
    aria-label={chat.resizeDrawer}
    aria-valuenow={shownWidth}
    aria-valuemin={widthRange.min}
    aria-valuemax={Number.isFinite(widthRange.max) ? widthRange.max : undefined}
    tabindex="0"
    use:pointerDrag={widthDrag}
    on:keydown={handleHandleKeydown}
  ></div>

  <div class="chat-drawer__head">
    <h2 class="chat-drawer__heading" tabindex="-1" data-focus-heading>
      <button
        type="button"
        class="room-switch"
        bind:this={switchButton}
        aria-haspopup="menu"
        aria-expanded={isSwitchShown}
        on:click={toggleSwitchMenu}
      >
        <span class="room-switch__name">{currentRoomName}</span>
        {#if currentRoom?.needs_user === true}
          <span class="needs-you-dot" role="img" aria-label={chat.roomNeedsYouLabel}></span>
        {/if}
        <Icon name="chevron-down" size="xs" />
      </button>
    </h2>
    <div class="chat-drawer__head-actions">
      <button
        type="button"
        class="btn btn-ghost"
        aria-disabled={showWindowsBlock === null ? undefined : 'true'}
        aria-describedby={showWindowsBlock === null ? undefined : SHOW_WINDOWS_BLOCK_ID}
        use:tooltip={showWindowsBlock === null
          ? undefined
          : { text: showWindowsBlock, announcedElsewhere: true }}
        on:click={() => onShowWindows(currentRoomId)}
      >
        {chat.showWindows}
      </button>
      {#if showWindowsBlock !== null}
        <span id={SHOW_WINDOWS_BLOCK_ID} hidden>{showWindowsBlock}</span>
      {/if}
      <IconButton
        class="chat-drawer__icon"
        bind:element={actionsButton}
        label={chat.roomActionsLabel}
        aria-haspopup="menu"
        aria-expanded={actionsRoom !== undefined}
        on:click={() => void toggleActionsMenu()}
      >
        <Icon name="ellipsis" size="sm" />
      </IconButton>
      <IconButton class="chat-drawer__icon" label={chat.closePanel} on:click={onClose}>
        <Icon name="x" />
      </IconButton>
    </div>
  </div>

  <PopupMenu
    isOpen={isSwitchShown}
    anchor={switchMenu?.anchor ?? null}
    keepOpenWithin={switchButton}
    onClose={closeSwitchMenu}
  >
    <div class="room-switch__list" role="group" aria-label={chat.roomsHeading}>
      {#each listedRooms as row (row.room_id)}
        {@const name = splitPreparedForMiddleEllipsis(row.displayName)}
        <button
          type="button"
          class="popup-menu__item"
          role="menuitemradio"
          aria-checked={row.room_id === currentRoomId}
          data-focus-scope="room:{row.room_id}"
          on:click={() => onSelectRoom(row.room_id)}
        >
          <span class="popup-menu__icon">
            {#if row.room_id === currentRoomId}<Icon name="check" />{/if}
          </span>
          <span class="popup-menu__label room-switch__item-name"
            ><span class="room-switch__name-head">{name.head}</span><span
              class="room-switch__name-tail">{name.tail}</span
            ></span
          >
          <span class="popup-menu__badge room-switch__meta">
            {chat.roomParticipantCount(row.participant_count)}
            {#if row.halted}
              <span class="room-switch__stop"
                ><Icon name="circle-stop" size="xs" label={chat.roomStoppedLabel} /></span
              >
            {/if}
            {#if row.needs_user}
              <span class="needs-you-dot" role="img" aria-label={chat.roomNeedsYouLabel}></span>
            {/if}
          </span>
        </button>
      {/each}
    </div>
  </PopupMenu>

  <PopupMenu
    isOpen={actionsRoom !== undefined}
    anchor={actionsMenu?.anchor ?? null}
    keepOpenWithin={actionsButton}
    onClose={closeActionsMenu}
  >
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      on:click={() => chooseRoomAction(onClearRoom)}
    >
      <span class="popup-menu__label">{chat.clearHistoryItem}</span>
    </button>
    <hr class="popup-menu__divider" />
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={deleteNote === null ? undefined : 'true'}
      aria-describedby={deleteNote === null ? undefined : ROOM_MENU_NOTE_ID}
      on:click={() => chooseRoomAction(onDeleteRoom)}
    >
      <span class="popup-menu__label">{chat.deleteRoomItem}</span>
    </button>
    {#if deleteNote !== null}
      <div id={ROOM_MENU_NOTE_ID} class="room-menu__note">{deleteNote}</div>
    {/if}
  </PopupMenu>

  {#if halt !== null}
    <p class="chat-notice" role="status">
      <span class="chat-notice__text">{describeHaltReason(halt.reason)}</span>
    </p>
  {/if}

  {#if room.roster.length > 0}
    <details class="participants">
      <summary class="participants__summary">
        <span>{chat.participantsSummary(room.roster.length)}</span>
        {#each room.roster as participant (participant.window_id)}
          {@const status = windowStatuses.get(participant.window_id)}
          <span class="participant-chip">
            {#if status !== undefined}<StatusBadge {status} variant="icon" />{/if}
            {participant.displayName}
          </span>
        {/each}
      </summary>
      <ul class="participants__list">
        {#each room.roster as participant (participant.window_id)}
          <li>
            <span class="participants__name">{participant.displayName}</span>
            <span class="participants__id">{participant.displayWindowId}</span>
          </li>
        {/each}
      </ul>
    </details>
  {/if}

  <div class="chat-drawer__list-frame">
    <div class="chat-drawer__list" bind:this={listElement} on:scroll={handleListScroll}>
      {#if room.messages.length === 0}
        <p class="chat-drawer__empty">{chat.emptyMessages}</p>
      {/if}

      {#each room.messages as message (message.seq)}
        {@const status = senderStatus(message)}
        <article class="msg" data-from={message.from_kind}>
          <div class="msg__head">
            {#if status !== undefined}<StatusBadge {status} variant="icon" />{/if}
            <span class="msg__name">{message.displayFromName}</span>
            <span class="msg__kind">{describeFromKind(message.from_kind)}</span>
            {#if message.broadcast}
              <span class="msg__broadcast">{chat.broadcastMarker}</span>
            {/if}
            <time class="msg__time">{describeChatPostedAt(message.at_ms)}</time>
          </div>
          <p class="msg__body">
            {#each bodyRuns(message.body) as run, index (index)}
              {#if run.isMention}<span class="msg__mention">{run.text}</span>{:else}{run.text}{/if}
            {/each}
          </p>
          {#if message.deliveries.length > 0}
            <div class="msg__deliveries">
              {#each message.deliveries as delivery (delivery.window_id)}
                <span class="delivery" data-tone={deliveryTone(delivery.state)}>
                  <span class="delivery__to">{deliveryTarget(delivery.window_id)}</span>
                  <span
                    >{delivery.state === 'undelivered_unknown'
                      ? describeUndeliveredUnknownReason(delivery)
                      : describeDeliveryState(delivery.state)}</span
                  >
                  {#if delivery.state === 'queued' && delivery.note}
                    <span class="delivery__note">{delivery.note}</span>
                  {/if}
                </span>
              {/each}
            </div>
          {/if}
        </article>
      {/each}
    </div>

    {#if unread > 0}
      <!-- A pointer press scrolls without taking focus from where it is. -->
      <button
        type="button"
        class="new-messages"
        on:mousedown={keepFocusOnPress}
        on:click={showLatest}
      >
        {chat.newMessages(unread)}
        <Icon name="chevron-down" size="xs" />
      </button>
    {/if}
  </div>

  {#if shownUnresolved !== null}
    <p class="chat-notice" role="status" data-focus-scope="undelivered">
      <span class="chat-notice__text">{shownUnresolved}</span>
      <IconButton
        class="banner-close"
        label={hints.dismissNotice}
        on:click={() => (unresolvedNotice = null)}
      >
        <Icon name="x" />
      </IconButton>
    </p>
  {/if}

  <div class="composer">
    <div class="composer__mention-anchor">
      {#if isMentionOpen}
        <div class="mention-menu" aria-label={chat.rosterLabel}>
          <ul class="mention-menu__list">
            {#each candidates as candidate, index (candidate.windowId ?? candidate.name)}
              <li>
                <button
                  type="button"
                  class="mention-menu__item"
                  data-selected={index === activeCandidate}
                  on:click={() => void applyCandidate(candidate)}
                >
                  <span class="mention-menu__name">{candidate.displayName}</span>
                </button>
              </li>
            {/each}
          </ul>
        </div>
      {/if}
    </div>

    <label class="composer__label" for={INPUT_ID}>{chat.inputLabel(currentRoomName)}</label>
    <textarea
      id={INPUT_ID}
      class="chat-input"
      data-focus-home
      {...{ [ENTER_ACTS_ATTRIBUTE]: '' }}
      rows="1"
      bind:this={inputElement}
      bind:value={draft}
      placeholder={chat.inputPlaceholder}
      spellcheck="false"
      on:input={syncMention}
      on:click={syncMention}
      on:keyup={syncMention}
      on:keydown={handleInputKeydown}></textarea>

    <div class="composer__bar">
      <span id={POST_HINT_ID} class="composer__hint"
        >{postBlock ?? (halt === null ? chat.sendHint : chat.haltedHint)}</span
      >
      <span class="send-split">
        <button
          type="button"
          class="btn btn-primary send-split__main"
          aria-disabled={postBlock === null ? undefined : 'true'}
          aria-describedby={postBlock === null ? undefined : POST_HINT_ID}
          on:click={() => void post(false)}
        >
          {chat.sendButton}
        </button>
        <IconButton
          class="btn btn-primary send-split__more"
          bind:element={sendMenuButton}
          label={chat.moreSendOptions}
          aria-haspopup="menu"
          aria-expanded={sendMenuAnchor !== null}
          on:click={toggleSendMenu}
        >
          <Icon name="chevron-down" size="sm" />
        </IconButton>
      </span>
    </div>
  </div>

  <PopupMenu
    isOpen={sendMenuAnchor !== null}
    anchor={sendMenuAnchor}
    keepOpenWithin={sendMenuButton}
    onClose={closeSendMenu}
  >
    <button
      type="button"
      class="popup-menu__item"
      role="menuitem"
      aria-disabled={postBlock === null ? undefined : 'true'}
      aria-describedby={postBlock === null ? undefined : POST_HINT_ID}
      on:click={() => void post(true)}
    >
      <span class="popup-menu__label">{chat.broadcastItem}</span>
      {#if postBlock !== null}<span class="popup-menu__badge" aria-hidden="true">{postBlock}</span
        >{/if}
    </button>
  </PopupMenu>
</aside>

<style>
  .chat-drawer {
    position: relative;
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    border-left: var(--line-width) solid var(--line);
    background-color: var(--bg-raised);
    color: var(--fg-default);
    font-size: var(--text-sm);
  }

  /* A grab area over the drawer's left edge; the line it draws thickens while used. */
  .chat-drawer__handle {
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(-1 * var(--space-1));
    z-index: 1;
    width: var(--space-2);
    cursor: ew-resize;
    touch-action: none;
  }

  .chat-drawer__handle:hover,
  .chat-drawer__handle--active {
    background-image: linear-gradient(var(--accent), var(--accent));
    background-repeat: no-repeat;
    background-position: center;
    background-size: var(--line-width-strong) 100%;
  }

  .chat-drawer__handle:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: -2px;
  }

  .chat-drawer__head {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-1_5);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
    border-bottom: var(--line-width) solid var(--line);
  }

  .chat-drawer__heading {
    flex: 1 1 auto;
    min-width: 0;
    margin: 0;
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
  }

  .chat-drawer__heading:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: 2px;
  }

  .chat-drawer__head-actions {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-0_5);
  }

  .chat-drawer__head-actions :global(.chat-drawer__icon) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--icon-button-size);
    height: var(--icon-button-size);
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-muted);
    cursor: pointer;
  }

  .chat-drawer__head-actions :global(.chat-drawer__icon:hover),
  .chat-drawer__head-actions :global(.chat-drawer__icon[aria-expanded='true']) {
    background-color: var(--bg-hover);
    color: var(--fg-default);
  }

  .chat-drawer__head-actions :global(.chat-drawer__icon:focus-visible) {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: 2px;
  }

  .room-switch {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1_5);
    max-width: 100%;
    min-height: var(--button-height);
    padding: 0 var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }

  .room-switch:hover,
  .room-switch[aria-expanded='true'] {
    background-color: var(--bg-hover);
  }

  .room-switch:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: 2px;
  }

  .room-switch__name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .needs-you-dot {
    flex: 0 0 auto;
    display: inline-block;
    width: 7px;
    height: 7px;
    border-radius: var(--radius-full);
    background-color: var(--st-approval);
  }

  /* Rooms have no upper count, so a long list scrolls inside the menu instead of leaving the window. */
  .room-switch__list {
    display: flex;
    flex-direction: column;
    gap: var(--space-0_5);
    max-width: 360px;
    max-height: min(60vh, 360px);
    overflow-y: auto;
  }

  .room-switch__item-name {
    display: flex;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
  }

  /* Shrinks first, but keeps its first grapheme and the ellipsis. */
  .room-switch__name-head {
    flex: 0 100 auto;
    min-width: calc(1em + 1ch);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .room-switch__name-tail {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
  }

  .room-switch__meta {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    white-space: nowrap;
  }

  .room-switch__stop {
    display: inline-flex;
    color: var(--danger);
  }

  .room-menu__note {
    padding: 0 var(--space-2) var(--space-0_5);
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .chat-notice {
    flex: 0 0 auto;
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    margin: var(--space-2) var(--space-2) 0;
    padding: var(--space-1_5) var(--space-2);
    border-radius: var(--radius-sm);
    background-color: var(--st-approval-tint);
    color: var(--fg-default);
    font-size: var(--text-xs);
  }

  .chat-notice__text {
    flex: 1 1 auto;
    min-width: 0;
  }

  .participants {
    flex: 0 0 auto;
    border-bottom: var(--line-width) solid var(--line);
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .participants__summary {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1_5);
    padding: var(--space-1_5) var(--space-3);
    cursor: pointer;
  }

  .participants__summary:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: -2px;
  }

  .participant-chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-full);
    color: var(--fg-default);
  }

  .participants__list {
    list-style: none;
    margin: 0;
    padding: 0 var(--space-3) var(--space-2);
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .participants__list li {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }

  .participants__name {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--fg-default);
    font-weight: var(--weight-semibold);
  }

  .participants__id {
    flex: 0 0 auto;
    font-family: var(--font-mono);
    font-size: var(--text-2xs);
  }

  .chat-drawer__list-frame {
    position: relative;
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .chat-drawer__list {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    /* Contained so adding a message does not lay out every message again.
       Its size comes from the drawer's flex layout, which `contain: strict` relies on. */
    contain: strict;
    padding: var(--space-2) var(--space-3);
    /* The newest message is shown with the padding below it, so the list counts as at its bottom. */
    scroll-padding-block-end: var(--space-2);
  }

  .chat-drawer__list > * + * {
    margin-block-start: var(--space-3);
  }

  .chat-drawer__empty {
    margin: 0;
    color: var(--fg-muted);
  }

  .new-messages {
    position: absolute;
    left: 50%;
    bottom: var(--space-2);
    translate: -50% 0;
    display: inline-flex;
    align-items: center;
    gap: var(--space-1_5);
    padding: var(--space-1) var(--space-3);
    border: none;
    border-radius: var(--radius-full);
    background-color: var(--accent);
    color: var(--on-accent);
    box-shadow: var(--shadow-popover);
    font: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    cursor: pointer;
  }

  .new-messages:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: 2px;
  }

  /* Block rows, not flex: WebKit re-lays out every flex row when one row is added. */
  .msg > * + * {
    margin-block-start: var(--space-0_5);
  }

  .msg[data-from='system'] {
    padding-left: var(--space-2);
    border-left: var(--line-width-strong) solid var(--st-approval);
  }

  .msg__head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1_5);
    font-size: var(--text-xs);
  }

  .msg__name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: var(--weight-semibold);
  }

  .msg__kind {
    color: var(--fg-muted);
  }

  .msg__broadcast {
    padding: 0 var(--space-1);
    border-radius: var(--radius-xs);
    background-color: var(--accent);
    color: var(--on-accent);
    font-size: var(--text-2xs);
    font-weight: var(--weight-semibold);
  }

  .msg__time {
    margin-left: auto;
    color: var(--fg-faint);
    font-variant-numeric: tabular-nums;
  }

  .msg__body {
    margin-inline: 0;
    margin-block-end: 0;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .msg__mention {
    color: var(--accent);
    font-weight: var(--weight-semibold);
  }

  .msg__deliveries {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .delivery {
    display: inline-flex;
    align-items: baseline;
    gap: var(--space-1);
    max-width: 100%;
    padding: 0 var(--space-1_5);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-full);
    color: var(--fg-muted);
    font-size: var(--text-2xs);
  }

  .delivery__to {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--font-mono);
  }

  .delivery[data-tone='active'] {
    border-color: var(--st-running);
    color: var(--fg-default);
  }

  .delivery[data-tone='unknown'] {
    border-style: dashed;
  }

  .composer {
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-1_5);
    padding: var(--space-2);
    border-top: var(--line-width) solid var(--line);
  }

  /* The composer's name for reading tools; the eye has the placeholder and the header. */
  .composer__label {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .composer__mention-anchor {
    position: relative;
    height: 0;
    margin-bottom: calc(-1 * var(--space-1_5));
  }

  /* Six lines at most; past that the composer scrolls. */
  .chat-input {
    width: 100%;
    max-height: calc(6 * var(--leading-sm) + 2 * var(--space-1_5) + 2 * var(--line-width));
    resize: none;
    overflow-y: auto;
    padding: var(--space-1_5) var(--space-2);
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-md);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
    font-family: inherit;
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
  }

  .chat-input::placeholder {
    color: var(--fg-faint);
  }

  .chat-input:focus-visible {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: 1px;
  }

  .composer__bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .composer__hint {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--fg-faint);
    font-size: var(--text-2xs);
  }

  .send-split {
    flex: 0 0 auto;
    display: inline-flex;
  }

  .send-split__main {
    border-start-end-radius: 0;
    border-end-end-radius: 0;
  }

  .send-split :global(.send-split__more) {
    display: inline-flex;
    align-items: center;
    padding: 0 var(--space-1_5);
    border-inline-start-color: var(--on-accent);
    border-start-start-radius: 0;
    border-end-start-radius: 0;
  }

  .mention-menu {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 2;
    max-height: 11rem;
    overflow-y: auto;
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-raised);
    box-shadow: var(--shadow-popover);
  }

  .mention-menu__list {
    list-style: none;
    margin: 0;
    padding: var(--space-1);
    display: flex;
    flex-direction: column;
    gap: var(--space-0_5);
  }

  .mention-menu__item {
    width: 100%;
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    font-family: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }

  .mention-menu__item[data-selected='true'] {
    background-color: var(--bg-selected);
  }

  .mention-menu__name {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: var(--weight-semibold);
  }
</style>
