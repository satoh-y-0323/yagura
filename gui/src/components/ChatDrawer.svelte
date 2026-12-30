<script lang="ts">
  /**
   * The chat room as a drawer on the right of the work area: it narrows the
   * work area instead of covering windows. The header switches rooms; below
   * are who takes part, what has been said (following the newest message while
   * the list is at its bottom, and else staying where the user reads), and the
   * composer with its `@` completion.
   *
   * It owns no IPC: the room state is handed in, and posting goes back out
   * through the callbacks the shell supplies. Only the drawer's width is kept
   * here, through `layout/stored-width` with `CHAT_DRAWER_WIDTH`.
   */
  import { afterUpdate, tick } from 'svelte';

  import ChatMessageList from './ChatMessageList.svelte';
  import ChatParticipants from './ChatParticipants.svelte';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import PopupMenu from './PopupMenu.svelte';
  import type { Rect } from './menu-position';
  import { keepFocus, provideFocusRoot } from './focus-keeper';
  import {
    goToRow,
    heldPlaceIn,
    isRowKey,
    restorePlace,
    rowAround,
    seqOf,
    watchSize,
    type HeldPlace,
  } from './held-place';
  import { closeOnEscape } from './panel-focus';
  import { pointerDrag, type PointerDragOptions } from './pointer-drag';
  import { tooltip } from './tooltip';
  import { isImeKey } from '../keymap/key-chord';
  import { ENTER_ACTS_ATTRIBUTE } from '../keymap/shortcut-dispatcher';
  import {
    createChatRowChunks,
    createChatRowViews,
    namedRooms,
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
    keptWidth,
    stepStoredWidth,
    storedWidthRange,
  } from '../layout/stored-width';
  import type { UiText } from '../display/ui-text';
  import type {
    ChatMessage,
    ChatParticipant,
    ChatPosted,
    ChatRoomInfo,
  } from '../ipc/session-boundary';
  import type { ShownStatus } from '../shown-status';
  import { chat, describeHaltReason, hints } from '../ui-messages';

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
  export let windowStatuses: ReadonlyMap<string, ShownStatus>;
  /** Whether the sidebar lists a window of the room shown. */
  export let roomHasWindows: boolean;
  /** Shows the room's windows in the sidebar. */
  export let onShowWindows: (roomId: string) => void;

  provideFocusRoot();
  keepFocus();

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
  /** A copy of the composer's field that nobody sees, always as high as its text needs. */
  let measureElement: HTMLTextAreaElement | undefined;
  let fittedDraft: string | null = null;
  let fittedWidth = 0;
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
  let mentionMenu: HTMLElement | undefined;
  let follow: ChatFollow = followShown([]).follow;
  let unread = 0;
  /** Where the user reads while the list is not at its bottom. */
  let place: HeldPlace | null = null;
  /** Where the list was last scrolled to from here; a scroll event there is no move of the user. */
  let settledTop: number | null = null;
  /** Whether the room shown was put in its place yet; until then no scroll is the user's. */
  let isPlaced = false;
  /** The seq of the message the focus is on or in, `null` while it is outside the list. */
  let focusedSeq: number | null = null;
  /** The seqs of the long messages shown whole. */
  let expanded: ReadonlySet<number> = new Set();
  let shownRoomId: string | null = null;
  let shownMessages: readonly ChatMessage[] | null = null;
  const rowViewsOf = createChatRowViews([chat.senderYou, chat.senderExternal, chat.senderYagura]);
  const rowChunksOf = createChatRowChunks();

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
  $: rowChunks = rowChunksOf(rowViewsOf(room, windowStatuses));
  $: tabStop = tabStopOf(room.messages, focusedSeq, follow, place);

  afterUpdate(() => {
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
  const widthDrag: PointerDragOptions<{ kept: number; shown: number }> = {
    start: () => {
      isResizing = true;
      return { kept: storedWidth, shown: shownWidth };
    },
    move: ({ kept, shown }, { dx }) => {
      storedWidth = widthToKeep(kept, shown, shown - dx);
    },
    end: () => {
      isResizing = false;
      widthStorage.save(storedWidth);
    },
  };

  function widthToKeep(kept: number, shown: number, wanted: number): number {
    return keptWidth(CHAT_DRAWER_WIDTH, kept, shown, wanted, contextWidth ?? undefined);
  }

  function handleHandleKeydown(event: KeyboardEvent): void {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') {
      return;
    }
    event.preventDefault();
    const wanted = stepStoredWidth(
      CHAT_DRAWER_WIDTH,
      shownWidth,
      event.key === 'ArrowLeft' ? 'wider' : 'narrower',
      contextWidth ?? undefined
    );
    storedWidth = widthToKeep(storedWidth, shownWidth, wanted);
    widthStorage.save(storedWidth);
  }

  function applyFollow(step: FollowStep): void {
    follow = step.follow;
    unread = step.unread;
  }

  /** A room switched to shows its latest message; messages arriving in the room shown are followed. */
  function trackMessages(next: ChatRoomState): void {
    if (next.roomId !== shownRoomId) {
      shownRoomId = next.roomId;
      shownMessages = next.messages;
      expanded = new Set();
      place = null;
      isPlaced = false;
      applyFollow(followShown(next.messages));
      void settleOnceDrawn();
      return;
    }
    if (next.messages !== shownMessages) {
      // The rows are still the ones before: a move of the user not heard of yet counts.
      noteScroll();
      shownMessages = next.messages;
      applyFollow(followArrived(follow, next.messages));
      void settleOnceDrawn();
    }
  }

  // The rows can be drawn in a later batch of the flush than this component's
  // `afterUpdate`; `tick` resolves once every pending change is in the DOM.
  async function settleOnceDrawn(): Promise<void> {
    await tick();
    settle();
  }

  /**
   * Puts the list back where it was after its rows or its size changed: at its
   * bottom, or at the row the user reads.
   */
  function settle(): void {
    if (listElement === undefined) {
      return;
    }
    if (follow.atBottom) {
      listElement.scrollTop = listElement.scrollHeight;
    } else if (place !== null) {
      restorePlace(listElement, place);
    }
    settledTop = listElement.scrollTop;
    isPlaced = true;
  }

  /** Takes note of where the user scrolled to, if they did. */
  function noteScroll(): void {
    if (!isPlaced || listElement === undefined || listElement.scrollTop === settledTop) {
      return;
    }
    noteWhereListIs(listElement);
  }

  function noteWhereListIs(list: HTMLElement): void {
    settledTop = null;
    place = heldPlaceIn(list);
    applyFollow(followScrolled(follow, isAtBottom(list), shownMessages ?? []));
  }

  // Scrolling only: focus stays where it is.
  function showLatest(): void {
    applyFollow(followScrolled(follow, true, room.messages));
    settle();
  }

  /** Where Tab enters the list: where the focus was, else the newest message, or the one read. */
  function tabStopOf(
    messages: readonly ChatMessage[],
    focused: number | null,
    { atBottom }: ChatFollow,
    read: HeldPlace | null
  ): number | null {
    const wanted = focused ?? (atBottom ? null : (read?.seq ?? null));
    if (wanted !== null && messages.some((message) => message.seq === wanted)) {
      return wanted;
    }
    return messages[messages.length - 1]?.seq ?? null;
  }

  function handleListFocusIn(event: FocusEvent): void {
    const row = rowAround(event.target);
    focusedSeq = row === null ? null : seqOf(row);
  }

  function handleListFocusOut(event: FocusEvent): void {
    if (rowAround(event.relatedTarget) === null) {
      focusedSeq = null;
    }
  }

  function handleListKeydown(event: KeyboardEvent): void {
    const row = rowAround(event.target);
    const isPlain = !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey;
    // Inside a message the keys are those of what has the focus: code scrolls with them.
    if (
      row === null ||
      row !== event.target ||
      listElement === undefined ||
      !isPlain ||
      !isRowKey(event.key)
    ) {
      return;
    }
    event.preventDefault();
    goToRow(listElement, row, event.key);
  }

  /** Shows a long message whole, or only its start with its button where it was. */
  async function toggleMessage(seq: number, button: HTMLElement): Promise<void> {
    const isWhole = expanded.has(seq);
    const before = button.getBoundingClientRect().top;
    const next = new Set(expanded);
    if (isWhole) {
      next.delete(seq);
    } else {
      next.add(seq);
    }
    expanded = next;
    await tick();
    if (listElement === undefined) {
      return;
    }
    if (isWhole) {
      listElement.scrollTop += button.getBoundingClientRect().top - before;
    }
    noteWhereListIs(listElement);
  }

  /** What follows from another size of the list, or of what is in it. */
  function handleListResize(): void {
    settle();
    const width = inputElement?.offsetWidth ?? 0;
    if (width !== fittedWidth) {
      fittedWidth = width;
      fitInputHeight();
    }
  }

  /**
   * Grows the composer with its text, up to the height its style allows. The messages
   * give it the room, so where the user is in them is noted before and put back after.
   */
  function fitInputHeight(): void {
    if (inputElement === undefined || measureElement === undefined) {
      return;
    }
    // Measured on the copy: the field itself would give and take room in between, and the
    // messages would be scrolled by that. The frame is part of the height but not of `scrollHeight`.
    const frame = measureElement.offsetHeight - measureElement.clientHeight;
    const height = `${measureElement.scrollHeight + frame}px`;
    if (inputElement.style.height !== height) {
      noteScroll();
      inputElement.style.height = height;
      settle();
    }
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
    void showActiveCandidate();
  }

  /** The list of names scrolls when it is long; the one Enter would take stays in view. */
  async function showActiveCandidate(): Promise<void> {
    await tick();
    mentionMenu?.querySelector('[data-selected="true"]')?.scrollIntoView({ block: 'nearest' });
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
        void showActiveCandidate();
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
        class="btn btn-ghost chat-drawer__show-windows"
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

  {#if halt !== null || room.roster.length > 0}
    <div class="chat-drawer__above">
      {#if halt !== null}
        <p class="chat-notice" role="status">
          <span class="chat-notice__text">{describeHaltReason(halt.reason)}</span>
        </p>
      {/if}
      {#if room.roster.length > 0}
        <ChatParticipants roster={room.roster} {windowStatuses} />
      {/if}
    </div>
  {/if}

  <div class="chat-drawer__list-frame">
    <!-- The arrow keys go from message to message; each message takes the focus. -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="chat-drawer__list"
      role="feed"
      aria-label={chat.messagesLabel}
      bind:this={listElement}
      use:watchSize={handleListResize}
      on:scroll={noteScroll}
      on:focusin={handleListFocusIn}
      on:focusout={handleListFocusOut}
      on:keydown={handleListKeydown}
    >
      <div use:watchSize={handleListResize}>
        {#if room.messages.length === 0}
          <p class="chat-drawer__empty">{chat.emptyMessages}</p>
        {/if}
        {#if room.skipsEarlier}
          <p class="chat-drawer__empty">{chat.earlierLeftOut}</p>
        {/if}
        <ChatMessageList
          chunks={rowChunks}
          {tabStop}
          {expanded}
          onToggle={(seq: number, button: HTMLElement) => void toggleMessage(seq, button)}
        />
      </div>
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
        <div class="mention-menu" bind:this={mentionMenu} aria-label={chat.rosterLabel}>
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
    <div class="composer__field">
      <textarea
        id={INPUT_ID}
        class="chat-input"
        data-focus-home
        {...{ [ENTER_ACTS_ATTRIBUTE]: '' }}
        rows="3"
        bind:this={inputElement}
        bind:value={draft}
        placeholder={chat.inputPlaceholder}
        spellcheck="false"
        on:input={syncMention}
        on:click={syncMention}
        on:keyup={syncMention}
        on:keydown={handleInputKeydown}></textarea>
      <textarea
        class="chat-input chat-input--measure"
        rows="3"
        bind:this={measureElement}
        value={draft}
        readonly
        tabindex="-1"
        aria-hidden="true"
        spellcheck="false"></textarea>
    </div>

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
    container-type: inline-size;
    border-left: var(--line-width) solid var(--line);
    background-color: var(--bg-canvas);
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
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .chat-drawer__head {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-2);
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
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .chat-drawer__head-actions {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-1);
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
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
  }

  .chat-drawer__head-actions :global(.chat-drawer__icon:focus-visible) {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .room-switch {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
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
    background-color: var(--bg-control-strong);
  }

  .room-switch:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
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
    width: var(--dot-size);
    height: var(--dot-size);
    border: var(--line-width) solid var(--lamp-weak-line);
    border-radius: var(--radius-full);
    background-color: var(--lamp);
  }

  /* Rooms have no upper count, so a long list scrolls inside the menu instead of leaving the window. */
  .room-switch__list {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    max-width: var(--menu-list-max-size);
    max-height: min(60vh, var(--menu-list-max-size));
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
    padding: 0 var(--space-2) 0;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .chat-notice {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    margin: var(--space-2) var(--space-2) 0;
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-sm);
    background-color: var(--bg-control);
    color: var(--fg-default);
    font-size: var(--text-xs);
  }

  .chat-drawer > .chat-notice {
    flex: 0 1000 auto;
    min-height: calc(2 * var(--row-height));
    overflow-y: auto;
  }

  .chat-notice__text {
    flex: 1 1 auto;
    min-width: 0;
  }

  /* What there is above and below the messages gives way to them when the drawer is low. */
  .chat-drawer__above {
    flex: 0 1000 auto;
    min-height: var(--row-height);
    overflow-y: auto;
  }

  .chat-drawer__list-frame {
    position: relative;
    /* Six lines and the room around them, before anything else gets more. */
    flex: 1 1 calc(6 * var(--leading-long) * var(--text-sm) + 2 * var(--space-2));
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
    padding: var(--space-2) var(--space-1);
    scroll-padding-block: var(--space-2);
    /* `settle` keeps the place in every web view; the browser's own way would do it twice. */
    overflow-anchor: none;
  }

  .chat-drawer__empty {
    margin: 0;
    padding: 0 var(--space-2);
    color: var(--fg-muted);
  }

  .new-messages {
    position: absolute;
    left: 50%;
    bottom: var(--space-2);
    translate: -50% 0;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-3);
    border: none;
    border-radius: var(--radius-full);
    background-color: var(--accent);
    color: var(--on-accent);
    box-shadow: var(--shadow-overlay);
    font: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    cursor: pointer;
  }

  .new-messages:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .composer {
    flex: 0 0 auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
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
    margin-bottom: calc(-1 * var(--space-2));
  }

  .composer__field {
    position: relative;
    display: flex;
    flex-direction: column;
  }

  /* Three lines at first and eight at most, fewer in a low application; past that it scrolls. */
  .chat-input {
    width: 100%;
    max-height: min(40vh, calc(8 * 1lh + 2 * var(--space-1) + 2 * var(--line-width)));
    resize: none;
    overflow-y: auto;
    padding: var(--space-1) var(--space-2);
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-md);
    background-color: var(--bg-canvas);
    color: var(--fg-default);
    font-family: inherit;
    font-size: var(--text-sm);
    line-height: var(--leading);
  }

  /* It never scrolls: a scroll bar would take width from its text. */
  .chat-input--measure {
    position: absolute;
    inset-block-start: 0;
    inset-inline-start: 0;
    visibility: hidden;
    overflow-y: hidden;
  }

  .chat-input::placeholder {
    color: var(--fg-muted);
  }

  .chat-input:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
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
    color: var(--fg-muted);
    font-size: var(--text-xs);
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
    padding: 0 var(--space-2);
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
    background-color: var(--bg-canvas);
    box-shadow: var(--shadow-overlay);
  }

  .mention-menu__list {
    list-style: none;
    margin: 0;
    padding: var(--space-1);
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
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
    background-color: var(--bg-control-strong);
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
