<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { get, writable } from 'svelte/store';

  import { commandFailureLine, commandFailureOf } from '../command-failure-model';
  import { describeBoundaryNotice, type BoundaryOperation } from '../notices/boundary-notice';
  import {
    detectionChoices,
    type OpenWindowSubmission,
    type ProfileOption,
  } from '../components/add-window-dialog-types';
  import AddWindowDialog from '../components/AddWindowDialog.svelte';
  import AlertStrip from '../components/AlertStrip.svelte';
  import AppRail from '../components/AppRail.svelte';
  import ApprovalDialog from '../components/ApprovalDialog.svelte';
  import BoardPage from '../components/BoardPage.svelte';
  import ChatDrawer from '../components/ChatDrawer.svelte';
  import CommandPicker from '../components/CommandPicker.svelte';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import NoticeAnnouncer from '../components/NoticeAnnouncer.svelte';
  import NoticeCenter from '../components/NoticeCenter.svelte';
  import NoticeLane from '../components/NoticeLane.svelte';
  import RenameDialog from '../components/RenameDialog.svelte';
  import RestoreDialog from '../components/RestoreDialog.svelte';
  import SettingsPage from '../components/SettingsPage.svelte';
  import Tooltip from '../components/Tooltip.svelte';
  import type { OutsideDismissReason } from '../components/dismiss-on-outside';
  import type { Rect } from '../components/menu-position';
  import { domFocusTree, focusRootOf, installFocusKeeper } from '../components/focus-keeper';
  import { focusAsLastInput } from '../components/input-modality';
  import { modalPlaceOf } from '../components/modal-place';
  import { bodyEscapePanel } from '../components/panel-focus';
  import { pointerDrag, type PointerDragOptions } from '../components/pointer-drag';
  import { installUnavailableGuard } from '../components/unavailable-guard';
  import {
    anyNeedsUser,
    applyChatChangedToRooms,
    applyChatHistoryCleared,
    applyRoomsList,
    chatReloadAfterSeq,
    chatRoomGeneration,
    emptyChatRoom,
    foldChatPage,
    roomAfterRemoval,
    roomDisplayName,
    type ChatHistory,
    type ChatRoomState,
    type NamedChatRoom,
  } from '../chat/chat-store';
  import { describeRoomRemovalFailure, readRefusedForRemovedRoom } from '../chat/room-actions';
  import { serializeRefresh } from '../chat/refresh-serializer';
  import { daemonProblemNotices } from '../notices/daemon-health';
  import {
    appendEvent,
    daemonReconnectedEvent,
    dismissEvent,
    failureEvent,
    windowExitEvent,
    type EventLog,
    type FailureEventKey,
    type NewEvent,
  } from '../notices/event-log';
  import { laneCapacity, type LaneCapacity, type LaneMetrics } from '../notices/lane-capacity';
  import {
    emptyNeedsYouToastState,
    stepNeedsYouToasts,
    type NeedsYouToastState,
  } from '../notices/needs-you-toasts';
  import {
    dismissLaneNotice,
    emptyLaneState,
    emptyNoticeMemory,
    noticeFeed,
    type LaneItem,
    type Notice,
    type NoticeFeedInput,
    type NoticeFeedOutput,
  } from '../notices/notice-feed';
  import {
    applyClientConfigFailure,
    applyCompatibilityUpdate,
    applyRecoveryUpdate,
    buildNotices,
    desktopNoticesBlockedSentence,
    dismissNotice,
    profilesNeedingNativeProgram,
    recordApprovalExpiredUnseen,
    reopenOffer,
    type DaemonRecoveryUpdate,
    type DesktopNoticeAvailability,
    type NoticeAction,
    type NoticeSourceState,
    type NoticeText,
  } from '../notices/notice-model';
  import type { DropSignal } from '../ipc/folder-drop-model';
  import { writeClipboardText } from '../ipc/clipboard';
  import { pickFolder, subscribeFolderDrop } from '../ipc/folder-picker';
  import { startFramePull, type FramePull } from '../ipc/frame-pull';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { ThemeOption } from '../theme/window-theme-options';
  import {
    type ApprovalRequest,
    type ChatChanged,
    type ChatHistoryCleared,
    type ChatPosted,
    type ChatRoomInfo,
    type DaemonConnectedPayload,
    type DesktopNoticeTarget,
    type RestoreEntry,
    type WindowStatus,
  } from '../ipc/session-boundary';
  import {
    invokeNextFrames,
    subscribeChatChanged,
    subscribeChatHistoryCleared,
    subscribeChatParticipantsChanged,
    subscribeSession,
    subscribeWindowList,
    invokeBroadcastChat,
    invokeClearChatRoom,
    invokeDeleteChatRoom,
    invokeGetApprovalSettings,
    invokeListChatRooms,
    invokeListRestoreCandidates,
    invokeOpenWindow,
    invokeCloseWindow,
    invokeDecideApproval,
    invokeGetRecoveryStatus,
    invokeGetDaemonCompatibility,
    invokeGetDaemonConnection,
    invokeGetDaemonHealth,
    invokeSyncApprovals,
    invokeInterruptWindow,
    invokeListDetections,
    invokeListProfiles,
    invokeListWindows,
    invokeKeymapFilePath,
    invokeThemesFilePath,
    invokeLoadKeymap,
    invokeSaveKeymap,
    invokeLoadThemes,
    invokeSetDefaultPalettes,
    invokeReadChat,
    invokeReconnectDaemon,
    invokeRenameWindow,
    invokeSendChat,
    invokeSetAutoApprove,
    invokeSetAttentionSummary,
    invokeSetPlanApprovalRequired,
    invokeGetDesktopNoticeAvailability,
    invokeGetGuiPresence,
    invokeShowDesktopNotice,
    invokeTakePendingDesktopNotice,
    invokeSetProfileEnabled,
    invokeUpdateWindowLayout,
    type ApprovalSettingsInfo,
    type OpenWindowResult,
    type WindowInfo,
  } from '../ipc/session-client';
  import type {
    PlanChanged,
    PlanInfo,
    PlanSummary,
    PlanTaskInfo,
    ReviewMark,
    RoleEntry,
    RoleInfo,
    TaskAssignment,
    TicketRef,
  } from '../ipc/plan-boundary';
  import {
    invokeApprovePlan,
    invokeClearTaskAssignment,
    invokeDeletePlan,
    invokeGetPlan,
    invokeListPlans,
    invokeListRoles,
    invokeMarkPlanSeen,
    invokeSaveRoles,
    invokeSetPlanOwner,
    invokeSetTaskAssignment,
    subscribePlanChanged,
  } from '../ipc/plan-client';
  import type { Ticket, TicketChanged, TicketList, TicketWorkspace } from '../ipc/ticket-boundary';
  import {
    invokeGetTicket,
    invokeListTicketWorkspaces,
    invokeListTickets,
    subscribeTicketChanged,
  } from '../ipc/ticket-client';
  import {
    type LaunchOptionAlias,
    type ModelChoicesPayload,
    type ShippedModelProfiles,
  } from '../ipc/model-boundary';
  import {
    invokeListModelChoices,
    invokeSaveModelAliases,
    listenModelChoices,
  } from '../ipc/model-client';
  import { type ProfileDetail } from '../ipc/profile-detail-boundary';
  import { invokeGetProfileDetail, invokeSetProfileCommand } from '../ipc/profile-detail-client';
  import { shippedAliasesOf } from '../profile/model-aliases-model';
  import {
    platformName,
    type ProfileDetailActions,
    type ProfileDetailsState,
  } from '../settings/profile-detail-model';
  import {
    beginProfileSave,
    endProfileSave,
    isProfileSaving,
    noProfileSaves,
    profileRowScope,
    type ProfileSaves,
    type ProfileSwitchTarget,
  } from '../settings/profile-settings-model';
  import type {
    McpRegistrationAction,
    McpRegistrationResultPayload,
    McpRegistrationsListed,
    McpRegistrationStatusInfo,
    McpRegistrationStatusPayload,
  } from '../ipc/mcp-registration-boundary';
  import {
    invokeListMcpRegistrations,
    invokeRunMcpRegistration,
    listenMcpRegistrationResult,
    listenMcpRegistrationStatus,
  } from '../ipc/mcp-registration-client';
  import { hostKeyboardPlatform } from '../keymap/keyboard-platform';
  import { createKeymapStore } from '../keymap/keymap-store';
  import type { KeymapLoadStatus } from '../settings/keyboard-settings-model';
  import {
    createShortcutDispatcher,
    ENTER_ACTS_ATTRIBUTE,
    INERT_TARGET_FACTS,
    type TargetFacts,
  } from '../keymap/shortcut-dispatcher';
  import {
    actionAvailability,
    arrangeAvailability,
    type ActionVerdict,
  } from '../keymap/action-availability';
  import type { ActionId } from '../keymap/key-binding';
  import {
    availabilityContext,
    createShortcutRunner,
    type PickerMode,
    type ShortcutRunnerDeps,
  } from '../keymap/shortcut-runner';
  import { cascadeRect, type Size } from '../layout/float-layout';
  import { SIDEBAR_WIDTH } from '../layout/sidebar-width';
  import { clampStoredWidth, createStoredWidth } from '../layout/stored-width';
  import { CHAT_DRAWER_WIDTH } from '../chat/chat-drawer-width';
  import { initialLaunchChoice, profileChoiceAfterReload } from '../profile/launch-profile-choices';
  import { offeredProfiles } from '../profile/offered-profiles';
  import {
    createBrowserProfileMemoryDeps,
    createProfileMemory,
    withRememberedOption,
  } from '../profile/profile-store';
  import {
    acceptsChoicesPush,
    CHOICES_FETCH_TIMEOUT_MS,
    choicesFailureLine,
    isChoicesFetchOverdue,
    nextChoicesRequestId,
    type ModelChoicesEntry,
  } from '../profile/model-aliases-model';
  import * as approvalQueue from '../session/approval-queue';
  import { appHidden } from '../session/app-visibility';
  import { fitAppMinSize } from '../session/app-min-size';
  import { isApprovalDialogAllowed } from '../session/modal-state';
  import { approvalFactsOf } from '../session/approval-target';
  import type { WithdrawReason } from '../session/approval-types';
  import {
    PLAN_LIST_SCOPE,
    plansAttention,
    planReloadFor,
    planRowScope,
    planScope,
    selectionAfterPlanReadFailure,
    reviewMarksOf,
    shouldMarkPlanSeen,
    withRetainedMarks,
    type EditorFields,
    type PlanReload,
  } from '../plans/plan-board-model';
  import { createRequestLanes } from '../plans/plan-request-lane';
  import {
    discardPlanDraft,
    emptyPlanDrafts,
    planDraftsOf,
    plansToSettle,
    plansWithUnapplied,
    prunePlanDrafts,
    putPlanDraft,
    settlePlanDraft,
    settleReadPlan,
    type PlanDrafts,
  } from '../plans/plan-drafts';
  import {
    buildTicketBoard,
    planBoardBecameVisible,
    ticketCardScope,
    ticketColumnQueries,
    ticketFlowScope,
    ticketReloadFor,
    type PlansTab,
    type TicketBoard,
  } from '../tickets/ticket-board-model';
  import {
    acceptsFlowRead,
    flowReloadFor,
    ownerTicketChip,
    planReadOutcome,
    type FlowEvent,
    type FlowGeneration,
    type FlowPlanRead,
    type WindowTicketChip,
  } from '../tickets/ticket-flow-model';
  import {
    approvalSettingsNotice,
    approvalSwitchBlock,
    approvalUpdateFailure,
    isApprovalSettingsReadOnly,
    PLAN_REVIEW_GATE_ID,
  } from '../settings/approval-settings-model';
  import { integrationRunName, integrationsNotice } from '../settings/integration-settings-model';
  import {
    FIRST_SETTINGS_SECTION,
    settingsSectionScope,
    type SettingsSection,
  } from '../settings/settings-sections';
  import { keyedRows } from '../settings/keyed-rows';
  import { roleDraftRows } from '../plans/roles-editor-model';
  import {
    argumentsDraftKey,
    discardDraft,
    draftValue,
    emptySettingsDrafts,
    modelAliasesDraftKey,
    pruneDrafts,
    putDraft,
    rolesDraftKey,
    settleDraft,
    unsavedSummary,
    type DraftKey,
    type SettingsDrafts,
  } from '../settings/settings-drafts';
  import { startLayoutSync } from '../session/layout-sync';
  import { confirmCopy, type ConfirmSubject } from '../session/confirm-target';
  import { pairPanes, type Pane } from '../session/pane-plan';
  import { openFolderCards } from '../session/open-folders';
  import { createAttentionNavigation } from '../session/attention-navigation';
  import { currentWindowFor, type Page, type WorkMode } from '../session/current-window';
  import {
    diffAppearedWindows,
    diffGoneWindows,
    firstWindowAtStartup,
    initialShellState,
    readWorkMode,
    reduceShell,
    windowsViewOf,
    workViewOf,
    writeWorkMode,
    type OrderedWindow,
    type ShellEvent,
    type ShellState,
    type ShellStep,
    type Surface,
  } from '../session/shell-state';
  import { createGuardedLocalStorage } from '../storage/guarded-storage';
  import {
    DESKTOP_CATEGORIES,
    NOTIFICATION_PREFERENCES_KEY,
    readPreferences,
    withPreference,
    writePreferences,
    type NotificationPreferences,
    type PreferenceColumn,
    type PreferenceRow,
  } from '../notices/notification-preferences';
  import {
    desktopNoticeForPermission,
    desktopNoticesForArrivals,
    type DesktopNoticeRequest,
  } from '../notices/desktop-notices';
  import { createRoomActions } from '../session/room-actions';
  import {
    createPendingFocus,
    findFocusPlace,
    isInputTarget,
    resolveFocusRequest,
    resolveViewContinuation,
    sidebarToggleMove,
    windowActivationMove,
    windowGoneFocusRequest,
    type FocusFacts,
    type FocusNow,
    type FocusPlace,
    type FocusRequest,
    type FocusSurface,
    type ModalOrigin,
    type PanelOrigin,
    type PanelReturn,
    type ResolvedFocusMove,
    type ViewContinuationRequest,
  } from '../session/focus-moves';
  import { provideModalFocusPort, type ModalFocusToken } from '../session/modal-focus-port';
  import { revealWindow, type RevealDeps } from '../session/room-navigation';
  import {
    applyLayoutSteps,
    applySelectionOverrides,
    defaultSelection,
    planLayoutApplication,
    layoutTargetsForOpened,
    layoutStepsForSnapshot,
    restoreNoticeForFailures,
    restoreSelected,
    type LayoutApplicationTarget,
    type LayoutTarget,
    type RestoreLaunch,
  } from '../session/restore-model';
  import { SessionController } from '../session/session-controller';
  import { createCollapsedRooms } from '../sidebar/collapsed-rooms';
  import {
    nextNeedsYouView,
    visibleWindowOrder,
    type NeedsYouView,
  } from '../sidebar/needs-you-view';
  import {
    groupByRoom,
    roomIdsOf,
    roomNameOf,
    windowIdsOfRoom,
    windowsInDisplayOrder,
    type RoomGroup,
  } from '../sidebar/room-groups';
  import {
    createWindowActions,
    type ConfirmPort,
    type WindowActions,
  } from '../session/window-actions';
  import { syncWindows } from '../session/window-sync';
  import {
    attentionCount,
    beginAttentionSend,
    emptyArrivalMemory,
    emptyAttentionSendState,
    needsYou,
    noteAttentionArrival,
    observeNeedsYouArrivals,
    settleAttentionSend,
    summarizeWindowStatuses,
  } from '../status-tone';
  import { createWindowSessionStore } from '../stores/session-store';
  import {
    applyListedWindow,
    applyStatusPush,
    createWindowRegistry,
    type WindowEntry,
    type WindowRegistryState,
  } from '../stores/window-registry';
  import { bindPalette } from '../theme/theme-apply';
  import { startDefaultPaletteSync } from '../theme/default-palettes';
  import { isBuiltInSelection, type AppThemeSelection } from '../theme/theme-resolve';
  import { createBrowserThemeDeps, createThemeStore } from '../theme/theme-store';
  import {
    chat,
    dialogs,
    forms,
    errors,
    banners,
    nav,
    themes,
    describeDetectionWarning,
    describeDiscardedKeymapEntries,
    describeEventTime,
    describeOperationFailure,
    describeThemeName,
    foldedFailureReason,
    plans as plansText,
    settings,
  } from '../ui-messages';
  import { shouldDropRememberedCwd } from '../window-open-failure-model';
  import Navigator from './Navigator.svelte';
  import WorkArea from './WorkArea.svelte';

  // Add-window dialog state. The detection definition the dialog shows is
  // held here because the option list is derived from it (below). The working
  // directory is held here too: `Browse…` and folder drops reach Tauri, and
  // that side of the boundary is the shell's, not the dialog's.
  let isAddDialogOpen = false;
  let detectionInput = '';
  let cwdInput = '';
  // The launch profile the dialog shows; `''` is the Custom form.
  let profileInput = '';
  // The `model` / `effort` launch options the dialog shows, held here for
  // the same reason `cwdInput` is: the dialog reports changes back rather
  // than owning the value itself.
  let modelInput = '';
  let effortInput = '';
  // Each opening of the dialog gets its own number, so a profile reload
  // started from one opening is never applied to a later one.
  let addDialogOpening = 0;
  // Whether the user changed a value the dialog sends, or started a
  // submission, in this opening: a late profile reload must not overwrite either.
  let addDialogTouched = false;
  let addDialogSubmitted = false;
  let addWindowDialog: { followReplacedChoice: (previous: string) => Promise<void> } | undefined;

  // Folder drag-drop. The subscription only exists while the dialog is open;
  // the pending flag keeps a second one from being opened while the
  // first is still coming up.
  let isDropTarget = false;
  let unlistenFolderDrop: (() => void) | null = null;
  let isFolderDropPending = false;

  // Detection definition names the daemon offers, as of the last successful
  // enumeration. A failed enumeration leaves the previous list in place,
  // so the dropdown never empties out because one look failed.
  let detectionNames: string[] = [];

  // Why the detection definitions could not be enumerated. This one arises
  // while the dialog is open, so the dialog displays it.
  let detectionListWarning: UiText | null = null;

  // The launch profiles the daemon offers, as of the last successful
  // enumeration, and why the last one failed. Their own pair of variables:
  // a profile-list failure must not overwrite the detection-list warning,
  // which is about a different list and a different field.
  let profileOptions: ProfileOption[] = [];
  let profileListWarning: UiText | null = null;

  // What was launched from the dialog last time at this terminal, which is
  // what it opens on.
  const profileMemory = createProfileMemory(createBrowserProfileMemoryDeps());

  // Rename dialog state
  let renameDialog: { isOpen: boolean; entry: WindowEntry | null } = {
    isOpen: false,
    entry: null,
  };

  // The mode the picker opened in, or null while it is closed.
  let pickerMode: PickerMode | null = null;
  // From closing the picker on a chosen row until that row starts to run; the
  // permission dialog waits through it so it cannot flash up in between.
  let isPickerRunPending = false;
  // Spelled out: the linter reads a component instance as `any`.
  let commandPicker: { showMode: (mode: PickerMode) => void } | undefined;

  // Restore flow.
  let restoreCandidates: RestoreEntry[] = [];
  let restoreTakenAtEpochS: number | null = null;
  let isRestoreDialogOpen = false;
  let restoreSelection: Set<number> = new Set();
  // Checkboxes the user toggled by hand (position -> checked); never rendered
  // directly, so there is no clearing path -- it lives for the process lifetime.
  const restoreSelectionOverrides = new Map<number, boolean>();
  // What the app says about its own state. Holds what the shell learns itself; what is
  // derived from other state is filled in by `sourceState`.
  let noticeState: NoticeSourceState = {
    daemonSpawnNotice: null,
    detectionWarning: null,
    keymapNotice: null,
    boundaryNotice: null,
    hasThemeLoadFailure: false,
    isThemeLoadFailureDismissed: false,
    themeIssueCount: 0,
    isThemeIssuesDismissed: false,
    approvalExpiredUnseen: null,
    approverRegistrationRefused: false,
    daemonRecovery: 'idle',
    daemonRecoveryRev: 0,
    clientConfigFailure: null,
    isDaemonIncompatible: false,
    daemonCompatibilityRev: 0,
    startupEnvFailure: null,
    profilesNeedingNativeProgram: [],
    isProfileUnavailableDismissed: false,
    daemonHealthNotices: [],
    lastSession: null,
    isReopenOfferDismissed: false,
    hasOpenWindows: false,
    desktopNoticeAvailability: 'unknown',
    desktopNoticePreferences: readPreferences(null).desktop,
    isDesktopNoticesBlockedDismissed: false,
    guiPresence: null,
    isGuiPresenceMissingDismissed: false,
  };

  // Things that happened, kept until the user dismisses them; `noticeMemory` numbers them.
  let eventLog: EventLog = [];
  let noticeMemory = emptyNoticeMemory();
  // What the lane holds between runs of the feed, handed back as it returned it.
  let laneState = emptyLaneState();
  // The windows calling the user, stepped on each observed arrival and whenever the view or list moves.
  let needsYouToasts: NeedsYouToastState = emptyNeedsYouToastState();
  // The newest notice the user has seen in the Notifications list.
  let seenThrough = -1;
  // Counted where the modal focus port hears a dialog open and close; a reactive value so the
  // cards held behind a modal come up as soon as the last one closes.
  let openModalCount = 0;
  // Lane card timers stand still while the app is not in front.
  let appFocused = document.hasFocus();
  $: timersRunning = !$appHidden && appFocused;
  let laneElement: HTMLElement | undefined;
  // How many cards the lane fits, `null` until it has been measured.
  let laneFit: LaneCapacity | null = null;
  let stopLaneTracking: (() => void) | null = null;

  let isNoticeCenterOpen = false;
  let noticeCenterAnchor: Rect | null = null;
  // Fixed for one opening, so what came after the last opening stays marked new while it is open.
  let noticeCenterNewerThan = Number.POSITIVE_INFINITY;
  // The notice an opening from a lane card starts on; `null` for the list's own first focus.
  let noticeCenterInitialSeq: number | null = null;
  let notificationsButton: HTMLButtonElement | undefined;
  function holdNotificationsButton(element: HTMLButtonElement | undefined): void {
    notificationsButton = element;
  }

  const keyboardPlatform = hostKeyboardPlatform();
  const keymapStore = createKeymapStore({
    platform: keyboardPlatform,
    save: invokeSaveKeymap,
  });
  // How the keymap load ended; the Keyboard section refuses to edit a file that was not read.
  let keymapLoadStatus: KeymapLoadStatus = { kind: 'not-loaded' };
  // The keymap.toml path this instance reads, `null` until known or when it has none.
  let keymapFilePath: string | null = null;

  // Measured size of the float area; every layout calculation is fed from it
  let area: Size = { width: 0, height: 0 };

  // The work area element tiling measures; `area` tracks the float area inside it.
  let mainContentElement: HTMLElement | undefined;

  // How this machine shows the application, not part of the restored session,
  // so the range, the rounding and the persistence all live in ./layout/stored-width.
  const sidebarWidthStorage = createStoredWidth(SIDEBAR_WIDTH);
  let sidebarWidth = sidebarWidthStorage.load();
  // The drag carries the width it started from.
  const sidebarDrag: PointerDragOptions<number> = {
    start: () => sidebarWidth,
    move: (startWidth, { dx }) => {
      sidebarWidth = clampStoredWidth(SIDEBAR_WIDTH, startWidth + dx);
    },
    end: () => {
      sidebarWidthStorage.save(sidebarWidth);
    },
  };

  // Keep a reference to unsubscribe from session events
  let unsubscribeSession: (() => void) | null = null;
  let framePull: FramePull | null = null;
  let unsubscribeWindowList: (() => void) | null = null;

  // Confirmation dialog state
  // `windowId` is the window the operation is about, null for a room, a broadcast or a plan.
  let confirmDialog: { isOpen: boolean; subject: ConfirmSubject; windowId: string | null } = {
    isOpen: false,
    subject: { operation: 'broadcast' },
    windowId: null,
  };
  let pendingConfirm: ((approved: boolean) => void) | null = null;

  // The chat rooms. `chatRooms` is the room list (`list_chat_rooms`,
  // re-read whenever the panel is open); `chatRoomStates` holds what each
  // room's page reads have merged in, keyed by room id, so switching rooms
  // does not discard what an earlier one held. `currentRoomId` is which room
  // the right-hand column shows, `''` until the user picks one.
  // `chatNeedsUser` is the aggregate badge, held apart from both maps
  // because it has to light up from a push while the panel is closed, which
  // is the one case where no page is read.
  type PanelId = 'chat' | 'board' | 'settings';
  const PANEL_IDS: readonly PanelId[] = ['chat', 'board', 'settings'];
  /** A page this shell draws in place of the windows; its focus root is the panel of the same name. */
  type DrawnPage = Extract<Page, PanelId>;
  const PANEL_SELECTORS: Readonly<Record<PanelId, string>> = {
    chat: '.chat-drawer',
    board: '.board-page',
    settings: '.settings-page',
  };
  // The panel that last held focus, dropped once focus moves elsewhere: the
  // Escape pressed after focus fell to the body belongs to it.
  let lastFocusedPanel: PanelId | null = null;
  // The open panels, most recently focused first. Focus leaving the panels
  // keeps the order, so closing the upper of two stacked panels finds the lower.
  let recentPanels: PanelId[] = [];
  // Where focus was, and which window was current, when each open panel opened.
  const panelOrigins = new Map<
    PanelId,
    { origin: PanelOrigin<PanelId, HTMLElement>; currentWindowId: string | null }
  >();

  let isChatOpen = false;
  let currentRoomId = '';
  let chatRooms: Map<string, ChatRoomInfo> = new Map();
  let chatRoomStates: Map<string, ChatRoomState> = new Map();
  // Each room's generation; a page read under an older one predates a clear.
  let chatRoomGenerations: Map<string, number> = new Map();
  let chatNeedsUser = false;
  let unsubscribeChatChanged: (() => void) | null = null;
  let unsubscribeChatParticipantsChanged: (() => void) | null = null;
  let unsubscribeChatHistoryCleared: (() => void) | null = null;

  // The plan ledger, shown by the Board page. Liveness and the owner
  // candidates are derived by the page from the window registry, so nothing
  // here is read again when only the window list moves.
  // The tab the Board page shows: the last one viewed while the app runs, Tickets at first.
  let plansTab: PlansTab = 'tickets';
  // Marks the user was shown this time the page is open; the daemon clears
  // them as soon as the plan is seen, so they are kept here until it closes.
  let retainedMarks: Readonly<Record<string, ReviewMark>> = {};
  // What the board shows: the daemon's plan with the retained marks laid over
  // it, so no writer of `plan` has to remember them.
  $: displayedPlan = plan === null ? null : withRetainedMarks(plan, retainedMarks);
  let planList: PlanSummary[] = [];
  let selectedPlanId: string | null = null;
  let plan: PlanInfo | null = null;
  // Unapplied assignment edits, keyed by plan and held here so that neither closing the
  // page nor switching plans loses them or opens the approval gate they hold shut.
  let planDrafts: PlanDrafts = emptyPlanDrafts();
  // Every request whose answer reaches `takePlan` goes through here, one at a
  // time per plan, so an older answer never lands over a newer one.
  const planRequests = createRequestLanes(invokeGetPlan);
  $: unappliedPlanIds = plansWithUnapplied(planDrafts);
  $: shownPlanDrafts =
    displayedPlan === null ? {} : planDraftsOf(planDrafts, displayedPlan.plan_id);
  // Why naming the shown plan's owner failed, `null` while it did not.
  let ownerAssignmentFailure: UiText | null = null;
  let roles: RoleInfo[] = [];
  // Kept as read so a save does not clear the table's default role.
  let defaultRole: string | null = null;
  let unsubscribePlanChanged: (() => void) | null = null;

  // The Tickets tab: read only, so all it keeps is what was last read for
  // the workspace and milestone chosen, and the ticket whose flow is open.
  let ticketWorkspaces: TicketWorkspace[] = [];
  let ticketWorkspaceId: number | null = null;
  let ticketMilestone: string | null = null;
  let ticketOverview: TicketList | null = null;
  let ticketBoard: TicketBoard | null = null;
  // The open flow and the generation it was opened at; a read made for an
  // earlier one is refused (`acceptsFlowRead`).
  let openFlow: FlowGeneration | null = null;
  let openTicket: Ticket | null = null;
  // Set while `refreshOpenFlow` reads the ticket again over the one still drawn;
  // any read of the ticket the open flow accepts ends it.
  let flowTicketReading = false;
  let flowPlans: ReadonlyMap<string, FlowPlanRead> = new Map();
  // Advanced each time a flow closes, by any event, the page closing included,
  // and each time the open flow is read again from scratch.
  let flowGeneration = 0;
  let openFlowRef: TicketRef | null;
  $: openFlowRef =
    openFlow === null ? null : { workspace_id: openFlow.workspaceId, number: openFlow.number };
  let unsubscribeTicketChanged: (() => void) | null = null;

  // Any page covers the windows, so they stop drawing and take no input under it.
  $: isPageShown = $shell.surface !== 'windows';
  $: isBoardOpen = $shell.surface === 'board';
  // The Settings page: whether the work area shows it is the shell's `surface`;
  // the section it shows is the last one viewed while the app runs.
  $: isSettingsOpen = $shell.surface === 'settings';
  let settingsSection: SettingsSection = FIRST_SETTINGS_SECTION;
  // Unsaved edits of the role table, the arguments and the Model aliases. They
  // live here rather than in the page, so no way of closing it loses them; they
  // end with a save, a Discard or the thing leaving, and go when the app quits.
  let settingsDrafts: SettingsDrafts = emptySettingsDrafts();
  $: hasUnsavedSettings = unsavedSummary(settingsDrafts).any;
  let isSavingRoles = false;
  let themesFilePath: string | null = null;
  const notificationPreferencesStorage = createGuardedLocalStorage(NOTIFICATION_PREFERENCES_KEY);
  let notificationPreferences = readPreferences(notificationPreferencesStorage.read());

  function handleSetNotificationPreference<C extends PreferenceColumn>(
    column: C,
    row: PreferenceRow<C>,
    enabled: boolean
  ): void {
    notificationPreferences = withPreference(notificationPreferences, column, row, enabled);
    notificationPreferencesStorage.write(writePreferences(notificationPreferences));
  }

  // Read again whenever a switch of the Desktop column is turned on: the user
  // has just asked for notices the system may not show.
  let lastDesktopColumn = notificationPreferences.desktop;
  function noteDesktopColumn(column: NotificationPreferences['desktop']): void {
    const turnedOn = DESKTOP_CATEGORIES.some((row) => column[row] && !lastDesktopColumn[row]);
    lastDesktopColumn = column;
    if (turnedOn) {
      readDesktopNoticeAvailability();
    }
  }
  $: noteDesktopColumn(notificationPreferences.desktop);

  function applyDesktopNoticeAvailability(availability: DesktopNoticeAvailability): void {
    if (availability === noticeState.desktopNoticeAvailability) {
      return;
    }
    // A dismissal answers the reason it was shown for, not a later one.
    noticeState = {
      ...noticeState,
      desktopNoticeAvailability: availability,
      isDesktopNoticesBlockedDismissed: false,
    };
  }

  function readDesktopNoticeAvailability(): void {
    invokeGetDesktopNoticeAvailability().then(
      (payload) => {
        applyDesktopNoticeAvailability(payload.availability);
      },
      (error: unknown) => {
        console.error('failed to read whether the system shows desktop notices:', error);
      }
    );
  }

  function readGuiPresence(): void {
    invokeGetGuiPresence().then(
      (presence) => {
        noticeState = { ...noticeState, guiPresence: presence?.status ?? null };
      },
      (error: unknown) => {
        console.error("failed to read this GUI's instance presence:", error);
      }
    );
  }
  // The profiles whose switch is being saved, so one profile's save finishing
  // never shows another's as done.
  let profileSaves: ProfileSaves = noProfileSaves;
  // Why the last switch was refused, `null` while none was, or once a later
  // switch or closing the panel supersedes it.
  let profileUpdateFailure: UiText | null = null;
  // The profile whose details are open in the Profiles section, what was read
  // for it, and the state of a command save or reset for it.
  let openProfileDetailId: string | null = null;
  let profileDetail: ProfileDetail | null = null;
  let profileDetailFailure: UiText | null = null;
  // A command save belongs to the profile it was sent for, so another
  // profile's details opened meanwhile never show its state, and its finishing
  // never clears another profile's.
  let commandSaves: ProfileSaves = noProfileSaves;
  let profileCommandFailure: { id: string; line: UiText } | null = null;

  // The Permissions section: the daemon's current settings, read again each
  // time the page opens; the one operation it can start (an auto-approve or
  // plan-review switch) shares a save flag and a failure line with every
  // switch in the section, mirroring the Profiles section above.
  let approvalSettings: ApprovalSettingsInfo | null = null;
  let isApprovalSaving = false;
  let approvalSwitchFailure: UiText | null = null;

  // Each profile's Model aliases in the Settings page. They live here, not in
  // the page, so an answer still lands after the page closed and opened again.
  // The model lists are read once per profile while the page is shown and
  // forgotten when it closes; each request's id is recorded as the profile's
  // latest before the request is sent, so a push that overtakes the
  // acknowledgement is still taken and an older one is not.
  let shippedModels: ShippedModelProfiles = {};
  let modelChoices: ReadonlyMap<string, ModelChoicesEntry> = new Map();
  const latestChoicesRequestIds = new Map<string, number>();
  let modelAliasSaves: ProfileSaves = noProfileSaves;
  let lastChoicesRequestId = 0;
  // How soon an overdue check that found its timer early looks again.
  const OVERDUE_RECHECK_MS = 250;
  let unsubscribeModelChoices: (() => void) | null = null;

  // The Integrations section: the listed rows and each row's status, read again
  // whenever the section is shown and never polled. Each read's id is recorded
  // before it is sent, so a status push that overtakes the reply is still
  // taken and one from an earlier read is not. At most one operation runs at
  // a time; its result stays under its row until the panel closes.
  let integrationsListed: McpRegistrationsListed | null = null;
  let integrationStatuses: ReadonlyMap<string, McpRegistrationStatusInfo> = new Map();
  let integrationRunning: string | null = null;
  let integrationResults: ReadonlyMap<string, McpRegistrationResultPayload> = new Map();
  let integrationsFailure: UiText | null = null;
  let integrationsListRequestId: number | null = null;
  let integrationsRunRequestId: number | null = null;
  let lastIntegrationsRequestId = 0;
  let unsubscribeMcpRegistrationStatus: (() => void) | null = null;
  let unsubscribeMcpRegistrationResult: (() => void) | null = null;

  $: profileDetails = {
    openId: openProfileDetailId,
    detail: profileDetail,
    failure: profileDetailFailure,
    isSavingCommand:
      openProfileDetailId !== null && isProfileSaving(commandSaves, openProfileDetailId),
    commandFailure:
      profileCommandFailure !== null && profileCommandFailure.id === openProfileDetailId
        ? profileCommandFailure.line
        : null,
    platformName: platformName(keyboardPlatform),
  } satisfies ProfileDetailsState;
  $: isApprovalReadOnly = isApprovalSettingsReadOnly(approvalSettings);
  $: approvalNotice = approvalSettingsNotice(approvalSettings);
  $: integrationsNoticeLine = integrationsNotice(integrationsListed);

  // Approval queue: the requests the daemon asks this GUI to decide.
  // `approvalDisplayedId` is what the dialog is showing right now, which is
  // how a fresh opening -- and with it a fresh click guard -- is recognized.
  let approvals = approvalQueue.emptyQueue();
  let approvalOpenedAt = 0;
  let approvalDisplayedId: string | null = null;

  const registry = createWindowRegistry();

  // The work area's state: the current window is derived from it together with
  // the registry, never from the placement alone.
  const shell = writable<ShellState>(
    initialShellState(
      readWorkMode({ getItem: (key: string) => createGuardedLocalStorage(key).read() })
    )
  );

  /**
   * Runs one event through the shell reducer and carries out what it asks for.
   * Its effects move the keyboard only to a window the user chose; a vanished
   * window's return is `returnFocusAfterGone`. The work mode is saved only when a step changes it.
   */
  function dispatchShell(event: ShellEvent): ShellStep {
    const modeBefore = get(shell).workMode;
    const surfaceBefore = get(shell).surface;
    const step = reduceShell(get(shell), event);
    shell.set(step.state);
    if (step.state.surface !== surfaceBefore && isDrawnPage(surfaceBefore)) {
      pageClosed(surfaceBefore);
    }
    if (step.state.workMode !== modeBefore) {
      writeWorkMode(
        { setItem: (key: string, value: string) => createGuardedLocalStorage(key).write(value) },
        step.state.workMode
      );
    }
    for (const effect of step.effects) {
      switch (effect.type) {
        case 'bringToFront': {
          const entry = get(registry).windows.find((e) => e.windowId === effect.windowId);
          if (entry !== undefined) {
            actions.goTo(entry);
          }
          break;
        }
        case 'focusTerminal':
          focusTerminalOf(effect.windowId);
          break;
      }
    }
    return step;
  }

  function selectWindow(windowId: string): void {
    dispatchShell({ type: 'select', windowId });
  }

  /**
   * The view menu's choice; the reducer decides what switching asks for. Choosing is the
   * user's own act, so the keyboard follows to the window the new view shows.
   */
  function chooseWorkMode(mode: WorkMode): void {
    dispatchShell(
      mode === 'focus'
        ? { type: 'enterFocus', canvasCurrent: walkOriginNow() }
        : { type: 'enterCanvas' }
    );
    const shown = currentWindowNow();
    if (shown !== null) {
      focusTerminalOf(shown.windowId);
    }
  }

  function isFocusMode(): boolean {
    return get(shell).workMode === 'focus';
  }

  /** The current window as of now, for handlers that run outside the reactive graph. */
  function currentWindowNow(): WindowEntry | null {
    return currentWindowFor(workViewOf(get(shell)), get(registry).windows);
  }

  /** The window the windows show once they are back: the current one, or the one behind a page. */
  function walkOriginNow(): WindowEntry | null {
    return currentWindowFor(windowsViewOf(get(shell)), get(registry).windows);
  }

  /** Turns the work area back to the windows; only an act naming a window or the windows calls it. */
  function showWindows(): void {
    dispatchShell({ type: 'showWindows' });
  }

  // Sidebar room bundling: the collapsed set lives in this process
  // only, and the per-room operations share the same tile
  // measurement as the header's tile-all button (measureTileArea, below).
  const collapsedRooms = createCollapsedRooms();
  const roomActions = createRoomActions({
    registry,
    collapsed: { toggle: collapsedRooms.toggle },
    windowIdsOf: (roomId) => windowIdsOfRoom(get(registry).windows, roomId),
    measureArea: measureTileArea,
    workView: () => workViewOf(get(shell)),
  });

  // The one stop for presses on controls that cannot act; each keeps its focus and its reason.
  const removeUnavailableGuard = installUnavailableGuard(document);

  // Reports live layout changes back to the daemon: one
  // subscription for the whole application, mirroring `layout`
  // just below in wiring straight to the registry.
  const stopLayoutSync = startLayoutSync(registry, (windowId, layoutJson) => {
    void invokeUpdateWindowLayout(windowId, layoutJson).catch((error) => {
      console.error('failed to report window layout:', error);
    });
  });

  const themeStore = createThemeStore(createBrowserThemeDeps());

  // The application palette is written to the document root, so every rule
  // that reads a token gets it, and a float window can shadow it on its own
  // subtree.
  const unbindAppPalette = bindPalette(
    themeStore,
    (state) => state.appPalette,
    document.documentElement
  );

  // A store, not a plain map: a pane is rendered as soon as it is created, so
  // creating one has to reach the view.
  const panes = writable<Map<string, Pane>>(new Map());

  // Move and resize are written straight to the registry by `FloatWindow`;
  // this sink narrows what it can reach to those two mutators.
  const layout = {
    setWindowPosition: registry.setWindowPosition,
    setWindowSize: registry.setWindowSize,
  };

  $: themeLoadFailure = $themeStore.loadFailure;
  $: themeIssueCount = $themeStore.issues.length;
  // What every chooser but Settings offers: the profiles the user left
  // switched on. Settings needs the full list -- it is where a disabled one
  // is switched back on -- so it alone is handed the unfiltered profileOptions.
  $: offeredProfileOptions = offeredProfiles(profileOptions);
  $: detectionOptions = detectionChoices(detectionNames, detectionInput);
  $: openFolders = openFolderCards($registry.windows, $registry.tabOrder);
  $: sourceState = {
    ...noticeState,
    hasThemeLoadFailure: themeLoadFailure !== null,
    themeIssueCount,
    profilesNeedingNativeProgram: profilesNeedingNativeProgram(profileOptions),
    desktopNoticePreferences: notificationPreferences.desktop,
    lastSession:
      restoreCandidates.length > 0
        ? { count: restoreCandidates.length, savedAtEpochS: restoreTakenAtEpochS }
        : null,
    hasOpenWindows: $registry.windows.length > 0,
  } satisfies NoticeSourceState;
  $: noticeDrafts = buildNotices(sourceState);
  // The Desktop column says why its switches have no effect even after the bell's copy is dismissed.
  $: desktopNoticesBlockedReason = desktopNoticesBlockedSentence(
    noticeState.desktopNoticeAvailability,
    notificationPreferences.desktop
  );
  // With no window open the work area makes the offer, so the two never make it together.
  $: restoreOffer = reopenOffer(sourceState);
  let windowNames: ReadonlyMap<string, DisplayLine>;
  $: windowNames = new Map($registry.windows.map((entry) => [entry.windowId, entry.displayName]));
  // Ahead of the feed, so the measure taken on attaching reaches the same run of it.
  $: trackLane(laneElement);
  // The lane is an input so a closed or timed-out card runs the feed again; the
  // function writes them back, which a statement reading them could not do itself.
  $: feed = runNoticeFeed(
    noticeDrafts,
    eventLog,
    seenThrough,
    needsYouToasts,
    notificationPreferences,
    openModalCount,
    laneState,
    laneFit,
    windowNames,
    isNoticeCenterOpen
  );
  $: laneSecondLines = secondLinesOf(feed, $registry.windows);
  $: closeNoticeCenterBehindModal(openModalCount);
  // Recomputed on every registry change so the already-open hint (cwd + name
  // match) tracks which windows are actually open right now.
  $: restoreOpenWindows = $registry.windows.map((entry) => ({ cwd: entry.cwd, name: entry.name }));
  $: appThemeValue = fromAppThemeSelection($themeStore.selection);
  let appThemeOptions: readonly ThemeOption[];
  $: appThemeOptions = [
    { value: 'system', label: themes.systemOption },
    { value: 'light', label: describeThemeName('light') },
    { value: 'dark', label: describeThemeName('dark') },
    ...Object.keys($themeStore.userPalettes).map((name) => ({
      value: name,
      label: describeThemeName(name),
    })),
  ];

  $: currentRoomName = roomDisplayName(chatRooms.get(currentRoomId), currentRoomId);
  $: confirmWording =
    confirmDialog.subject.operation === 'broadcast'
      ? {
          ...confirmCopy(confirmDialog.subject),
          message: chat.broadcastConfirmRoomMessage(currentRoomName),
        }
      : confirmCopy(confirmDialog.subject);

  $: approvalRequest = approvalQueue.head(approvals);
  $: isApprovalDialogOpen =
    approvalRequest !== null &&
    isApprovalDialogAllowed({
      isAddDialogOpen,
      isConfirmDialogOpen: confirmDialog.isOpen,
      isRenameDialogOpen: renameDialog.isOpen,
      isRestoreDialogOpen,
      isPickerInUse: pickerMode !== null || isPickerRunPending,
    });
  $: isApprovalRequesterOpen = isRequesterWindowOpen(approvalRequest, $registry.windows);
  // Delegated to a function for the same reason as the folder-drop sync
  // above: the statement would otherwise read what it assigns.
  $: void syncApprovalDisplay(isApprovalDialogOpen, approvalRequest);

  $: workView = workViewOf($shell);
  // The window keyboard operations act on; derived so no second record of it can drift.
  $: current = currentWindowFor(workView, $registry.windows);
  // A call goes once its window is the one being looked at, so moving the view re-steps it.
  $: needsYouToasts = stepCallToasts(needsYouToasts, $registry.windows, current);

  // The single source the float-area render loop pairs from: an
  // entry only renders once its pane exists, so no flush can read a pane off
  // an entry that has none.
  $: renderedPanes = pairPanes($registry.windows, $panes);

  // Delegated to a function rather than written inline: a reactive statement
  // that assigns the subscription handle it also reads is an infinite
  // reactive loop as far as Svelte is concerned.
  $: void syncFolderDropSubscription(isAddDialogOpen);

  async function syncFolderDropSubscription(isDialogOpen: boolean): Promise<void> {
    if (!isDialogOpen) {
      isDropTarget = false;
      if (unlistenFolderDrop !== null) {
        unlistenFolderDrop();
        unlistenFolderDrop = null;
      }
      return;
    }
    if (unlistenFolderDrop !== null || isFolderDropPending) {
      return;
    }
    isFolderDropPending = true;
    try {
      const unlisten = await subscribeFolderDrop(handleFolderDrop);
      if (isAddDialogOpen) {
        unlistenFolderDrop = unlisten;
      } else {
        unlisten();
      }
    } catch (error) {
      // The webview refused the subscription. Dropping a folder does nothing
      // then, and `Browse…` is still the way to pick one.
      console.error('failed to subscribe to folder drop:', error);
    } finally {
      isFolderDropPending = false;
    }
  }

  function handleFolderDrop(signal: DropSignal): void {
    isDropTarget = signal?.kind === 'over';
    if (signal?.kind === 'drop') {
      cwdInput = signal.path;
      addDialogTouched = true;
    }
  }

  /**
   * The one confirmation port of the application: it opens the
   * dialog and answers the operation with what the user chose.
   */
  const confirmPort: ConfirmPort = (operation, entry) =>
    requestConfirmation({ operation, windowName: entry.displayName }, entry.windowId);

  function requestConfirmation(
    subject: ConfirmSubject,
    windowId: string | null = null
  ): Promise<boolean> {
    return new Promise<boolean>((resolve) => {
      // A request can only still be pending if its dialog is the one being
      // replaced here. Deny it instead of leaving its caller waiting forever.
      answerConfirm(false);
      pendingConfirm = resolve;
      confirmDialog = { isOpen: true, subject, windowId };
    });
  }

  function answerConfirm(approved: boolean): void {
    const resolve = pendingConfirm;
    pendingConfirm = null;
    resolve?.(approved);
  }

  function closeConfirm(approved: boolean): void {
    answerConfirm(approved);
    confirmDialog.isOpen = false;
  }

  /** Closes the Chat drawer; focus goes back if the drawer held it or focus fell to the body. */
  function closeChat(): void {
    const shouldReturnFocus = panelHoldsFocus(PANEL_SELECTORS.chat) || isFocusOnBody();
    isChatOpen = false;
    restoreFocusFrom('chat', shouldReturnFocus);
  }

  async function toggleChat(): Promise<void> {
    isChatOpen = !isChatOpen;
    // Re-reads the room the panel is about to show every time it opens, not
    // only the first time ever: a push that arrived while
    // the panel was closed only moved `chatRooms`, never `chatRoomStates`.
    // Nothing to select from yet on the very first open before startup's
    // room list has come back; the rail simply shows no rows.
    if (isChatOpen) {
      panelOrigins.set('chat', panelOpening());
      requestScreenView('chat');
      // The list itself may be stale too: participant counts follow the window
      // registry, which moves without any chat push. Awaited so
      // the default-room pick below sees the refreshed list, not a snapshot
      // still held from before this refresh fired.
      await refreshChatRooms();
      const roomId = currentRoomId === '' ? [...chatRooms.keys()][0] : currentRoomId;
      if (roomId !== undefined) {
        selectChatRoom(roomId);
      }
    } else {
      closeChat();
    }
  }

  /**
   * Reads the currently selected room (`currentRoomId`) from `afterSeq`;
   * omitted, this asks the daemon for its most recent page instead of where
   * the panel last left off. `onError` decides how a failed read is
   * surfaced. Does nothing while no room is selected.
   */
  async function refreshChat(
    afterSeq?: number,
    onError: (error: unknown) => void = (error) => reportOperationFailure(chat.panelTitle, error)
  ): Promise<void> {
    const roomId = currentRoomId;
    if (roomId === '') {
      return;
    }
    const generation = chatRoomGeneration(chatRoomGenerations, roomId);
    try {
      const page = await invokeReadChat(roomId, afterSeq);
      // Folded into what is held once the page is back, not when it was asked for.
      chatRoomStates = foldChatPage(chatHistory(), roomId, generation, page);
    } catch (error) {
      if (!(await giveWayIfRoomRemoved(roomId, error))) {
        onError(error);
      }
    }
  }

  /**
   * A read can race the deletion of the room it reads. When the refusal was
   * for a room the listing no longer has, the panel moves on as the
   * removal push would, and there is no failure to report.
   */
  async function giveWayIfRoomRemoved(roomId: string, error: unknown): Promise<boolean> {
    await refreshChatRooms();
    if (!readRefusedForRemovedRoom(error, roomId, chatRooms)) {
      return false;
    }
    if (currentRoomId === roomId) {
      selectChatRoom(roomAfterRemoval(currentRoomId, chatRooms));
    }
    return true;
  }

  function chatHistory(): ChatHistory {
    return { states: chatRoomStates, generations: chatRoomGenerations };
  }

  /**
   * One room-list read: a failed one is reported to the console only, the
   * same fail-quiet rule the startup read follows, since there is no
   * obviously-relevant notice for a background list refresh.
   */
  async function refreshChatRoomsOnce(): Promise<void> {
    try {
      chatRooms = applyRoomsList(await invokeListChatRooms());
      chatNeedsUser = anyNeedsUser(chatRooms);
    } catch (error) {
      console.error('failed to list chat rooms:', error);
    }
  }

  /** Serialized so concurrent pushes cannot pile up `list_chat_rooms` reads. */
  const refreshChatRooms = serializeRefresh(refreshChatRoomsOnce);

  /**
   * Selects the room the right-hand column shows, and reads it every time,
   * not only the first time: a room the panel already
   * holds may have moved since it was last shown here (a push that arrived
   * while it was not the selected room, or while the panel was closed).
   * The first time a room is selected (nothing held for it in
   * `chatRoomStates` yet) it is read with the cursor omitted, the same
   * convention `refreshChat` follows everywhere else; a room already held
   * is read again from its own `nextAfterSeq`.
   */
  function selectChatRoom(roomId: string): void {
    currentRoomId = roomId;
    void refreshChat(chatRoomStates.get(roomId)?.nextAfterSeq);
  }

  /**
   * A push carries one room's state. While the panel is open the room list
   * is re-listed wholesale (`refreshChatRooms`), which is also where the
   * order, participant counts and halt marks come from; while it is closed
   * only the aggregate badge moves, with no IPC (`applyChatChangedToRooms`).
   * Either way, a push naming the room currently shown on the right may
   * still need its own page re-read.
   */
  function applyChatChanged(payload: ChatChanged): void {
    if (isChatOpen) {
      void refreshChatRooms();
      const reloadAfterSeq = chatReloadAfterSeq(
        chatRoomStates.get(currentRoomId) ?? emptyChatRoom(currentRoomId),
        payload
      );
      if (reloadAfterSeq !== null) {
        void refreshChat(reloadAfterSeq);
      }
    } else {
      chatRooms = applyChatChangedToRooms(chatRooms, payload);
      chatNeedsUser = anyNeedsUser(chatRooms);
    }
  }

  /**
   * Who takes part in the rooms changed: re-list the rooms and read the shown
   * room again, which is where the roster comes from. While the panel is
   * closed the next open reads both.
   */
  function applyChatParticipantsChanged(): void {
    if (!isChatOpen) {
      return;
    }
    void refreshChatRooms();
    void refreshChat(chatRoomStates.get(currentRoomId)?.nextAfterSeq);
  }

  /**
   * A room's history was cleared, or the room deleted: what is held for it is
   * dropped and the rooms are listed again even while the panel is closed,
   * since a clear also lifts the room's attention badge. A shown room that
   * is gone gives way to `main`.
   */
  async function applyChatHistoryClearedPush(payload: ChatHistoryCleared): Promise<void> {
    await dropChatHistories([payload.room_id]);
  }

  /**
   * Drops what is held for each of `roomIds`, moving each to a new generation
   * so a page read before is refused, then lists the rooms again. A shown room
   * that is gone gives way to `main`; a shown room among `roomIds` is read
   * again from its most recent page.
   */
  async function dropChatHistories(roomIds: readonly string[]): Promise<void> {
    let history = chatHistory();
    for (const roomId of roomIds) {
      history = applyChatHistoryCleared(history, roomId);
    }
    chatRoomStates = history.states;
    chatRoomGenerations = history.generations;
    await refreshChatRooms();
    const nextRoomId = roomAfterRemoval(currentRoomId, chatRooms);
    if (!isChatOpen) {
      currentRoomId = nextRoomId;
      return;
    }
    if (nextRoomId !== currentRoomId) {
      selectChatRoom(nextRoomId);
    } else if (roomIds.includes(currentRoomId)) {
      void refreshChat();
    }
  }

  /**
   * After a registration nothing tells which clears, deletions or messages
   * were missed, so every room held, and the one shown, starts over.
   */
  async function rereadChatAfterResubscribe(): Promise<void> {
    const roomIds = new Set(chatRoomStates.keys());
    if (currentRoomId !== '') {
      roomIds.add(currentRoomId);
    }
    await dropChatHistories([...roomIds]);
  }

  /**
   * Clears or deletes a room once the user confirms. What the panel holds
   * changes on the `chat_history_cleared` push that follows, the same way
   * for a removal made here or by another approver.
   */
  async function removeChatRoom(
    operation: 'clear_room' | 'delete_room',
    room: NamedChatRoom
  ): Promise<void> {
    if (!(await requestConfirmation({ operation, roomName: room.displayName }))) {
      return;
    }
    try {
      await (operation === 'clear_room'
        ? invokeClearChatRoom(room.room_id)
        : invokeDeleteChatRoom(room.room_id));
    } catch (error) {
      console.error(chat.panelTitle, error);
      recordFailure('operation-failure', describeRoomRemovalFailure(error));
      void refreshChatRooms();
    }
  }

  /** Posts one message; `null` leaves the composer holding what was typed. */
  async function postChat(body: string, broadcast: boolean): Promise<ChatPosted | null> {
    const roomId = currentRoomId === '' ? undefined : currentRoomId;
    let posted: ChatPosted;
    try {
      posted = broadcast
        ? await invokeBroadcastChat(body, roomId)
        : await invokeSendChat(body, roomId);
    } catch (error) {
      reportOperationFailure(chat.panelTitle, error);
      return null;
    }
    await refreshChat();
    return posted;
  }

  async function broadcastChat(body: string): Promise<ChatPosted | null> {
    if (!(await requestConfirmation({ operation: 'broadcast' }))) {
      return null;
    }
    return postChat(body, true);
  }

  /** One bare read of the plan list, tolerant of a failed read. */
  async function refreshPlanListOnce(): Promise<void> {
    try {
      takePlanList(await invokeListPlans());
    } catch (error) {
      console.error('failed to list plans:', error);
    }
  }

  /** Serialized so concurrent pushes cannot pile up `list_plans` reads. */
  const refreshPlanList = serializeRefresh(refreshPlanListOnce);

  /** The rail's Board and its shortcut: opens the page at its home, or closes it. */
  async function toggleBoard(): Promise<void> {
    if (isBoardShown()) {
      closePage();
      return;
    }
    const reads = openPage('board');
    requestScreenView('board');
    await reads?.all;
  }

  /**
   * Reads what the Board page shows: pushes are not read while it is closed.
   * The page opening with its Plans tab selected is a look at the plan shown.
   */
  async function readBoardSources(): Promise<void> {
    void readTicketWorkspaces();
    await applyPlanReload({ list: true, roles: true, planId: selectedPlanId });
    if (
      planBoardBecameVisible(
        { open: false, tab: plansTab },
        { open: isBoardShown(), tab: plansTab }
      )
    ) {
      notePlanViewed();
    }
  }

  /** Whether the work area shows the Settings page now, for handlers outside the reactive graph. */
  function isSettingsShown(): boolean {
    return get(shell).surface === 'settings';
  }

  /** Whether the work area shows the Board page now, for handlers outside the reactive graph. */
  function isBoardShown(): boolean {
    return get(shell).surface === 'board';
  }

  function isDrawnPage(surface: Surface): surface is DrawnPage {
    return (PANEL_IDS as readonly string[]).includes(surface);
  }

  /** The page the work area shows now, or null while it shows the windows. */
  function shownPage(): DrawnPage | null {
    const { surface } = get(shell);
    return isDrawnPage(surface) ? surface : null;
  }

  /**
   * Closes the page that covers the windows at the user's word (Escape, its ✕,
   * the rail or the shortcut). Focus goes back to where the page was opened
   * from if the page held it or focus fell to the body.
   */
  function closePage(): void {
    const page = shownPage();
    if (page === null) {
      return;
    }
    const shouldReturnFocus = panelHoldsFocus(PANEL_SELECTORS[page]) || isFocusOnBody();
    restoreFocusFrom(page, shouldReturnFocus);
    dispatchShell({ type: 'closePage' });
  }

  /**
   * What `page` held goes once the work area stops showing it, by any event; focus is
   * not moved here. Unapplied plan edits and unsaved Settings edits stay.
   */
  function pageClosed(page: DrawnPage): void {
    forgetPanel(page);
    switch (page) {
      case 'settings':
        profileUpdateFailure = null;
        approvalSwitchFailure = null;
        integrationResults = new Map();
        integrationsFailure = null;
        openProfileDetailId = null;
        profileDetail = null;
        profileDetailFailure = null;
        profileCommandFailure = null;
        modelChoices = new Map();
        latestChoicesRequestIds.clear();
        return;
      case 'board':
        retainedMarks = {};
        // Advances the flow's read generation too, so a read still under way is dropped.
        closeFlow();
        ownerAssignmentFailure = null;
        return;
    }
  }

  /** The rail's Settings and its shortcut: opens the page at its home, or closes it. */
  async function toggleSettings(): Promise<void> {
    if (isSettingsShown()) {
      closePage();
      return;
    }
    const reads = openPage('settings');
    requestScreenView('settings');
    await reads?.all;
  }

  /**
   * Shows `page` in the work area in place of the windows and of any other
   * page, and reads what it shows: nothing it shows is pushed while it is
   * closed. Null when the page was already shown. `profiles` is the Settings
   * page's profile read.
   */
  function openPage(page: DrawnPage): { profiles?: Promise<unknown>; all: Promise<void> } | null {
    if (get(shell).surface === page) {
      return null;
    }
    // A page that replaces another opens from where that one was opened: what
    // was focused inside the other page goes with it.
    const replaced = shownPage();
    panelOrigins.set(
      page,
      (replaced === null ? undefined : panelOrigins.get(replaced)) ?? panelOpening()
    );
    dispatchShell({ type: 'openPage', page });
    switch (page) {
      case 'settings': {
        const profiles = loadProfiles();
        return { profiles, all: readSettingsSources(profiles) };
      }
      case 'board':
        return { all: readBoardSources() };
    }
  }

  async function readSettingsSources(profilesRead: Promise<unknown>): Promise<void> {
    await Promise.all([profilesRead, readRoles()]);
    try {
      approvalSettings = await invokeGetApprovalSettings();
    } catch (error) {
      console.error('failed to read approval settings:', error);
    }
    await readIntegrations();
  }

  function selectSettingsSection(section: SettingsSection): void {
    settingsSection = section;
    void readIntegrations();
  }

  /**
   * Reads the Integrations list, only while that section is showing. Every row
   * reads as "checking" again until its own status push for this read arrives.
   */
  async function readIntegrations(): Promise<void> {
    if (!isSettingsShown() || settingsSection !== 'integrations') {
      return;
    }
    const requestId = nextChoicesRequestId(lastIntegrationsRequestId);
    lastIntegrationsRequestId = requestId;
    integrationsListRequestId = requestId;
    integrationStatuses = new Map();
    integrationsFailure = null;
    try {
      const listed = await invokeListMcpRegistrations(requestId);
      if (integrationsListRequestId === requestId) {
        integrationsListed = listed;
      }
    } catch (error) {
      if (integrationsListRequestId === requestId) {
        integrationsFailure = commandFailureLine(error, () =>
          describeOperationFailure(settings.integrationsListFailure, error)
        );
      }
    }
  }

  function applyMcpRegistrationStatus(payload: McpRegistrationStatusPayload): void {
    if (payload.requestId !== integrationsListRequestId) {
      return;
    }
    integrationStatuses = new Map(integrationStatuses).set(payload.status.profile, payload.status);
  }

  /**
   * Registers, updates or removes one profile's MCP registration. The row
   * shows as operating from before the request is sent until its result
   * push arrives, or until the request itself is refused.
   */
  async function runMcpRegistration(profile: string, action: McpRegistrationAction): Promise<void> {
    if (integrationRunning !== null) {
      return;
    }
    const requestId = nextChoicesRequestId(lastIntegrationsRequestId);
    lastIntegrationsRequestId = requestId;
    integrationsRunRequestId = requestId;
    integrationRunning = profile;
    integrationsFailure = null;
    try {
      await invokeRunMcpRegistration(profile, action, requestId);
    } catch (error) {
      if (integrationsRunRequestId === requestId) {
        integrationsRunRequestId = null;
        integrationRunning = null;
        const name = integrationRunName(integrationsListed, profile);
        integrationsFailure = commandFailureLine(error, () =>
          describeOperationFailure(settings.integrationRunFailure(name), error)
        );
      }
    }
  }

  function applyMcpRegistrationResult(payload: McpRegistrationResultPayload): void {
    if (payload.requestId !== integrationsRunRequestId) {
      return;
    }
    integrationsRunRequestId = null;
    integrationStatuses = new Map(integrationStatuses).set(payload.profile, payload.status);
    integrationResults = new Map(integrationResults).set(payload.profile, payload);
    integrationRunning = null;
  }

  /**
   * Switches one gated tool's auto-approve on or off from the Permissions
   * section. Refused, the switch is left as it was and the section shows why;
   * either way every switch in the section stops showing as saving.
   */
  async function handleSetAutoApprove(tool: string, autoApprove: boolean): Promise<void> {
    if (approvalSwitchBlock(isApprovalSaving, isApprovalReadOnly) !== null) {
      return;
    }
    isApprovalSaving = true;
    approvalSwitchFailure = null;
    try {
      approvalSettings = await invokeSetAutoApprove(tool, autoApprove);
    } catch (error) {
      const reason = foldedFailureReason(error);
      // The request asked for `autoApprove`; a refusal leaves the tool at
      // the opposite of that.
      approvalSwitchFailure = commandFailureLine(error, () =>
        approvalUpdateFailure(tool, reason, !autoApprove, 'tool')
      );
    } finally {
      isApprovalSaving = false;
    }
  }

  /**
   * Switches the plan-review gate on or off from the Permissions section.
   * Refused, the switch is left as it was and the section shows why; either
   * way every switch in the section stops showing as saving.
   */
  async function handleSetPlanApprovalRequired(required: boolean): Promise<void> {
    if (approvalSwitchBlock(isApprovalSaving, isApprovalReadOnly) !== null) {
      return;
    }
    isApprovalSaving = true;
    approvalSwitchFailure = null;
    try {
      approvalSettings = await invokeSetPlanApprovalRequired(required);
    } catch (error) {
      const reason = foldedFailureReason(error);
      // The request asked for `required`; a refusal leaves the gate at the
      // opposite of that.
      approvalSwitchFailure = commandFailureLine(error, () =>
        approvalUpdateFailure(PLAN_REVIEW_GATE_ID, reason, !required, 'plan')
      );
    } finally {
      isApprovalSaving = false;
    }
  }

  /**
   * Switches one launch profile on or off from the Settings page. Refused,
   * the switch is left as it was and the panel shows why; either way the row
   * stops showing as saving.
   */
  async function handleSetProfileEnabled(
    profile: ProfileSwitchTarget,
    enabled: boolean
  ): Promise<void> {
    profileSaves = beginProfileSave(profileSaves, profile.id);
    profileUpdateFailure = null;
    try {
      await invokeSetProfileEnabled(profile.id, enabled);
      await loadProfiles();
    } catch (error) {
      const reason = foldedFailureReason(error);
      // The request asked for `enabled`; a refusal leaves the profile at the
      // opposite of that.
      profileUpdateFailure = commandFailureLine(error, () =>
        settings.profileUpdateFailed(profile.displayId, reason, !enabled)
      );
    } finally {
      profileSaves = endProfileSave(profileSaves, profile.id);
    }
  }

  /**
   * A `plan_changed` push always refreshes the list -- and with it the
   * plans-attention badge -- even while the Board page is closed: the push
   * only carries a plan id, not the summary fields the badge reads.
   */
  function applyPlanChanged(payload: PlanChanged): void {
    applyFlowEvent({ kind: 'plan_changed', plan_id: payload.plan_id });
    void refreshPlanList();
    // Issued in this same turn as the flow's and the board's reads, so the lane folds them into one.
    void readPlansToSettle(
      plansToSettle({ kind: 'plan-changed', planId: payload.plan_id }, planDrafts)
    );
    if (!isBoardShown()) {
      return;
    }
    void applyPlanReload(
      planReloadFor({ kind: 'plan-changed', planId: payload.plan_id }, selectedPlanId)
    );
  }

  function selectPlan(planId: string): void {
    void showPlan(planId);
  }

  /** Selects `planId` and reads it; settles once the read is over, whether or not it succeeded. */
  function showPlan(planId: string): Promise<void> {
    selectedPlanId = planId;
    plan = null;
    retainedMarks = {};
    ownerAssignmentFailure = null;
    return readPlan(planId).then(() => {
      if (selectedPlanId === planId) {
        notePlanViewed();
      }
    });
  }

  /**
   * Tells the daemon the user has looked at the selected plan's marked
   * tasks, but only when opening it is what "seen" means here:
   * a push re-reading the plan is not a look, and neither is a plan read
   * while the Tickets tab is shown.
   */
  function notePlanViewed(): void {
    if (!isBoardShown() || plansTab !== 'board') {
      return;
    }
    if (plan !== null && shouldMarkPlanSeen('open', plan)) {
      void markPlanSeen();
    }
  }

  async function markPlanSeen(): Promise<void> {
    const planId = selectedPlanId;
    if (planId === null || plan === null) {
      return;
    }
    retainedMarks = { ...retainedMarks, ...reviewMarksOf(plan) };
    const version = plan.version;
    await planRequests.write(
      planId,
      () => invokeMarkPlanSeen(planId, version),
      (settled) => {
        if (settled.ok) {
          takePlan(settled.value);
        } else {
          console.error('failed to mark the plan seen:', settled.error);
        }
      }
    );
  }

  /**
   * Approves the selected plan. A refusal -- most often a stale `version`,
   * since the daemon rejects the approval if the tasks changed since it was
   * last read -- rereads the plan so the board shows the current one.
   */
  async function approvePlan(): Promise<void> {
    const planId = selectedPlanId;
    if (planId === null || plan === null) {
      return;
    }
    const version = plan.version;
    let refused = false;
    await planRequests.write(
      planId,
      () => invokeApprovePlan(planId, version),
      (settled) => {
        if (settled.ok) {
          takePlan(settled.value);
        } else {
          reportOperationFailure(nav.plans, settled.error);
          refused = true;
        }
      }
    );
    // Queued only once the approval is over: an apply never waits on its own lane.
    if (refused) {
      await readPlan(planId);
    }
  }

  function putSettingsDraft<T>(key: DraftKey<T>, value: T, saved: T): void {
    settingsDrafts = putDraft(settingsDrafts, key, value, saved);
  }

  function discardSettingsDraft<T>(key: DraftKey<T>): void {
    settingsDrafts = discardDraft(settingsDrafts, key);
  }

  /** Ends the draft of `key` once the value a save sent is stored; `sent` is null when there was none. */
  function settleSentDraft<T>(key: DraftKey<T>, sent: T | null): void {
    if (sent !== null) {
      settingsDrafts = settleDraft(settingsDrafts, key, sent);
    }
  }

  function settleRolesDraft(): void {
    settingsDrafts = settleDraft(settingsDrafts, rolesDraftKey(), {
      rows: keyedRows(roleDraftRows(roles)),
      defaultRole,
    });
  }

  // A profile that left the list takes its drafts along; each other one's
  // Model aliases are now the ones the list holds.
  function settleProfileDrafts(loaded: readonly ProfileOption[]): void {
    let next = pruneDrafts(settingsDrafts, new Set(loaded.map((profile) => profile.id)));
    for (const profile of loaded) {
      next = settleDraft(next, modelAliasesDraftKey(profile.id), profile.model?.aliases ?? []);
    }
    settingsDrafts = next;
  }

  async function saveRoles(next: RoleEntry[], nextDefaultRole: string | null): Promise<void> {
    const sent = draftValue(settingsDrafts, rolesDraftKey());
    isSavingRoles = true;
    try {
      ({ roles, default_role: defaultRole } = await invokeSaveRoles(next, nextDefaultRole));
    } catch (error) {
      reportOperationFailure(settings.rolesSection, error);
      return;
    } finally {
      isSavingRoles = false;
    }
    settleSentDraft(rolesDraftKey(), sent);
    settleRolesDraft();
    // The table decides which assignment each task resolves to, so the shown
    // plan and every plan holding drafts are stale as well; a plan in both is read once.
    await Promise.all([
      applyPlanReload(planReloadFor({ kind: 'roles-saved' }, selectedPlanId)),
      readPlansToSettle(plansToSettle({ kind: 'roles-saved' }, planDrafts)),
    ]);
  }

  async function readRoles(): Promise<void> {
    try {
      ({ roles, default_role: defaultRole } = await invokeListRoles());
      settleRolesDraft();
    } catch (error) {
      reportOperationFailure(nav.plans, error);
    }
  }

  function selectModelProfile(profile: string): void {
    if (!Object.prototype.hasOwnProperty.call(shippedModels, profile)) {
      void loadShippedAliases(profile);
    }
    if (modelChoices.has(profile)) {
      return;
    }
    void requestModelChoices(profile);
  }

  async function loadShippedAliases(profile: string): Promise<void> {
    try {
      const detail = await invokeGetProfileDetail(profile);
      shippedModels = { ...shippedModels, [profile]: { aliases: shippedAliasesOf(detail) } };
    } catch (error) {
      console.error('failed to read the shipped model aliases:', error);
    }
  }

  function refreshModelChoices(profile: string): void {
    void requestModelChoices(profile);
  }

  async function requestModelChoices(profile: string): Promise<void> {
    const requestId = nextChoicesRequestId(lastChoicesRequestId);
    lastChoicesRequestId = requestId;
    latestChoicesRequestIds.set(profile, requestId);
    modelChoices = withModelChoicesEntry(profile, { kind: 'fetching', startedAtMs: Date.now() });
    setTimeout(() => expireModelChoicesRequest(profile, requestId), CHOICES_FETCH_TIMEOUT_MS);
    try {
      await invokeListModelChoices(profile, requestId);
    } catch (error) {
      if (latestChoicesRequestIds.get(profile) === requestId) {
        modelChoices = withModelChoicesEntry(profile, {
          kind: 'failed',
          failure: {
            kind: 'line',
            line: commandFailureLine(error, () =>
              choicesFailureLine({ kind: 'reported', reason: foldedFailureReason(error) })
            ),
          },
        });
      }
    }
  }

  function applyModelChoices(payload: ModelChoicesPayload): void {
    if (!acceptsChoicesPush(latestChoicesRequestIds, payload)) {
      return;
    }
    modelChoices = withModelChoicesEntry(payload.profile, {
      kind: 'answered',
      source: payload.source,
      choices: payload.choices,
      error: payload.error,
      fetchedAtMs: Date.now(),
    });
  }

  function expireModelChoicesRequest(profile: string, requestId: number): void {
    const entry = modelChoices.get(profile);
    if (latestChoicesRequestIds.get(profile) !== requestId || entry?.kind !== 'fetching') {
      return;
    }
    if (!isChoicesFetchOverdue(entry.startedAtMs, Date.now())) {
      // A timer may fire a little early; look again shortly.
      setTimeout(() => expireModelChoicesRequest(profile, requestId), OVERDUE_RECHECK_MS);
      return;
    }
    modelChoices = withModelChoicesEntry(profile, {
      kind: 'failed',
      failure: { kind: 'overdue' },
    });
  }

  function withModelChoicesEntry(
    profile: string,
    entry: ModelChoicesEntry
  ): ReadonlyMap<string, ModelChoicesEntry> {
    return new Map(modelChoices).set(profile, entry);
  }

  async function saveModelAliases(profile: string, aliases: LaunchOptionAlias[]): Promise<void> {
    const sent = draftValue(settingsDrafts, modelAliasesDraftKey(profile));
    modelAliasSaves = beginProfileSave(modelAliasSaves, profile);
    try {
      await invokeSaveModelAliases(profile, aliases);
      settleSentDraft(modelAliasesDraftKey(profile), sent);
      // The editor takes the saved values from the profile list.
      await loadProfiles();
    } catch (error) {
      reportOperationFailure(settings.profileAliasesHeading, error);
    } finally {
      modelAliasSaves = endProfileSave(modelAliasSaves, profile);
    }
  }

  /** Reads the open profile's details, dropping an answer for one since closed. */
  async function loadProfileDetail(id: string): Promise<void> {
    try {
      const detail = await invokeGetProfileDetail(id);
      settingsDrafts = settleDraft(
        settingsDrafts,
        argumentsDraftKey(id),
        keyedRows(detail.command.argv)
      );
      if (openProfileDetailId === id) {
        profileDetail = detail;
        profileDetailFailure = null;
      }
    } catch (error) {
      if (openProfileDetailId === id) {
        profileDetailFailure = commandFailureLine(error, () =>
          settings.profileDetailFailed(foldedFailureReason(error))
        );
      }
    }
  }

  function toggleProfileDetail(id: string): void {
    profileDetail = null;
    profileDetailFailure = null;
    profileCommandFailure = null;
    openProfileDetailId = openProfileDetailId === id ? null : id;
    if (openProfileDetailId !== null) {
      void loadProfileDetail(openProfileDetailId);
    }
  }

  /**
   * Sets the open profile's command, or with `argv` null puts the shipped one
   * back. The listing and the details are read again either way, so the row
   * shows what the daemon now uses.
   */
  async function saveProfileCommand(id: string, argv: string[] | null): Promise<void> {
    const key = argumentsDraftKey(id);
    const sent = draftValue(settingsDrafts, key);
    commandSaves = beginProfileSave(commandSaves, id);
    profileCommandFailure = null;
    try {
      await invokeSetProfileCommand(id, argv);
      // Putting the shipped command back replaces the command, the draft with it;
      // the arguments cannot be edited while that runs.
      if (argv === null) {
        discardSettingsDraft(key);
      } else {
        settleSentDraft(key, sent);
      }
    } catch (error) {
      profileCommandFailure = {
        id,
        line: commandFailureLine(error, () =>
          settings.profileCommandFailed(foldedFailureReason(error))
        ),
      };
    } finally {
      commandSaves = endProfileSave(commandSaves, id);
    }
    await Promise.all([loadProfiles(), loadProfileDetail(id)]);
  }

  /**
   * Shows one tab of the Board page. Selecting the Plans tab counts as
   * looking at the plan, even when it was already shown. A ticket open in the
   * Tickets tab stays open, so going back to that tab finds it.
   */
  function selectPlansTab(tab: PlansTab): void {
    const previous = { open: isBoardShown(), tab: plansTab };
    plansTab = tab;
    if (tab === 'tickets') {
      // Reads the board too, so a workspace that appeared meanwhile is listed.
      void readTicketWorkspaces();
    }
    if (
      planBoardBecameVisible(previous, { open: isBoardShown(), tab }) ||
      (previous.tab === 'board' && tab === 'board')
    ) {
      notePlanViewed();
    }
  }

  /**
   * Reads the workspaces that have tickets, keeps or picks the one shown, and
   * reads its board; it settles once that board read has.
   */
  async function readTicketWorkspaces(): Promise<void> {
    let workspaces: TicketWorkspace[];
    try {
      workspaces = await invokeListTicketWorkspaces();
    } catch (error) {
      reportOperationFailure(plansText.ticketsTab, error);
      // The list failing says nothing of the board shown, which can still be read.
      await refreshTicketBoard();
      return;
    }
    ticketWorkspaces = workspaces;
    const shown = ticketWorkspaceId;
    await (shown === null || !workspaces.some((entry) => entry.workspace_id === shown)
      ? showTicketWorkspace(workspaces[0]?.workspace_id ?? null)
      : refreshTicketBoard());
  }

  function selectTicketWorkspace(workspaceId: number | null): void {
    void showTicketWorkspace(workspaceId);
  }

  /** Shows a workspace's board from scratch; settles once it has been read. */
  function showTicketWorkspace(workspaceId: number | null): Promise<void> {
    ticketWorkspaceId = workspaceId;
    ticketMilestone = null;
    ticketOverview = null;
    ticketBoard = null;
    closeFlow();
    return refreshTicketBoard();
  }

  function selectTicketMilestone(milestone: string | null): void {
    ticketMilestone = milestone;
    void refreshTicketBoard();
  }

  /**
   * Reads the board of the workspace shown: one read for the settings,
   * milestones and tickets in states the settings no longer name, then one
   * read per state. The answer is dropped if the choice changed meanwhile.
   */
  async function readTicketBoardOnce(): Promise<void> {
    const workspaceId = ticketWorkspaceId;
    const milestone = ticketMilestone;
    if (workspaceId === null) {
      return;
    }
    try {
      const overview = await invokeListTickets({
        workspaceId,
        ...(milestone === null ? {} : { milestone }),
      });
      const config = overview.config;
      const columns =
        config === null
          ? []
          : await Promise.all(
              ticketColumnQueries(workspaceId, config, milestone).map(
                async (query) => [query.state ?? '', await invokeListTickets(query)] as const
              )
            );
      if (ticketWorkspaceId !== workspaceId || ticketMilestone !== milestone) {
        return;
      }
      ticketOverview = overview;
      ticketBoard = buildTicketBoard(overview, new Map(columns));
    } catch (error) {
      if (ticketWorkspaceId === workspaceId) {
        reportOperationFailure(plansText.ticketsTab, error);
      }
    }
  }

  /** Serialized so concurrent pushes cannot pile up board reads. */
  const refreshTicketBoard = serializeRefresh(readTicketBoardOnce);

  // The Board page's heading: where a move between its views lands first.
  const BOARD_HEADING: FocusPlace = { kind: 'heading', scopes: [] };

  /** Opens a ticket's flow with focus on its heading, which is drawn while the ticket is read. */
  function openTicketCard(ticket: number): void {
    const workspaceId = ticketWorkspaceId;
    if (workspaceId === null) {
      return;
    }
    void openTicketFlow(workspaceId, ticket);
    requestView('board', { kind: 'heading', scopes: [ticketFlowScope(workspaceId, ticket)] }, null);
  }

  /** Back from a ticket's flow to the board, with focus on the card it was opened from. */
  function backToTicketBoard(): void {
    const flow = openFlow;
    closeFlow();
    if (flow === null) {
      return;
    }
    // A board in hand draws the card at once; otherwise focus moves to it once the board is read.
    requestView(
      'board',
      BOARD_HEADING,
      { kind: 'home', scopes: [ticketCardScope(flow.workspaceId, flow.number)] },
      ticketBoard === null ? refreshTicketBoard() : undefined
    );
  }

  /** Opens the flow of a ticket of the workspace shown; settles once the ticket's read is over. */
  function openTicketFlow(workspaceId: number, ticket: number): Promise<void> {
    closeFlow();
    const flow: FlowGeneration = { workspaceId, number: ticket, generation: flowGeneration };
    openFlow = flow;
    return readFlowTicket(flow);
  }

  function closeFlow(): void {
    flowGeneration += 1;
    openFlow = null;
    openTicket = null;
    flowTicketReading = false;
    flowPlans = new Map();
  }

  /**
   * Reads the open flow again from scratch under a new generation. Its plans
   * are dropped, so the flow says they are being read rather than answer from
   * values no push has kept current; the ticket stays drawn meanwhile.
   */
  function refreshOpenFlow(): Promise<void> {
    if (openFlow === null) {
      return Promise.resolve();
    }
    flowGeneration += 1;
    const flow: FlowGeneration = {
      workspaceId: openFlow.workspaceId,
      number: openFlow.number,
      generation: flowGeneration,
    };
    openFlow = flow;
    flowTicketReading = true;
    flowPlans = new Map();
    return readFlowTicket(flow);
  }

  /**
   * Reads the open flow's ticket, then the plans `flowReloadFor` names. A failed
   * read goes back to the board. That asks nothing of the focus: the keeper puts
   * it back inside the page only if it was in the flow, so a user who moved
   * elsewhere meanwhile stays there.
   */
  async function readFlowTicket(flow: FlowGeneration): Promise<void> {
    let ticket: Ticket;
    try {
      ticket = await invokeGetTicket(flow.workspaceId, flow.number);
    } catch (error) {
      if (acceptsFlowRead(openFlow, flow)) {
        reportOperationFailure(plansText.ticketsTab, error);
        closeFlow();
      }
      return;
    }
    if (!acceptsFlowRead(openFlow, flow)) {
      return;
    }
    openTicket = ticket;
    flowTicketReading = false;
    await answerFlowEvent(flow, {
      kind: 'ticket_read',
      plans: ticket.plans.map((entry) => entry.planId),
    });
  }

  /** A push the open flow may answer with reads; nothing while no flow is open. */
  function applyFlowEvent(event: FlowEvent): void {
    if (openFlow !== null) {
      void answerFlowEvent(openFlow, event);
    }
  }

  /** Carries out what `flowReloadFor` asks of `event`: the plans it drops, then its reads side by side. */
  async function answerFlowEvent(flow: FlowGeneration, event: FlowEvent): Promise<void> {
    const reload = flowReloadFor(
      event,
      { workspace_id: flow.workspaceId, number: flow.number },
      flowPlans
    );
    if (reload.dropPlans.length > 0) {
      const next = new Map(flowPlans);
      for (const planId of reload.dropPlans) {
        next.delete(planId);
      }
      flowPlans = next;
    }
    await Promise.all([
      reload.readTicket ? readFlowTicket(flow) : Promise.resolve(),
      ...reload.readPlans.map((planId) => readFlowPlan(flow, planId)),
    ]);
  }

  /** Reads one of the flow's plans; the Plans tab takes the read too. */
  function readFlowPlan(flow: FlowGeneration, planId: string): Promise<void> {
    return planRequests.read(planId, (settled) => {
      let held: FlowPlanRead;
      if (settled.ok) {
        takePlan(settled.value);
        held = settled.value;
      } else {
        // A plan leaves the map only through `dropPlans`; a gone one stays as 'gone'.
        held = planReadOutcome(settled) === 'gone' ? 'gone' : 'unreadable';
      }
      if (acceptsFlowRead(openFlow, flow)) {
        flowPlans = new Map(flowPlans).set(planId, held);
      }
    });
  }

  /**
   * An owner window's ticket badge: the Board opens on its Tickets tab with the
   * ticket's workspace chosen and the ticket's flow open, focus on its heading
   * once the ticket is read. The ticket is the one the plan names, never one
   * worked out again from the window's folder.
   */
  function openTicketFromChip(chip: WindowTicketChip): void {
    const ref = chip.ref;
    if (isBoardShown()) {
      if (plansTab !== 'tickets') {
        selectPlansTab('tickets');
      }
    } else {
      // Chosen before the page opens, so its opening is not counted as a look at a plan.
      plansTab = 'tickets';
      openPage('board');
    }
    if (ticketWorkspaceId !== ref.workspace_id) {
      selectTicketWorkspace(ref.workspace_id);
    }
    const read = openTicketFlow(ref.workspace_id, ref.number);
    requestView(
      'board',
      BOARD_HEADING,
      { kind: 'heading', scopes: [ticketFlowScope(ref.workspace_id, ref.number)] },
      read
    );
  }

  // Each owner window's ticket badge, from the plan list alone.
  let windowTicketChips: ReadonlyMap<string, WindowTicketChip>;
  $: windowTicketChips = new Map(
    $registry.windows.flatMap((entry): [string, WindowTicketChip][] => {
      const chip = ownerTicketChip(entry.windowId, planList);
      const planTitle =
        chip === null ? undefined : planList.find((row) => row.plan_id === chip.planId)?.title;
      return chip === null || planTitle === undefined
        ? []
        : [[entry.windowId, { ...chip, planTitle }]];
    })
  );

  /** Takes the user from a ticket's flow to one of its plans on the Plans tab; the flow stays open. */
  function openTicketPlan(planId: string): void {
    // Selected first, so the Board tab coming into view is never counted as
    // a look at the plan shown before.
    const read = showPlan(planId);
    selectPlansTab('board');
    requestView('board', BOARD_HEADING, { kind: 'heading', scopes: [planScope(planId)] }, read);
  }

  /**
   * A `ticket_changed` push reaches the open flow whichever tab is shown, so
   * going back to it finds it current. The board is read only while the
   * Tickets tab is shown: there is no badge to keep current, and showing the
   * tab reads it again.
   */
  function applyTicketChanged(payload: TicketChanged): void {
    applyFlowEvent({ kind: 'ticket_changed', workspace_id: payload.workspace_id });
    if (!isBoardShown() || plansTab !== 'tickets') {
      return;
    }
    const reload = ticketReloadFor(
      payload,
      ticketWorkspaceId,
      ticketWorkspaces.map((entry) => entry.workspace_id)
    );
    if (reload.workspaces) {
      void readTicketWorkspaces();
    }
    if (reload.board) {
      void refreshTicketBoard();
    }
  }

  async function copyText(text: string): Promise<void> {
    try {
      await writeClipboardText(text);
    } catch (error) {
      console.error('failed to copy to the clipboard:', error);
    }
  }

  const profileDetailActions: ProfileDetailActions = {
    onToggle: toggleProfileDetail,
    onSaveCommand: (id, argv) => void saveProfileCommand(id, argv),
    onResetCommand: (id) => void saveProfileCommand(id, null),
    onRetryDetail: (id) => void loadProfileDetail(id),
    onCopyText: (text) => void copyText(text),
  };

  async function applyPlanReload(reload: PlanReload): Promise<void> {
    await Promise.all([
      reload.list ? readPlanList() : Promise.resolve(),
      reload.roles ? readRoles() : Promise.resolve(),
      reload.planId === null ? Promise.resolve() : readPlan(reload.planId),
    ]);
  }

  async function readPlanList(): Promise<void> {
    try {
      takePlanList(await invokeListPlans());
    } catch (error) {
      reportOperationFailure(nav.plans, error);
      return;
    }
    const first = planList[0];
    if (selectedPlanId === null && first !== undefined) {
      selectPlan(first.plan_id);
    }
  }

  /** A plan list read: the edits of a plan no longer listed end with it. */
  function takePlanList(list: PlanSummary[]): void {
    planList = list;
    planDrafts = prunePlanDrafts(planDrafts, new Set(list.map((entry) => entry.plan_id)));
  }

  /**
   * A read of one plan: its edits of a task it no longer has, or now showing
   * the edited value, end; the board takes it only if it is still selected.
   */
  function takePlan(next: PlanInfo): void {
    planDrafts = settleReadPlan(planDrafts, next);
    if (selectedPlanId === next.plan_id) {
      plan = next;
    }
  }

  /** Reads one plan; the answer is dropped if another plan was selected meanwhile. */
  function readPlan(planId: string): Promise<void> {
    return planRequests.read(planId, (settled) => {
      if (settled.ok) {
        takePlan(settled.value);
        return;
      }
      const remaining = selectionAfterPlanReadFailure(selectedPlanId, planId, settled.error);
      if (remaining !== selectedPlanId) {
        selectedPlanId = remaining;
        plan = null;
        void readPlanList();
      } else if (remaining === planId) {
        reportOperationFailure(nav.plans, settled.error);
      }
    });
  }

  /** Reads the plans `plansToSettle` named, so each draft meets its plan's current value. */
  async function readPlansToSettle(planIds: readonly string[]): Promise<void> {
    await Promise.all(planIds.map((planId) => readPlan(planId)));
  }

  async function deletePlan(planId: string): Promise<void> {
    const planTitle = planList.find((entry) => entry.plan_id === planId)?.title;
    // A plan that is no longer listed cannot be named in the question, so it
    // is not deleted unasked; the refreshed list drops it from the board.
    if (planTitle === undefined) {
      await readPlanList();
      return;
    }
    if (!(await requestConfirmation({ operation: 'delete_plan', planTitle }))) {
      return;
    }
    const order = planList.map((entry) => entry.plan_id);
    try {
      await invokeDeletePlan(planId);
    } catch (error) {
      reportOperationFailure(nav.plans, error);
      return;
    }
    // Focus goes to the row after the deleted one, else the one before, else
    // the empty list's heading; the board shows the plan of that row.
    const at = order.indexOf(planId);
    const neighbour = at < 0 ? null : (order[at + 1] ?? order[at - 1] ?? null);
    if (selectedPlanId === planId) {
      if (neighbour === null) {
        selectedPlanId = null;
        plan = null;
      } else {
        void showPlan(neighbour);
      }
    }
    const read = readPlanList();
    requestView(
      'board',
      BOARD_HEADING,
      neighbour === null
        ? { kind: 'heading', scopes: [PLAN_LIST_SCOPE] }
        : { kind: 'home', scopes: [PLAN_LIST_SCOPE, planRowScope(neighbour)] },
      read
    );
    await read;
  }

  function putPlanEdit(planId: string, task: PlanTaskInfo, fields: EditorFields): void {
    planDrafts = putPlanDraft(planDrafts, planId, task, fields);
  }

  function discardPlanEdit(planId: string, taskId: string): void {
    planDrafts = discardPlanDraft(planDrafts, planId, taskId);
  }

  /** Applies an assignment; once stored, the edit it was sent from ends unless edited since. */
  async function setTaskAssignment(
    planId: string,
    taskId: string,
    assignment: TaskAssignment,
    sent: EditorFields
  ): Promise<void> {
    await planRequests.write(
      planId,
      () => invokeSetTaskAssignment(planId, taskId, assignment),
      (settled) => {
        if (settled.ok) {
          planDrafts = settlePlanDraft(planDrafts, planId, taskId, sent);
          takePlan(settled.value);
        } else {
          reportOperationFailure(nav.plans, settled.error);
        }
      }
    );
  }

  /** Puts a task back on its default assignment; its edit ends with it. */
  async function clearTaskAssignment(planId: string, taskId: string): Promise<void> {
    await planRequests.write(
      planId,
      () => invokeClearTaskAssignment(planId, taskId),
      (settled) => {
        if (settled.ok) {
          planDrafts = discardPlanDraft(planDrafts, planId, taskId);
          takePlan(settled.value);
        } else {
          reportOperationFailure(nav.plans, settled.error);
        }
      }
    );
  }

  /** Names a window the selected plan's owner; a failure shows under the candidates. */
  async function setPlanOwner(windowId: string): Promise<void> {
    const planId = selectedPlanId;
    if (planId === null) {
      ownerAssignmentFailure = plansText.assignOwnerFailed;
      return;
    }
    await planRequests.write(
      planId,
      () => invokeSetPlanOwner(planId, windowId),
      (settled) => {
        let failure: UiText | null = null;
        if (settled.ok) {
          takePlan(settled.value);
        } else {
          console.error('failed to assign the plan owner:', settled.error);
          failure = commandFailureLine(settled.error, () => plansText.assignOwnerFailed);
        }
        // An answer for a plan no longer shown, or after the page closed, is not shown.
        if (selectedPlanId === planId && isBoardShown()) {
          ownerAssignmentFailure = failure;
        }
      }
    );
  }

  /**
   * Whether the window that submitted `request` is still in the polled window
   * list, which is what tells the two "window" requester displays apart.
   */
  function isRequesterWindowOpen(request: ApprovalRequest | null, windows: WindowEntry[]): boolean {
    const requesterId = request?.requester.window_id ?? null;
    return requesterId !== null && windows.some((entry) => entry.windowId === requesterId);
  }

  /**
   * Notes which request the dialog is showing and when it started showing it.
   * The click guard restarts on every opening, a reopening behind a modal
   * that was in front of it included, because that is just as sudden.
   */
  function syncApprovalDisplay(isDialogOpen: boolean, request: ApprovalRequest | null): void {
    const displayedId = isDialogOpen && request !== null ? request.request_id : null;
    if (displayedId === approvalDisplayedId) {
      return;
    }
    approvalDisplayedId = displayedId;
    if (displayedId === null) {
      return;
    }
    approvalOpenedAt = Date.now();
    approvals = approvalQueue.markShown(approvals, displayedId);
  }

  /**
   * Drops a request the daemon withdrew. One that expired before it was ever
   * displayed is counted for its notice instead of disappearing without the
   * user ever learning it was asked -- but only when it actually timed out:
   * a decision made elsewhere, or the requester
   * disconnecting, is not an unnoticed expiry.
   */
  function withdrawApproval(requestId: string, reason: WithdrawReason): void {
    const request = approvals.items.find((entry) => entry.request_id === requestId);
    if (request !== undefined) {
      // The notice reports the request from the same facts the dialog draws it from.
      noticeState = recordApprovalExpiredUnseen(
        noticeState,
        approvalQueue.wasShown(approvals, requestId),
        reason,
        approvalFactsOf(request, isRequesterWindowOpen(request, $registry.windows))
      );
    }
    approvals = approvalQueue.withdraw(approvals, requestId);
  }

  /**
   * Sends the user's decision. The request is marked in flight rather than
   * removed optimistically. A decision the daemon gave no answer to stays in
   * flight whether or not it was written, until the next pending list says
   * how it went; it is offered again only when the daemon could not be
   * reached nor started, or refused it.
   */
  function decideApproval(requestId: string, approved: boolean): void {
    approvals = approvalQueue.markInFlight(approvals, requestId);
    void invokeDecideApproval(requestId, approved)
      .then((outcome) => {
        approvals = approvalQueue.settleDecision(approvals, requestId, outcome);
      })
      .catch((error: unknown) => {
        console.error('failed to decide approval:', error);
        const line = commandFailureLine(error, () => banners.approvalDecisionFailed);
        approvals = approvalQueue.failDecision(approvals, requestId, line);
        recordFailure('operation-failure', line);
      });
  }

  const contractedActions = createWindowActions({
    registry,
    ipc: { invokeCloseWindow, invokeInterruptWindow, invokeRenameWindow },
    confirmPort,
    removeWindow: closePane,
    closeRequested: (windowId) => {
      dispatchShell({ type: 'closeRequested', windowId });
    },
    closeFailed: (windowId) => {
      dispatchShell({ type: 'closeFailed', windowId });
    },
    selectWindow,
    workMode: () => get(shell).workMode,
  });

  // The view starts these operations without awaiting them, so a refusal has
  // to become a notice here, where the notices are owned. Rename is awaited by
  // its dialog, which shows the refusal itself.
  // Maximizing and minimizing are the user's own choice of front window, so the
  // keyboard follows (activateWindow).
  // In Focus, going to a window only chooses the one Focus shows, and minimize
  // and maximize do nothing: Focus never writes the canvas placement.
  const actions: WindowActions = {
    ...contractedActions,
    close: (entry) => reportIfFailed(errors.closeWindowFailed, contractedActions.close(entry)),
    interrupt: (entry) =>
      reportIfFailed(errors.interruptWindowFailed, contractedActions.interrupt(entry)),
    minimize: (entry) => {
      if (isFocusMode()) {
        return;
      }
      contractedActions.minimize(entry);
      returnFocusIfLost();
    },
    maximize: (entry) => {
      if (isFocusMode()) {
        return;
      }
      contractedActions.maximize(entry);
      focusTerminalOf(entry.windowId);
    },
  };

  // Every jump to a window reads the rooms as the sidebar renders them, and
  // expands through the store's idempotent `expand` so a room already open is
  // never closed.
  const revealDeps: RevealDeps<WindowEntry> = {
    showWindows,
    groups: sidebarGroups,
    expandRoom: collapsedRooms.expand,
    goTo: actions.goTo,
    focusTerminal: focusTerminalOf,
  };
  // What the Needs you filter lists, `null` while it is off. Only the user's
  // own acts rebuild it, so its rows never move on their own.
  let needsYouView: NeedsYouView | null = null;

  const attentionNavigation = createAttentionNavigation({
    ...revealDeps,
    // Jumps that name a window start from the one behind a page, as Next and Previous do.
    current: walkOriginNow,
    view: () => needsYouView,
  });

  function toggleNeedsYouFilter(): void {
    needsYouView = needsYouView === null ? nextNeedsYouView(null, sidebarGroups(), true) : null;
  }

  function advanceNeedsYouView(
    userOperated: boolean,
    groups: readonly RoomGroup<WindowEntry>[] = sidebarGroups()
  ): void {
    if (needsYouView !== null) {
      needsYouView = nextNeedsYouView(needsYouView, groups, userOperated);
    }
  }

  function goToNextWindowNeedingYou(): WindowEntry | null {
    const target = attentionNavigation.goToNextWindowNeedingYou();
    advanceNeedsYouView(true);
    return target;
  }

  /** A window the user chose, in the sidebar or the picker: it comes on screen and takes the keyboard. */
  function goToWindowByUser(entry: WindowEntry): void {
    revealWindow(revealDeps, entry);
    advanceNeedsYouView(true);
  }

  /** {@link goToWindowByUser} for a window chosen by id; one no longer listed has ended, so nothing happens. */
  function goToListedWindowByUser(windowId: string): void {
    const entry = get(registry).windows.find((candidate) => candidate.windowId === windowId);
    if (entry !== undefined) {
      goToWindowByUser(entry);
    }
  }

  /**
   * Follows a clicked desktop notice once the core has brought the main window forward. A
   * permission request needs nothing more: the approval dialog offers the queue in order.
   */
  function followDesktopNotice(target: DesktopNoticeTarget): void {
    if (target.kind === 'window') {
      goToListedWindowByUser(target.window_id);
    }
  }

  // A notice taken before the first window list arrived waits for it: until then no window is
  // listed, so following it would drop it.
  let isWindowListHeard = false;
  let heldDesktopNotice: DesktopNoticeTarget | null = null;

  /** Takes where a clicked notice leads from the core; taking empties it, so it is followed once. */
  function takePendingDesktopNotice(): void {
    invokeTakePendingDesktopNotice().then(
      (target) => {
        if (target === null) {
          return;
        }
        if (isWindowListHeard) {
          followDesktopNotice(target);
        } else {
          heldDesktopNotice = target;
        }
      },
      (error: unknown) => {
        console.error('failed to take the clicked desktop notice:', error);
      }
    );
  }

  /** Marks the first window list as arrived and follows the notice that waited for it. */
  function hearWindowList(): void {
    if (isWindowListHeard) {
      return;
    }
    isWindowListHeard = true;
    const held = heldDesktopNotice;
    heldDesktopNotice = null;
    if (held !== null) {
      followDesktopNotice(held);
    }
  }

  /** The sidebar's Open chat: the drawer shows that room, with the keyboard in its composer. */
  function openChatForRoom(roomId: string): void {
    if (isChatOpen) {
      selectChatRoom(roomId);
      requestScreenView('chat');
      return;
    }
    currentRoomId = roomId;
    void toggleChat();
  }

  /**
   * The drawer's Show windows: the sidebar opens the room and the keyboard goes
   * to the room's first window row there. What the work area shows stays.
   */
  function showRoomWindows(roomId: string): void {
    collapsedRooms.expand(roomId);
    const group = sidebarGroups().find((candidate) => candidate.roomId === roomId);
    const inRoom = new Set(group?.entries.map((entry) => entry.windowId));
    const first = visibleWindowOrder(sidebarGroups(), needsYouView).find((entry) =>
      inRoom.has(entry.windowId)
    );
    if (first !== undefined) {
      moveFocus({ kind: 'sidebar-row', windowId: first.windowId });
    }
  }

  const FOCUSABLE =
    'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

  let sidebarElement: HTMLElement | null = null;

  $: sidebarGroupsNow = groupByRoom($registry.windows, $collapsedRooms, $registry.tabOrder);
  $: chatWindowStatuses = new Map<string, WindowStatus>(
    $registry.windows.map((entry) => [entry.windowId, entry.detected.status])
  );
  $: chatRoomHasWindows = sidebarGroupsNow.some(
    (group) => group.roomId === currentRoomId && group.entries.length > 0
  );
  $: advanceNeedsYouView(false, sidebarGroupsNow);
  // A request names the window that asked; that window's row wears the mark.
  $: permissionWaiters = approvalQueue.windowsAwaitingPermission(approvals);

  function firstFocusable(
    root: ParentNode | null,
    selector: string = FOCUSABLE
  ): HTMLElement | null {
    return root?.querySelector<HTMLElement>(selector) ?? null;
  }

  function sidebarRow(windowId: string): HTMLElement | null {
    return firstFocusable(sidebarElement, `[data-window-id="${CSS.escape(windowId)}"]`);
  }

  // A dialog shown without showModal() (the notice center) is part of the page.
  const MODAL_DIALOG_SELECTOR = 'dialog:modal';

  /** Whether any modal dialog is open; the DOM is the only record of it. */
  function hasOpenModal(): boolean {
    return document.querySelector(MODAL_DIALOG_SELECTOR) !== null;
  }

  /** Where a key's target stands: what the modal dialog holding it shows now, or null for the page. */
  function placeOf(target: unknown): unknown {
    const dialog = target instanceof Element ? target.closest(MODAL_DIALOG_SELECTOR) : null;
    return dialog === null ? null : modalPlaceOf(dialog);
  }

  const TERMINAL_INPUT_SELECTOR = '.terminal-pane__input';

  function isTerminalInput(target: unknown): boolean {
    return target instanceof Element && target.matches(TERMINAL_INPUT_SELECTOR);
  }

  /** What a key's target is, for judging whether Enter or Space acts on it. */
  function targetFactsOf(target: unknown): TargetFacts {
    if (!(target instanceof Element)) {
      return INERT_TARGET_FACTS;
    }
    return {
      tagName: target.tagName.toLowerCase(),
      role: target.getAttribute('role'),
      type: target instanceof HTMLInputElement ? target.type : null,
      inForm: target.closest('form') !== null,
      hasHref: target.hasAttribute('href'),
      enterActs: target.hasAttribute(ENTER_ACTS_ATTRIBUTE),
      isTerminalInput: isTerminalInput(target),
      isContentEditable: target instanceof HTMLElement && target.isContentEditable,
    };
  }

  function runFocusMove(move: ResolvedFocusMove): void {
    switch (move.kind) {
      case 'terminal':
        get(panes).get(move.windowId)?.controller.focusTerminal();
        return;
      case 'sidebar-row': {
        const row = sidebarRow(move.windowId);
        if (row !== null) {
          focusAsLastInput(row);
        }
        return;
      }
      case 'sidebar-start': {
        const first = firstFocusable(sidebarElement);
        if (first !== null) {
          focusAsLastInput(first);
        }
        return;
      }
      case 'exited-card':
        exitedCardElement()?.focus({ preventScroll: true });
        return;
      case 'empty-state': {
        const button = emptyStateButton();
        if (button !== null) {
          focusAsLastInput(button);
        }
        return;
      }
      case 'none':
        return;
    }
  }

  function exitedCardElement(): HTMLElement | null {
    return document.querySelector<HTMLElement>('.exited-card');
  }

  // The no-window state's own button, not the one the card of an ended window repeats.
  function emptyStateButton(): HTMLElement | null {
    const found = document.querySelectorAll<HTMLElement>('.empty-state__action');
    return Array.from(found).find((button) => button.closest('.exited-card') === null) ?? null;
  }

  /** Whether the terminal inside the window's frame is drawn and can take focus now. */
  function hasTerminal(windowId: string): boolean {
    const input = document
      .querySelector(`[data-window-frame="${CSS.escape(windowId)}"]`)
      ?.querySelector(TERMINAL_INPUT_SELECTOR);
    return input !== null && input !== undefined && isInputTarget(focusFacts(input));
  }

  function isUsableElement(element: Element): boolean {
    return isInputTarget(focusFacts(element));
  }

  const focusTree = domFocusTree(isUsableElement);

  /** The one place the DOM is read for a held focus request, when it runs. */
  function focusNow(): FocusNow<PanelId, HTMLElement> {
    const card = exitedCardElement();
    const emptyState = emptyStateButton();
    return {
      focus: focusFacts(document.activeElement),
      current: currentWindowNow(),
      hasTerminal,
      isUsable: isUsableElement,
      isOpen: isPanelOpen,
      recentPanels,
      exitedCardShown: card !== null && isUsableElement(card),
      emptyStateShown: emptyState !== null && isUsableElement(emptyState),
      tree: focusTree,
      rootOf: focusRootOf,
      surface: focusSurfaceNow(),
    };
  }

  /** What the work area shows, with the page's places for its home. */
  function focusSurfaceNow(): FocusSurface<HTMLElement> {
    const { surface } = get(shell);
    if (surface === 'windows') {
      return { kind: 'windows' };
    }
    const drawn = shownPage();
    const root = drawn === null ? null : focusRootOf(drawn);
    return {
      kind: 'page',
      page: surface,
      lastFocused: root === null ? null : focusKeeper.lastFocused(root),
      home: root === null ? null : findFocusPlace(focusTree, root, { kind: 'home', scopes: [] }),
    };
  }

  /** What the DOM says about one element, for `isInputTarget` and `hasFallen`. */
  function focusFacts(element: Element | null): FocusFacts {
    if (element === null || element === document.body) {
      return {
        onBody: true,
        connected: false,
        rendered: false,
        disabled: false,
        inert: false,
        onWindowControl: false,
      };
    }
    return {
      onBody: false,
      connected: element.isConnected,
      // A control hidden by `visibility` still has boxes but cannot take focus.
      rendered:
        element.getClientRects().length > 0 && getComputedStyle(element).visibility !== 'hidden',
      disabled: element.matches(':disabled'),
      inert: element.closest('[inert]') !== null,
      onWindowControl: element.closest('[data-window-control]') !== null,
    };
  }

  type FocusReturn = PanelReturn<PanelId, HTMLElement>;

  // The screen's home, else its heading: where a return to a whole screen lands.
  const SCREEN_LANDINGS: readonly FocusPlace[] = [
    { kind: 'home', scopes: [] },
    { kind: 'heading', scopes: [] },
  ];

  /** Performs one return: an element, a screen's home or heading, or a focus move. */
  function runFocusReturn(target: FocusReturn): void {
    switch (target.kind) {
      case 'element':
        focusAsLastInput(target.element);
        return;
      case 'panel': {
        const root = focusRootOf(target.panel);
        const landing =
          root === null
            ? undefined
            : SCREEN_LANDINGS.map((place) => findFocusPlace(focusTree, root, place)).find(
                (element) => element !== null && isUsableElement(element)
              );
        if (landing !== undefined && landing !== null) {
          focusAsLastInput(landing);
        }
        return;
      }
      case 'move':
        runFocusMove(target.move);
        return;
    }
  }

  type HeldFocusRequest = FocusRequest<PanelId, HTMLElement> | ViewContinuationRequest<PanelId>;

  // The newest view of each screen; a continuation of an older one does nothing.
  const viewGenerations: Record<PanelId, number> = { chat: 0, board: 0, settings: 0 };

  function resolveHeldFocus(request: HeldFocusRequest): FocusReturn {
    if (request.kind !== 'view-continuation') {
      return resolveFocusRequest(request, focusNow());
    }
    const active = document.activeElement;
    return resolveViewContinuation(request, focusNow(), {
      focused: active instanceof HTMLElement && active !== document.body ? active : null,
      latestGeneration: viewGenerations[request.screen],
    });
  }

  // Every focus move goes through one held request that runs once no modal
  // dialog is open, after the view has rendered (a hidden window cannot take
  // focus), and is resolved only then.
  const pendingFocus = createPendingFocus<HeldFocusRequest, FocusReturn>({
    isModalOpen: hasOpenModal,
    settle: tick,
    resolve: resolveHeldFocus,
    run: runFocusReturn,
  });

  const focusKeeper = installFocusKeeper({
    facts: focusFacts,
    offer: (snapshot) => pendingFocus.offer({ kind: 'kept', snapshot }),
  });

  /**
   * Opens `screen`'s focus at `target` when it is drawn, else at `landing`.
   * When `read` is what draws the target, focus moves on to it once the read
   * finished, only if it is still on the landing and no newer view came.
   */
  function requestView(
    screen: PanelId,
    landing: FocusPlace,
    target: FocusPlace | null,
    read?: Promise<unknown>
  ): void {
    viewGenerations[screen] += 1;
    const generation = viewGenerations[screen];
    pendingFocus.request({
      kind: 'view',
      screen,
      landing,
      target,
      awaitsRead: read !== undefined,
      generation,
    });
    if (read === undefined || target === null) {
      return;
    }
    // Success or failure, the read is over; the continuation reads what is drawn then.
    void read
      .catch(() => undefined)
      .then(() => {
        if (generation === viewGenerations[screen]) {
          pendingFocus.offer({ kind: 'view-continuation', screen, landing, target, generation });
        }
      });
  }

  // A screen opened from the rail or a shortcut: its home (the chat input, the
  // tab shown), else its heading.
  function requestScreenView(screen: PanelId): void {
    requestView(screen, { kind: 'heading', scopes: [] }, { kind: 'home', scopes: [] });
  }

  function moveFocus(move: ResolvedFocusMove): void {
    pendingFocus.request({ kind: 'move', move });
  }

  /** Points the keyboard at a window brought to the front; see `windowActivationMove`. */
  function activateWindow(input: Parameters<typeof windowActivationMove>[0]): void {
    const move = windowActivationMove(input);
    if (move.kind === 'none') {
      return;
    }
    if (move.kind === 'current-if-lost') {
      pendingFocus.request({
        kind: 'return-if-lost',
        currentWindowId: currentWindowNow()?.windowId ?? null,
      });
      return;
    }
    moveFocus(move);
  }

  /** Asks for keyboard focus to move into the terminal of a window the user chose. */
  function focusTerminalOf(windowId: string): void {
    activateWindow({ byUser: true, target: windowId, pressOnControl: false });
  }

  /** The keyboard goes to the current window's terminal, when there is one. */
  function focusCurrentTerminal(): void {
    const now = currentWindowNow();
    if (now !== null) {
      focusTerminalOf(now.windowId);
    }
  }

  /** The rail's Windows item names the windows: the work area shows them, and the keyboard follows. */
  function showWindowsByUser(): void {
    showWindows();
    focusCurrentTerminal();
  }

  /** Puts focus back without changing what the work area shows: at the home of what it shows now. */
  function returnFocusToSurfaceHome(): void {
    pendingFocus.request({ kind: 'surface-home' });
  }

  /** After the user changed the front window without one target: back only if focus was lost. */
  function returnFocusIfLost(): void {
    activateWindow({ byUser: true, target: null, pressOnControl: false });
  }

  /** Where focus is now, and the current window, remembered by a modal dialog that is opening. */
  function modalOrigin(): ModalOrigin<PanelId, HTMLElement> {
    const element = document.activeElement;
    const currentWindowId = currentWindowNow()?.windowId ?? null;
    if (!(element instanceof HTMLElement) || element === document.body) {
      return { element: null, panel: lastFocusedPanel, currentWindowId };
    }
    return { element, panel: panelContaining(element), currentWindowId };
  }

  // The dialogs that have opened and not yet reported closing, by token.
  const openModals = new Map<
    ModalFocusToken,
    { subject: string | null; origin: ModalOrigin<PanelId, HTMLElement> }
  >();
  let nextModalToken: ModalFocusToken = 0;

  provideModalFocusPort({
    opened: (subject) => {
      const token = nextModalToken;
      nextModalToken += 1;
      openModals.set(token, { subject, origin: modalOrigin() });
      openModalCount += 1;
      return token;
    },
    closed: (token) => {
      const opened = openModals.get(token);
      if (opened === undefined) {
        return;
      }
      openModals.delete(token);
      openModalCount -= 1;
      // An offer: a move asked for while the dialog was open, or the return of
      // a dialog that closed before it, wins.
      pendingFocus.offer({ kind: 'after-modal', subject: opened.subject, origin: opened.origin });
    },
  });

  /**
   * Moves focus between the sidebar and what the work area shows; it depends
   * only on where focus is now, and never changes what the work area shows.
   */
  function toggleSidebarFocus(): void {
    const focusInSidebar = sidebarElement?.contains(document.activeElement) ?? false;
    const move = sidebarToggleMove(
      focusInSidebar,
      walkOriginNow(),
      (windowId: string) => sidebarRow(windowId) !== null,
      get(shell).surface
    );
    pendingFocus.request(move.kind === 'surface-home' ? move : { kind: 'move', move });
  }

  /** The sidebar's rooms as it renders them, top to bottom. */
  function sidebarGroups(): RoomGroup<WindowEntry>[] {
    return groupByRoom(get(registry).windows, get(collapsedRooms), get(registry).tabOrder);
  }

  // The sidebar order as of the last registry change: the order a vanished
  // window's next window is read from. Which windows left or joined is the
  // shell-state diff's call, not this view's.
  let listedBefore: OrderedWindow[] = [];

  function observeWindowList(state: WindowRegistryState): void {
    const listed: OrderedWindow[] = windowsInDisplayOrder(sidebarGroups()).map((entry) => ({
      windowId: entry.windowId,
      name: entry.displayName,
      exitCode: null,
    }));
    // A window's code is the one the update removing it retired it with; a
    // window closed any other way has none.
    const retiredCodes = new Map(state.retired.map((gone) => [gone.windowId, gone.exitCode]));
    const events = [
      ...diffGoneWindows(listedBefore, listed).map((event) => ({
        ...event,
        exitCode: retiredCodes.get(event.windowId) ?? null,
      })),
      ...diffAppearedWindows(listedBefore, listed),
    ];
    listedBefore = listed;
    for (const event of events) {
      const step = dispatchShell(event);
      if (event.type === 'windowGone') {
        const exit = windowExitEvent({
          ...event,
          goneByUser: step.goneByUser === true,
          carded: step.state.exitedCard?.windowId === event.windowId,
        });
        if (exit !== null) {
          recordEvent(exit);
        }
        returnFocusAfterGone(step.goneByUser === true);
      }
    }
  }

  /** The one focus return for a vanished window, whoever closed it; see `windowGoneFocusRequest`. */
  function returnFocusAfterGone(goneByUser: boolean): void {
    const asked = windowGoneFocusRequest({
      goneByUser,
      currentWindowId: currentWindowNow()?.windowId ?? null,
      modalOpen: hasOpenModal(),
    });
    if (asked?.via === 'request') {
      pendingFocus.request(asked.request);
    } else if (asked?.via === 'offer') {
      pendingFocus.offer(asked.request);
    }
  }

  const unsubscribeListObservation = registry.subscribe(observeWindowList);

  // What the core is told about the things waiting for the user. Arrivals are
  // gathered into one mark that the next send carries and clears.
  let arrivalMemory = emptyArrivalMemory();
  let attentionSend = emptyAttentionSendState();

  // Every registry change is observed, not only the last one of a tick: a
  // `running` applied and replaced within one tick still opens a turn.
  function observeArrivals(state: WindowRegistryState): void {
    const observed = observeNeedsYouArrivals(arrivalMemory, state.windows);
    arrivalMemory = observed.memory;
    if (observed.arrived.length > 0) {
      attentionSend = noteAttentionArrival(attentionSend);
      sendDesktopNotices(
        desktopNoticesForArrivals(observed.arrived, state.windows, notificationPreferences)
      );
    }
    needsYouToasts = stepCallToasts(
      needsYouToasts,
      state.windows,
      currentWindowFor(workViewOf(get(shell)), state.windows),
      observed.arrived
    );
    sendAttentionSummary(state, approvals, false);
  }

  /**
   * Applies a change to the approval queue. The requests it put there for the first time are its
   * arrivals, whichever route changed it, for the attention mark and the desktop notices alike.
   */
  function applyApprovalQueue(next: approvalQueue.ApprovalQueueState): void {
    const arrived = approvalQueue.newlyHeld(approvals, next);
    approvals = next;
    if (arrived.length === 0) {
      return;
    }
    attentionSend = noteAttentionArrival(attentionSend);
    sendDesktopNotices(
      arrived.flatMap(
        (request) => desktopNoticeForPermission(request, notificationPreferences) ?? []
      )
    );
  }

  /** Hands each notice to the core; one that fails is not retried, as the next arrival sends again. */
  function sendDesktopNotices(notices: readonly DesktopNoticeRequest[]): void {
    for (const notice of notices) {
      invokeShowDesktopNotice(notice).catch((error: unknown) => {
        console.error('failed to show a desktop notice:', error);
      });
    }
  }

  /** One step of the window calls over `windows`, read through the same `needsYou` as every list. */
  function stepCallToasts(
    state: NeedsYouToastState,
    windows: readonly WindowEntry[],
    seen: WindowEntry | null,
    arrived: readonly string[] = [],
    dismissed: string | null = null
  ): NeedsYouToastState {
    return stepNeedsYouToasts(state, {
      arrived,
      windows: windows.map((entry) => ({
        windowId: entry.windowId,
        status: entry.detected.status,
        needsYou: needsYou(entry),
      })),
      seenWindowId: seen?.windowId ?? null,
      ...(dismissed === null ? {} : { dismissed }),
    });
  }

  /** Sends when the totals moved or an arrival is pending, or always when `always`. */
  function sendAttentionSummary(
    registryState: WindowRegistryState,
    queue: approvalQueue.ApprovalQueueState,
    always: boolean
  ): void {
    const began = beginAttentionSend(
      attentionSend,
      {
        needsYou: attentionCount(registryState.windows),
        pendingPermissions: approvalQueue.size(queue),
      },
      always
    );
    attentionSend = began.state;
    const { send } = began;
    if (send === null) {
      return;
    }
    invokeSetAttentionSummary(send.needsYou, send.pendingPermissions, send.arrived).then(
      () => {
        attentionSend = settleAttentionSend(attentionSend, send, true);
      },
      (error: unknown) => {
        attentionSend = settleAttentionSend(attentionSend, send, false);
        console.error('failed to set the attention summary:', error);
      }
    );
  }

  const unsubscribeArrivals = registry.subscribe(observeArrivals);
  $: sendAttentionSummary(get(registry), approvals, false);

  const runnerDeps: ShortcutRunnerDeps<WindowEntry> = {
    current: currentWindowNow,
    walkOrigin: walkOriginNow,
    workView: () => workViewOf(get(shell)),
    showWindows,
    exitedCard: () => get(shell).exitedCard,
    displayOrder: () => visibleWindowOrder(sidebarGroups(), needsYouView),
    groups: sidebarGroups,
    expandRoom: collapsedRooms.expand,
    actions,
    goToNextWindowNeedingYou,
    nextAttention: attentionNavigation.peekNextWindowNeedingYou,
    statusOf: (entry) => entry.detected.status,
    focusTerminal: focusTerminalOf,
    openWindowForm: openAddDialog,
    renameWindow: handleRenameWindow,
    openPicker: (mode) => {
      pickerMode = mode;
    },
    toggleWorkMode: () => {
      chooseWorkMode(isFocusMode() ? 'canvas' : 'focus');
    },
    tileWindows: handleArrangeWindows,
    toggleNeedsYouFilter,
    toggleChat,
    togglePlans: toggleBoard,
    toggleSettings,
    toggleNotifications: toggleNoticeCenter,
    toggleSidebarFocus,
  };
  const runShortcut = createShortcutRunner(runnerDeps);

  /**
   * The one way an action runs, from a key or from the picker; a failure shows
   * as a notice. The daemon requests an action makes report their own failure,
   * so a failure reaching here is never the daemon's and keeps its own line.
   */
  async function runAction(action: ActionId): Promise<void> {
    try {
      await runShortcut(action);
    } catch (error) {
      console.error(errors.shortcutFailed, error);
      recordFailure('operation-failure', describeOperationFailure(errors.shortcutFailed, error));
    }
  }

  /** Whether `action` would do anything now, judged from what the runner itself reads. */
  function availabilityOf(action: ActionId): ActionVerdict {
    return actionAvailability(action, availabilityContext(runnerDeps));
  }

  // `$:` tracks only names written in the statement, and the runner's deps read through get(),
  // so every source those deps read is listed here.
  let tileAvailability: ActionVerdict;
  $: {
    void [$shell, $registry, $collapsedRooms, needsYouView];
    tileAvailability = availabilityOf('tile-windows');
  }
  // A room's Tile, Minimize all and Show all judge as the room operations themselves do.
  $: roomArrangeAvailability = arrangeAvailability(workView);

  // The window-level capture listener below is the only place keys are judged as
  // shortcuts, so it sees every key before the terminal and the inputs do.
  const shortcutDispatcher = createShortcutDispatcher({
    bindings: () => get(keymapStore).bindings,
    isModalOpen: hasOpenModal,
    run: (action) => {
      void runAction(action);
    },
    platform: keyboardPlatform,
    isTerminalInput,
    placeOf,
    targetFactsOf,
  });

  $: pickerWindows = windowsInDisplayOrder(sidebarGroupsNow);

  type PickerChoice = { kind: 'window'; windowId: string } | { kind: 'action'; action: ActionId };

  /**
   * Closes the picker, then starts the chosen row once the picker's focus return
   * has run, so the row acts from where focus was before the picker opened.
   */
  async function runFromPicker(choice: PickerChoice): Promise<void> {
    pickerMode = null;
    isPickerRunPending = true;
    try {
      await tick();
      await pendingFocus.settled();
      if (choice.kind === 'window') {
        goToListedWindowByUser(choice.windowId);
      } else {
        // Not awaited: a dialog the action opens is marked before this returns,
        // and the permission dialog must not wait for the daemon's reply.
        void runAction(choice.action);
      }
    } finally {
      isPickerRunPending = false;
    }
  }

  function chooseWindowInPicker(entry: WindowEntry): void {
    void runFromPicker({ kind: 'window', windowId: entry.windowId });
  }

  function chooseActionInPicker(action: ActionId): void {
    // Going to a window from the commands keeps the picker open in its windows mode.
    if (action === 'open-window-picker') {
      commandPicker?.showMode('windows');
      return;
    }
    void runFromPicker({ kind: 'action', action });
  }

  function cancelPicker(): void {
    pickerMode = null;
  }

  function panelHoldsFocus(panelSelector: string): boolean {
    return document.querySelector(panelSelector)?.contains(document.activeElement) ?? false;
  }

  /** Whether focus sits on the body, as it does after a focused button inside a panel is disabled. */
  function isFocusOnBody(): boolean {
    return document.activeElement === null || document.activeElement === document.body;
  }

  function isPanelOpen(panel: PanelId): boolean {
    switch (panel) {
      case 'chat':
        return isChatOpen;
      case 'board':
        return isBoardShown();
      case 'settings':
        return isSettingsShown();
    }
  }

  function closePanel(panel: PanelId): void {
    switch (panel) {
      case 'chat':
        closeChat();
        return;
      case 'board':
      case 'settings':
        closePage();
        return;
    }
  }

  function panelContaining(node: EventTarget | null): PanelId | null {
    if (!(node instanceof Element)) {
      return null;
    }
    return PANEL_IDS.find((panel) => node.closest(PANEL_SELECTORS[panel]) !== null) ?? null;
  }

  /** Where focus is now, remembered by a panel that is opening. */
  function focusOrigin(): PanelOrigin<PanelId, HTMLElement> {
    const element = document.activeElement;
    if (!(element instanceof HTMLElement) || element === document.body) {
      return { kind: 'other' };
    }
    const panel = panelContaining(element);
    if (panel !== null) {
      return { kind: 'panel', panel, element };
    }
    const isSidebarRow =
      (sidebarElement?.contains(element) ?? false) && element.closest('[data-window-id]') !== null;
    return isSidebarRow || element.closest('.terminal-pane') !== null
      ? { kind: 'carried' }
      : { kind: 'other' };
  }

  /** What a panel that is opening remembers: where focus is and the window it would return to. */
  function panelOpening(): {
    origin: PanelOrigin<PanelId, HTMLElement>;
    currentWindowId: string | null;
  } {
    return { origin: focusOrigin(), currentWindowId: currentWindowNow()?.windowId ?? null };
  }

  function notePanelFocus(event: FocusEvent): void {
    const panel = panelContaining(event.target);
    if (panel !== null) {
      lastFocusedPanel = panel;
      recentPanels = [panel, ...recentPanels.filter((open) => open !== panel)];
    } else if (event.target !== document.body) {
      lastFocusedPanel = null;
    }
  }

  /** Forgets `panel`, which has just closed: what it was opened from, and its place in the focus order. */
  function forgetPanel(
    panel: PanelId
  ): { origin: PanelOrigin<PanelId, HTMLElement>; currentWindowId: string | null } | undefined {
    const opened = panelOrigins.get(panel);
    panelOrigins.delete(panel);
    recentPanels = recentPanels.filter((open) => open !== panel);
    if (lastFocusedPanel === panel) {
      lastFocusedPanel = null;
    }
    return opened;
  }

  /**
   * Forgets `panel`, which has just closed, and when `shouldReturnFocus` sends
   * focus back to where the panel was opened from.
   */
  function restoreFocusFrom(panel: PanelId, shouldReturnFocus: boolean): void {
    const opened = forgetPanel(panel);
    if (shouldReturnFocus) {
      pendingFocus.request({
        kind: 'after-panel',
        closing: panel,
        origin: opened?.origin ?? { kind: 'other' },
        currentWindowId: opened?.currentWindowId ?? null,
      });
    }
  }

  /** The window-level capture listener: shortcuts first, then the Escape no panel received. */
  function handleWindowKeydown(event: KeyboardEvent): void {
    shortcutDispatcher.handleKeydown(event);
    const panel = bodyEscapePanel(event, {
      focusOnBody: isFocusOnBody(),
      isModalOpen: hasOpenModal(),
      lastFocusedPanel,
      isOpen: isPanelOpen,
    });
    if (panel !== null) {
      event.preventDefault();
      closePanel(panel);
    }
  }

  // Says nothing when the operation succeeds.
  async function reportIfFailed(summary: UiText, operation: Promise<void>): Promise<void> {
    try {
      await operation;
    } catch (error) {
      reportOperationFailure(summary, error);
    }
  }

  onDestroy(() => {
    removeUnavailableGuard();
    unsubscribeListObservation();
    unsubscribeArrivals();
    unbindAppPalette();
    stopDefaultPaletteSync?.();
    stopLayoutSync();
    stopLaneTracking?.();
    unsubscribeSession?.();
    void framePull?.stop();
    unsubscribeWindowList?.();
    unsubscribeChatChanged?.();
    unsubscribeChatParticipantsChanged?.();
    unsubscribeChatHistoryCleared?.();
    unsubscribePlanChanged?.();
    unsubscribeTicketChanged?.();
    unsubscribeModelChoices?.();
    unsubscribeMcpRegistrationStatus?.();
    unsubscribeMcpRegistrationResult?.();
    for (const windowId of [...get(panes).keys()]) {
      closePane(windowId);
    }
  });

  // Initialize: subscribe to events, load the window list, then pull the
  // pending approvals. The subscription comes first so that nothing the core
  // emits while the list is loading is missed, and the pull comes last so a
  // daemon that is slow to answer cannot delay it.
  async function initialize(): Promise<void> {
    // Set by the first announcement heard: from then on the events carry every
    // later start, so the start-up read of the last one must not overwrite them.
    let isDaemonConnectionHeard = false;
    try {
      unsubscribeSession = await subscribeSession(registry.resolveWindowHandlers, {
        onStatus: (payload) => {
          applyStatusPush(registry, payload);
        },
        onDaemonConnected: (payload) => {
          isDaemonConnectionHeard = true;
          void takeDaemonConnection(payload);
        },
        onBoundaryError: (error) => {
          reportBoundaryNotice('sessionEvent', error);
        },
        onApprovalRequested: (payload) => {
          applyApprovalQueue(approvalQueue.enqueue(approvals, payload.request));
        },
        onApprovalWithdrawn: (payload) => {
          withdrawApproval(payload.request_id, payload.reason);
        },
        onApprovalReset: (payload) => {
          applyApprovalQueue(approvalQueue.reset(approvals, payload.requests));
          noticeState = { ...noticeState, approverRegistrationRefused: false };
          void rereadPushedFacts();
        },
        onApprovalRegistrationRefused: () => {
          noticeState = { ...noticeState, approverRegistrationRefused: true };
        },
        onDaemonRecovery: (payload) => {
          applyRecovery(payload);
        },
        onDaemonCompatibility: (payload) => {
          noticeState = applyCompatibilityUpdate(noticeState, payload);
        },
        onDesktopNoticeActivated: () => {
          takePendingDesktopNotice();
        },
        onDesktopNoticeAvailability: (payload) => {
          applyDesktopNoticeAvailability(payload.availability);
        },
        onGuiPresenceLost: () => {
          readGuiPresence();
        },
      });
    } catch (error) {
      // A subscription that could not be opened must not take the window list
      // down with it: the poll still refreshes the list without events.
      reportBoundaryNotice('sessionEvents', error);
    }
    // A notice clicked before the subscription opened has no event left to announce it.
    takePendingDesktopNotice();
    // Read after the subscription opens, so a change the core emits meanwhile is not lost.
    readDesktopNoticeAvailability();
    readGuiPresence();

    // One receiving loop for the frames of every window, started with the
    // subscription: a frame the core queues before the loop asks is kept.
    framePull = startFramePull({
      pull: (acks) =>
        invokeNextFrames(acks, (error) => {
          reportBoundaryNotice('sessionEvent', error);
        }),
      deliver: (windowId, frame) => registry.resolveWindowHandlers(windowId)?.onFrame(frame),
      onError: (error) => {
        reportBoundaryNotice('sessionEvents', error);
      },
    });

    // Pulled right after the subscription opens: a status the
    // supervisor published before this subscription existed would otherwise
    // be lost, the same reasoning the approval sync pull below follows.
    try {
      const report = await invokeGetRecoveryStatus();
      applyRecovery({ status: report.status, rev: report.rev });
      noticeState = {
        ...applyClientConfigFailure(noticeState, report.config_failure),
        startupEnvFailure: report.startup_env_failure,
      };
    } catch (error) {
      console.error('failed to pull the daemon recovery status:', error);
    }
    // Pulled for the same reason: a change published before the subscription
    // opened would leave the incompatible notice wrong until the next one.
    try {
      noticeState = applyCompatibilityUpdate(noticeState, await invokeGetDaemonCompatibility());
    } catch (error) {
      console.error('failed to pull the daemon compatibility:', error);
    }

    const isListed = await refreshWindowList();
    if (isFocusMode()) {
      // Not the user's choice, so the keyboard stays where it is.
      const first = firstWindowAtStartup(
        windowsInDisplayOrder(sidebarGroups()),
        currentWindowFor({ mode: 'canvas' }, get(registry).windows)
      );
      if (first !== null) {
        selectWindow(first.windowId);
      }
    }
    // After the start-up choice, so a clicked notice's window is the one left in front.
    if (isListed) {
      hearWindowList();
    }

    unsubscribeWindowList = await subscribeWindowList(
      (payload) => {
        void applyWindowList(payload.windows).then(hearWindowList);
      },
      (error) => {
        reportBoundaryNotice('windowList', error);
      }
    );

    unsubscribeChatChanged = await subscribeChatChanged(applyChatChanged, (error) => {
      reportBoundaryNotice('chatChanged', error);
    });

    unsubscribeChatParticipantsChanged = await subscribeChatParticipantsChanged(
      applyChatParticipantsChanged,
      (error) => {
        reportBoundaryNotice('chatChanged', error);
      }
    );

    unsubscribeChatHistoryCleared = await subscribeChatHistoryCleared(
      (payload) => void applyChatHistoryClearedPush(payload),
      (error) => {
        reportBoundaryNotice('chatChanged', error);
      }
    );

    // A dropped plan push leaves the board at most one push behind, and the
    // next push or reopening the panel reads it again.
    unsubscribePlanChanged = await subscribePlanChanged(applyPlanChanged, (error) => {
      console.error('planChanged boundary error:', error);
    });

    // A dropped ticket push leaves the board at most one push behind, and the
    // next push or showing the Tickets tab again reads it.
    unsubscribeTicketChanged = await subscribeTicketChanged(applyTicketChanged, (error) => {
      console.error('ticketChanged boundary error:', error);
    });

    // A dropped model-list push leaves that profile fetching until the
    // request is overdue, which the tab reports with a refresh beside it.
    unsubscribeModelChoices = await listenModelChoices(applyModelChoices, (error) => {
      console.error('modelChoices boundary error:', error);
    });

    // A dropped status push leaves its row checking until the section is shown
    // again; a dropped result push leaves the row operating until then too.
    unsubscribeMcpRegistrationStatus = await listenMcpRegistrationStatus(
      applyMcpRegistrationStatus,
      (error) => {
        console.error('mcpRegistrationStatus boundary error:', error);
      }
    );
    unsubscribeMcpRegistrationResult = await listenMcpRegistrationResult(
      applyMcpRegistrationResult,
      (error) => {
        console.error('mcpRegistrationResult boundary error:', error);
      }
    );

    try {
      const outcome = await invokeSyncApprovals();
      if (outcome.status === 'registered') {
        applyApprovalQueue(approvalQueue.merge(approvals, outcome.pending));
        noticeState = { ...noticeState, approverRegistrationRefused: false };
      } else {
        noticeState = { ...noticeState, approverRegistrationRefused: true };
      }
    } catch (error) {
      // Keeping whatever the events already delivered: with no daemon to pull
      // from, the poll's own registration emits the list once one is running.
      console.error('failed to pull the pending approvals:', error);
    }

    // Last, since a start may have been announced before the subscription opened.
    // A failed pull is not "none announced": a start is told only once, so its facts are read.
    let announced: DaemonConnectedPayload | null = null;
    let isAnnouncementUnknown = false;
    try {
      announced = await invokeGetDaemonConnection();
    } catch (error) {
      console.error('failed to pull the daemon connection:', error);
      isAnnouncementUnknown = true;
    }
    if (!isDaemonConnectionHeard) {
      if (isAnnouncementUnknown) {
        await rereadDaemonStart();
      } else if (announced !== null) {
        await takeDaemonConnection(announced);
      }
    }

    // Unconditional: the core learns this shell's totals even when nothing
    // moved while starting.
    sendAttentionSummary(get(registry), approvals, true);
  }

  /**
   * Loads the external keymap into the keymap store, which combines it with
   * the built-in defaults. No key press reaches an action yet. Each
   * entry of an old chord-to-action table counts as discarded.
   *
   * A missing file is the normal way of running on the defaults, so it is the
   * one outcome that stays silent.
   */
  async function loadKeymap(): Promise<void> {
    try {
      const loaded = await invokeLoadKeymap();
      keymapLoadStatus = { kind: 'loaded', result: loaded };
      if (loaded.failure !== undefined && loaded.failure !== 'not_found') {
        noticeState = { ...noticeState, keymapNotice: banners.keymapLoadFailed };
        return;
      }
      const { discarded } = keymapStore.load(loaded);
      if (discarded > 0) {
        noticeState = { ...noticeState, keymapNotice: describeDiscardedKeymapEntries(discarded) };
      }
    } catch (error) {
      console.error('failed to load keymap:', error);
      keymapLoadStatus = { kind: 'rejected' };
      noticeState = { ...noticeState, keymapNotice: banners.keymapLoadFailed };
    }
  }

  /** Asks which keymap.toml this instance reads, so the Keyboard section can name it. */
  async function loadKeymapFilePath(): Promise<void> {
    try {
      keymapFilePath = await invokeKeymapFilePath();
    } catch (error) {
      console.error('failed to read the keymap file path:', error);
    }
  }

  /** Asks which themes.toml this instance reads, so the Appearance section can name it. */
  async function loadThemesFilePath(): Promise<void> {
    try {
      themesFilePath = await invokeThemesFilePath();
    } catch (error) {
      console.error('failed to read the themes file path:', error);
    }
  }

  /**
   * Loads the user's themes and hands them to the store, once at startup.
   * A missing, unreadable or malformed file is reported through
   * the result, so only a reply that fails validation lands in the catch.
   */
  async function loadThemes(): Promise<void> {
    try {
      themeStore.loadUserThemes(await invokeLoadThemes());
    } catch (error) {
      reportBoundaryNotice('themes', error);
    }
  }

  /**
   * Refreshes the detection definition names the dropdown offers: once after
   * startup and again whenever the dropdown takes focus, so a definition added
   * while the application runs shows up without a restart.
   *
   * Both ways of failing -- a reply that fails validation and a daemon that
   * could not read its detection directory -- keep the previous list
   * and surface inside the dialog, carrying the daemon's own diagnosis.
   */
  async function loadDetections(): Promise<void> {
    try {
      const result = await invokeListDetections();
      if (result.warning !== null) {
        detectionListWarning = describeBoundaryNotice({
          operation: 'detectionsRefresh',
          detail: result.warning,
        });
        return;
      }
      detectionListWarning = null;
      detectionNames = result.names;
    } catch (error) {
      logBoundaryFailure('detectionsList', error);
      detectionListWarning = commandFailureLine(error, () =>
        describeBoundaryNotice({ operation: 'detectionsList', detail: error })
      );
    }
  }

  /**
   * Refreshes the launch profiles the dropdown offers: once after startup and
   * again whenever the dropdown takes focus, so a profile file added while
   * the application runs shows up without a restart.
   *
   * Both ways of failing -- a reply that fails validation and a daemon that
   * reported why it had to exclude something -- surface inside the dialog,
   * the same shape `loadDetections` has. A warning does not discard what did
   * come back: the daemon reports one line per excluded file, so a single bad
   * file must not cost the user the rest of the list. An empty list degrades
   * the field to Custom on its own.
   *
   * The list is taken as the daemon sent it, unavailable entries included:
   * the dialog is what shows them as disabled with their reason. It is
   * ordered by display name here, because that is the order the field offers
   * them in, and the dialog renders the list it is handed.
   *
   * Resolves to the list it loaded, or `null` when the enumeration failed.
   */
  async function loadProfiles(): Promise<ProfileOption[] | null> {
    try {
      const result = await invokeListProfiles();
      if (result.warnings.length > 0) {
        profileListWarning = describeBoundaryNotice({
          operation: 'profilesIncomplete',
          detail: result.warnings,
        });
      } else {
        profileListWarning = null;
      }
      const loaded = result.profiles
        .slice()
        .sort((left, right) => left.displayName.localeCompare(right.displayName));
      profileOptions = loaded;
      settleProfileDrafts(loaded);
      return loaded;
    } catch (error) {
      logBoundaryFailure('profilesList', error);
      profileListWarning = commandFailureLine(error, () =>
        describeBoundaryNotice({ operation: 'profilesList', detail: error })
      );
      return null;
    }
  }

  /**
   * The select carries theme names as its option values. A user theme can
   * never take a built-in name, so the name alone tells the two selection
   * forms apart.
   */
  function toAppThemeSelection(value: string): AppThemeSelection {
    return isBuiltInSelection(value) ? value : { named: value };
  }

  function fromAppThemeSelection(selection: AppThemeSelection): string {
    return typeof selection === 'string' ? selection : selection.named;
  }

  function chooseAppTheme(value: string): void {
    themeStore.select(toAppThemeSelection(value));
  }

  /**
   * Surfaces a boundary validation failure application-wide. It cannot be
   * shown on the window it came from: the payload failed validation, so its
   * `window_id` is not trustworthy enough to attribute the failure to a pane.
   */
  function reportBoundaryNotice(operation: BoundaryOperation, detail: unknown): void {
    logBoundaryFailure(operation, detail);
    noticeState = { ...noticeState, boundaryNotice: describeBoundaryNotice({ operation, detail }) };
  }

  /**
   * The one place that logs a boundary failure to the console.
   */
  function logBoundaryFailure(operation: BoundaryOperation, detail: unknown): void {
    console.error(`${operation} boundary error:`, detail);
  }

  /** Records one thing that happened, numbered from the counter the feed numbers from. */
  function recordEvent(event: NewEvent): void {
    const next = appendEvent(eventLog, noticeMemory, event, describeEventTime(new Date()));
    eventLog = next.log;
    noticeMemory = next.memory;
  }

  /** Records an event that reports an action that did not go through. */
  function recordFailure(key: FailureEventKey, text: NoticeText): void {
    recordEvent(failureEvent(key, text));
  }

  /** Folds a recovery status change in; recovery reaching the daemon again is an event. */
  function applyRecovery(update: DaemonRecoveryUpdate): void {
    const before = noticeState.daemonRecovery;
    noticeState = applyRecoveryUpdate(noticeState, update);
    const reconnected = daemonReconnectedEvent(before, noticeState.daemonRecovery);
    if (reconnected !== null) {
      recordEvent(reconnected);
    }
  }

  /**
   * Records a refused window operation. Operations started here are not put to
   * a human approver -- this GUI is the approver -- so a refusal is a real
   * failure, including the one the core reports on its own when approver
   * registration has not succeeded yet (`ApproverNotRegistered`).
   */
  function reportOperationFailure(summary: UiText, error: unknown): void {
    console.error(summary, error);
    recordFailure(
      'operation-failure',
      commandFailureLine(error, () => describeOperationFailure(summary, error))
    );
  }

  /** @returns whether the list arrived and was applied. */
  async function refreshWindowList(): Promise<boolean> {
    try {
      await applyWindowList(await invokeListWindows());
      return true;
    } catch (error) {
      console.error('failed to list windows:', error);
      return false;
    }
  }

  /** Bridges the registry's mutators to the shape `applyLayoutSteps` drives. */
  function buildLayoutTarget(): LayoutTarget {
    return {
      setWindowPosition: registry.setWindowPosition,
      setWindowSize: registry.setWindowSize,
      setWindowMinimized: registry.setWindowMinimized,
      bringWindowToFront: registry.bringWindowToFront,
      setWindowMaximized: registry.setWindowMaximized,
      moveTab: registry.moveTab,
    };
  }

  /**
   * Fetches the restore candidates, which a daemon start decides. A failure
   * keeps what was read last and records `banners.restoreLoadFailed`.
   */
  async function loadRestoreCandidates(): Promise<void> {
    try {
      const result = await invokeListRestoreCandidates();
      restoreCandidates = result.candidates;
      restoreTakenAtEpochS = result.takenAtEpochS;
    } catch (error) {
      console.error('failed to list restore candidates:', error);
      recordFailure(
        'restore-load-failed',
        commandFailureLine(error, () => banners.restoreLoadFailed)
      );
      return;
    }
    // A position counts among the rows of this read, so a choice made against
    // an earlier read would land on another candidate.
    restoreSelectionOverrides.clear();
    if (isRestoreDialogOpen) {
      restoreSelection = defaultSelection(restoreCandidates, restoreOpenWindows);
    }
  }

  /**
   * Reads what belongs to one daemon start and is pushed neither again to a
   * new connection nor across a restart: the health, the profiles' usability,
   * the rooms and plans with their badges, and the restore candidates.
   * Sequential, so the reads do not compete for the one control connection.
   */
  async function rereadDaemonFactsOnce(): Promise<void> {
    try {
      const problems = await invokeGetDaemonHealth();
      noticeState = { ...noticeState, daemonHealthNotices: daemonProblemNotices(problems) };
    } catch (error) {
      console.error('failed to pull the daemon health:', error);
    }
    await loadProfiles();
    await refreshChatRooms();
    await refreshPlanList();
    await loadRestoreCandidates();
  }

  const rereadDaemonStart = serializeRefresh(rereadDaemonFactsOnce);

  /**
   * Reads again what pushes keep current. Pushes reach a registered connection
   * only, so whatever changed while the control connection was down, on this
   * daemon start or another, was never pushed here.
   */
  async function rereadPushedFactsOnce(): Promise<void> {
    await refreshPlanList();
    const shownPlanId = isBoardShown() ? selectedPlanId : null;
    await Promise.all([
      readPlansToSettle(plansToSettle({ kind: 'resubscribed' }, planDrafts)),
      shownPlanId === null ? Promise.resolve() : readPlan(shownPlanId),
      refreshOpenFlow(),
      // Settles once the board of the workspace shown is read, even if the list fails.
      isBoardShown() && plansTab === 'tickets' ? readTicketWorkspaces() : Promise.resolve(),
      rereadChatAfterResubscribe(),
    ]);
  }

  const rereadPushedFacts = serializeRefresh(rereadPushedFactsOnce);

  /**
   * Takes in one announced daemon start: its spawn warning replaces the last
   * start's, and the facts of a start this build can use are read again (an
   * incompatible one refuses every read). Whether the start is usable is used
   * here and not kept: whether the connection is usable now is told by the
   * compatibility changes alone, which also say when it stops being so.
   */
  function takeDaemonConnection(connection: DaemonConnectedPayload): Promise<void> {
    noticeState = { ...noticeState, daemonSpawnNotice: connection.spawn_warning };
    return connection.compatible ? rereadDaemonStart() : Promise.resolve();
  }

  /**
   * Recomputes the default selection against the window set as it is right
   * now -- a window opened since the candidates were fetched must
   * already show as "already open" the first time the dialog appears -- and
   * then re-applies the per-candidate overrides, so an untouched candidate
   * follows the fresh default while a touched one keeps its own value.
   */
  function openRestoreDialog(): void {
    restoreSelection = applySelectionOverrides(
      defaultSelection(restoreCandidates, restoreOpenWindows),
      restoreSelectionOverrides
    );
    isRestoreDialogOpen = true;
  }

  function closeRestoreDialog(): void {
    isRestoreDialogOpen = false;
  }

  function dismissReopenOffer(): void {
    noticeState = dismissNotice(noticeState, 'reopen-offer');
  }

  function toggleRestoreSelection(position: number): void {
    const isChecked = !restoreSelection.has(position);
    restoreSelectionOverrides.set(position, isChecked);
    restoreSelection = applySelectionOverrides(restoreSelection, new Map([[position, isChecked]]));
  }

  function selectAllRestoreCandidates(): void {
    for (const candidate of restoreCandidates) {
      restoreSelectionOverrides.set(candidate.position, true);
    }
    restoreSelection = new Set(restoreCandidates.map((candidate) => candidate.position));
  }

  function clearAllRestoreCandidates(): void {
    for (const candidate of restoreCandidates) {
      restoreSelectionOverrides.set(candidate.position, false);
    }
    restoreSelection = new Set();
  }

  /**
   * Opens every checked candidate (position order) and applies its layout.
   * A candidate that fails to open is skipped, so
   * one refusal does not abandon the rest.
   */
  /**
   * Opens one restore launch: a profile carries no argv of its own, so it is
   * expanded server-side, the same way {@link handleOpenWindow}'s `'profile'`
   * branch does; a saved argv carries its own detection definition and
   * vendor badge, so those come back the way the window went instead of
   * falling back to generic detection.
   */
  async function invokeRestoreLaunch(launch: RestoreLaunch): Promise<OpenWindowResult> {
    if (launch.kind === 'profile') {
      return invokeOpenWindow({
        command: [],
        cwd: launch.cwd,
        name: launch.name,
        profile: launch.profile,
        model: launch.model ?? undefined,
        effort: launch.effort ?? undefined,
        onNameTaken: launch.onNameTaken,
      });
    }
    return invokeOpenWindow({
      command: launch.command,
      cwd: launch.cwd,
      name: launch.name,
      detection: launch.detection ?? undefined,
      vendor: launch.vendor ?? undefined,
      onNameTaken: launch.onNameTaken,
    });
  }

  async function handleRestoreSelected(): Promise<void> {
    const selected = restoreCandidates
      .filter((candidate) => restoreSelection.has(candidate.position))
      .sort((a, b) => a.position - b.position);
    isRestoreDialogOpen = false;
    dismissReopenOffer();

    const { opened, failed } = await restoreSelected(selected, invokeRestoreLaunch);
    for (const { name, failure } of failed) {
      console.error('failed to restore window:', name, failure);
    }
    const targets: LayoutApplicationTarget[] = opened.map(({ candidate, windowId }) => ({
      windowId,
      position: candidate.position,
      layout: candidate.layout,
    }));
    await refreshWindowList();
    applyLayoutSteps(buildLayoutTarget(), planLayoutApplication(targets, get(registry).tabOrder));
    returnFocusIfLost();
    const notice = restoreNoticeForFailures(failed);
    if (notice !== null) {
      recordFailure('restore-not-restored', notice);
    }
  }

  /** Brings the panes in line with one window-list snapshot; exited windows are retired, never opened. */
  async function applyWindowList(windows: WindowInfo[]): Promise<void> {
    const liveWindows: WindowInfo[] = [];
    for (const info of windows) {
      if (applyListedWindow(registry, info)) {
        liveWindows.push(info);
      }
    }
    const livePaneIds = [...get(panes).keys()];
    const plan = await syncWindows(
      liveWindows.map((info) => info.window_id),
      livePaneIds,
      {
        openPane,
        closePane,
        onError: (windowId, error) => {
          console.error(`failed to open pane for ${windowId}:`, error);
        },
      }
    );
    // Only the panes this snapshot just opened get their daemon-held layout
    // back; a live one keeps whatever the user is doing with it.
    const targets = layoutTargetsForOpened(liveWindows, plan.toOpen);
    if (targets.length > 0) {
      applyLayoutSteps(
        buildLayoutTarget(),
        layoutStepsForSnapshot(targets, get(registry).tabOrder, livePaneIds.length === 0)
      );
    }
    placePendingWindows();
    // Participant counts are derived from the window registry, so opening or
    // closing a window moves the room list with no chat push behind it; only
    // the open panel shows those counts.
    if (isChatOpen) {
      void refreshChatRooms();
    }
    // Forgets the collapsed state of any room that no longer holds a window.
    collapsedRooms.prune(roomIdsOf(get(registry).windows));
  }

  /**
   * Keeps `area` on the measured size of the float area: the layout functions
   * take the area as an argument and never measure the DOM themselves.
   */
  function trackFloatArea(element: HTMLElement): { destroy: () => void } {
    const measure = (): void => {
      applyArea({ width: element.clientWidth, height: element.clientHeight });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return {
      destroy: () => {
        observer.disconnect();
      },
    };
  }

  /**
   * Keeps `laneFit` on how many cards the lane fits. The sizes are read from
   * the lane's computed style, so the stylesheet stays their one source.
   */
  function trackLane(element: HTMLElement | undefined): void {
    stopLaneTracking?.();
    stopLaneTracking = null;
    if (element === undefined) {
      laneFit = null;
      return;
    }
    const measure = (): void => {
      const next = measureLane(element);
      if (next?.all !== laneFit?.all || next?.withMore !== laneFit?.withMore) {
        laneFit = next;
      }
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    stopLaneTracking = () => {
      observer.disconnect();
    };
  }

  // A lane with no width has not been laid out yet, so how many cards it fits is not known.
  function measureLane(element: HTMLElement): LaneCapacity | null {
    const style = getComputedStyle(element);
    const px = (property: string): number => Number.parseFloat(style.getPropertyValue(property));
    const metrics: LaneMetrics = {
      card: px('--lane-card-width'),
      gap: px('--lane-gap'),
      padding: px('--lane-padding-inline'),
      chip: px('--lane-chip-width'),
    };
    const readable = Object.values(metrics).every((value) => Number.isFinite(value) && value >= 0);
    return element.clientWidth > 0 && readable && metrics.card > 0
      ? laneCapacity(element.clientWidth, metrics)
      : null;
  }

  function applyArea(next: Size): void {
    if (next.width === area.width && next.height === area.height) {
      return;
    }
    // Only the area changes: each float window fits the rect the user placed
    // into it as it renders, so a smaller area never overwrites that rect.
    area = next;
    placePendingWindows();
  }

  /**
   * A zero-sized area means the float area has not been laid out, not that it
   * is tiny: clamping to it would collapse every window onto the origin.
   */
  function isMeasurable(size: Size): boolean {
    return size.width > 0 && size.height > 0;
  }

  /**
   * Gives every window that has never been placed a cascade rectangle, one at
   * a time: `cascadeRect` (`layout/float-layout.ts`) offsets by the number of
   * windows already placed, so that count is re-read for each of them and
   * restoring a session does not stack all of its windows on one spot.
   */
  function placePendingWindows(): void {
    if (!isMeasurable(area)) {
      return;
    }
    const pending = get(registry)
      .windows.filter((entry) => entry.display.position === null)
      .map((entry) => entry.windowId);
    for (const windowId of pending) {
      const placed = get(registry).windows.filter(
        (entry) => entry.display.position !== null
      ).length;
      const rect = cascadeRect(area, placed);
      registry.setWindowPosition(windowId, rect.position);
      registry.setWindowSize(windowId, rect.size);
    }
  }

  /**
   * Measures the work area for tiling. Shared by `handleArrangeWindows` and the per-room tile
   * action, so the measurement is not taken twice.
   */
  function measureTileArea(): Size | null {
    if (mainContentElement === undefined) {
      return null;
    }
    const rect = mainContentElement.getBoundingClientRect();
    return { width: rect.width, height: rect.height };
  }

  /** Tiles every open window over the main content area, unless the Tile control would refuse. */
  function handleArrangeWindows(): void {
    if (!availabilityOf('tile-windows').ok) {
      return;
    }
    const area = measureTileArea();
    if (area === null) {
      return;
    }
    registry.arrangeWindows(area);
  }

  /**
   * Creates the pane of one window. The pane runs the attach handshake from
   * its own `onMount`, so waiting for the render is what keeps the windows
   * attaching in the daemon's list order.
   */
  async function openPane(windowId: string): Promise<void> {
    if (get(panes).has(windowId)) {
      return;
    }
    const sessionStore = createWindowSessionStore();
    const controller = new SessionController(windowId, sessionStore);
    panes.update((current) => new Map(current).set(windowId, { controller, sessionStore }));
    registry.registerWindowHandlers(windowId, controller.eventHandlers());
    await tick();
  }

  function closePane(windowId: string): void {
    const pane = get(panes).get(windowId);
    if (pane === undefined) {
      return;
    }
    // The window leaves the render source (renderedPanes) before its pane is
    // torn down, so no flush can observe a windowId with no pane behind it.
    registry.closeWindow(windowId);
    pane.controller.dispose();
    panes.update((current) => {
      const next = new Map(current);
      next.delete(windowId);
      return next;
    });
  }

  /**
   * Opens the window the dialog submitted. A refusal is left to propagate:
   * the dialog is where the rejected input still is, so that is where it is
   * shown, and the dialog stays open on it.
   */
  async function handleOpenWindow(input: OpenWindowSubmission): Promise<void> {
    noticeState = { ...noticeState, detectionWarning: null };
    // A blank detection definition is left out of the call: the core tells
    // "not provided" apart from an empty value, and validates both. One call
    // per branch: a profile carries its own command, detection definition and
    // vendor, and the core refuses any of those sent beside it.
    let opened: OpenWindowResult;
    try {
      if (input.kind === 'custom') {
        opened = await invokeOpenWindow({
          command: input.tokens,
          cwd: input.cwd,
          name: input.name,
          detection: detectionInput.trim() || undefined,
        });
      } else if (input.kind === 'profile') {
        opened = await invokeOpenWindow({
          command: [],
          cwd: input.cwd,
          name: input.name,
          profile: input.profile,
          model: input.model,
          effort: input.effort,
        });
      } else {
        // Fail closed: a submission kind this function does not know opens
        // nothing rather than an approximation of it.
        isAddDialogOpen = false;
        return;
      }
    } catch (failed) {
      // A refusal can make the remembered directory not worth offering again.
      // The refusal itself still reaches the dialog, which stays open on it.
      if (shouldDropRememberedCwd(commandFailureOf(failed))) {
        profileMemory.dropCwd();
      }
      throw failed;
    }
    const { windowId, detectionWarning: warning } = opened;
    // The window is open either way; a warning only says its status will
    // stay `Unknown` because the definition could not be loaded.
    if (warning !== null) {
      noticeState = { ...noticeState, detectionWarning: describeDetectionWarning(warning) };
    }
    // The pane is created from the window list, the same path the core's
    // poll takes, so opening twice cannot produce two panes for one window.
    await refreshWindowList();
    // The user opened it, so go to it and let the keyboard follow.
    if (get(registry).windows.some((entry) => entry.windowId === windowId)) {
      dispatchShell({ type: 'openedByUser', windowId });
    }
    // What opened is what the dialog offers next time; a profile launch also
    // remembers the model/effort it used, keyed by that profile id, so
    // reopening the same profile offers them again. A Custom launch does not
    // remember a profile id (there is none to key the launched options by),
    // but keeps whatever was already remembered for other profiles.
    const remembered = profileMemory.read();
    const next =
      input.kind === 'profile'
        ? withRememberedOption(
            { profileId: input.profile, cwd: input.cwd ?? null, options: remembered.options },
            input.profile,
            { model: input.model ?? null, effort: input.effort ?? null }
          )
        : { profileId: null, cwd: input.cwd ?? null, options: remembered.options };
    profileMemory.write(next);
    detectionInput = '';
    cwdInput = '';
    profileInput = '';
    modelInput = '';
    effortInput = '';
    isAddDialogOpen = false;
  }

  /**
   * Opens the dialog at once on the list at hand, then reloads the profiles
   * once; the answer re-picks the selection only while the user has neither
   * edited nor submitted this opening, so opening never waits on the daemon.
   */
  function openAddDialog(): void {
    addDialogOpening += 1;
    addDialogTouched = false;
    addDialogSubmitted = false;
    applyLaunchChoice(
      offeredProfileOptions,
      initialLaunchChoice(offeredProfileOptions, profileMemory.read().profileId)
    );
    isAddDialogOpen = true;
    void reloadAddDialogProfiles(addDialogOpening);
  }

  /**
   * Selects `profileId` (`''` for Custom) with the working directory that
   * profile declares, else the one used last, else empty, and the model and
   * effort last launched with it.
   */
  function applyLaunchChoice(offered: readonly ProfileOption[], profileId: string): void {
    const remembered = profileMemory.read();
    const profile = offered.find((entry) => entry.id === profileId);
    profileInput = profileId;
    cwdInput = profile?.cwd ?? remembered.cwd ?? '';
    // Custom has no id to look launch-option memory up by.
    const record = profile !== undefined ? remembered.options[profile.id] : undefined;
    modelInput = record?.model ?? '';
    effortInput = record?.effort ?? '';
  }

  async function reloadAddDialogProfiles(opening: number): Promise<void> {
    const loaded = await loadProfiles();
    if (loaded === null) {
      return;
    }
    // Read from the answer, not the derived list, which updates a flush later.
    const offered = offeredProfiles(loaded);
    const next = profileChoiceAfterReload({
      profiles: offered,
      rememberedId: profileMemory.read().profileId,
      selected: profileInput,
      requestedIn: opening,
      openNow: isAddDialogOpen ? addDialogOpening : null,
      touched: addDialogTouched,
      submitted: addDialogSubmitted,
    });
    if (next === null) {
      return;
    }
    const previous = profileInput;
    applyLaunchChoice(offered, next);
    await addWindowDialog?.followReplacedChoice(previous);
  }

  /**
   * Every dismissal reaches here, and dismissing discards what was typed,
   * including the fields held here on the dialog's behalf.
   * A refused submission never gets here: it leaves the dialog open on the
   * input so it can be corrected.
   */
  function closeAddDialog(): void {
    detectionInput = '';
    cwdInput = '';
    profileInput = '';
    modelInput = '';
    effortInput = '';
    isAddDialogOpen = false;
  }

  function handleDetectionChange(value: string): void {
    detectionInput = value;
    addDialogTouched = true;
  }

  function handleProfileChange(value: string): void {
    addDialogTouched = true;
    profileInput = value;
    // Switching to a different profile (or to Custom) loads that profile's
    // own remembered launch options, never the previous selection's.
    const record = profileMemory.read().options[value];
    modelInput = record?.model ?? '';
    effortInput = record?.effort ?? '';
  }

  function handleModelChange(value: string): void {
    modelInput = value;
    addDialogTouched = true;
  }

  function handleEffortChange(value: string): void {
    effortInput = value;
    addDialogTouched = true;
  }

  function handleCwdChange(value: string): void {
    cwdInput = value;
    addDialogTouched = true;
  }

  async function handleBrowse(): Promise<void> {
    try {
      const path = await pickFolder();
      if (path !== null) {
        cwdInput = path;
        addDialogTouched = true;
      }
    } catch (error) {
      // The native picker could not be opened. A refusal and a cancel look
      // the same from here, so the field keeps what the user typed.
      console.error('failed to open folder picker:', error);
    }
  }

  function handleRenameWindow(entry: WindowEntry): void {
    renameDialog = { isOpen: true, entry };
  }

  async function confirmRename(name: string): Promise<void> {
    const opening = renameDialog;
    if (opening.entry !== null) {
      await actions.rename(opening.entry, name);
    }
    // Each opening and each close is a new object, so a rename that outlived
    // its dialog leaves the one opened after it alone.
    if (renameDialog === opening) {
      renameDialog = { ...opening, isOpen: false };
    }
  }

  function cancelRename(): void {
    renameDialog = { ...renameDialog, isOpen: false };
  }

  function runNoticeFeed(
    drafts: NoticeFeedInput['drafts'],
    log: EventLog,
    seen: number,
    calls: NeedsYouToastState,
    prefs: NoticeFeedInput['prefs'],
    modals: number,
    lane: NoticeFeedInput['lane'],
    capacity: NoticeFeedInput['capacity'],
    names: NoticeFeedInput['windowNames'],
    listOpen: boolean
  ): NoticeFeedOutput {
    const input: NoticeFeedInput = {
      drafts,
      log,
      memory: noticeMemory,
      seenThrough: seen,
      needsYou: calls,
      prefs,
      openModalCount: modals,
      lane,
      capacity,
      windowNames: names,
    };
    let output = noticeFeed(input);
    // What arrives while the list is open is in front of the user, so it is seen. The feed is
    // pure, so running it again on the same input with the new mark only moves what the mark decides.
    const listed = Math.max(seen, ...output.center.map((notice) => notice.seq));
    if (listOpen && listed > seen) {
      seenThrough = listed;
      output = noticeFeed({ ...input, seenThrough: listed });
    }
    noticeMemory = output.memory;
    laneState = output.lane.state;
    return output;
  }

  /**
   * The tooltip's line under each card's sentence: for a notice, the detail of the latest notice
   * it holds; for a window call, the place the sidebar lists the window under.
   */
  function secondLinesOf(
    output: NoticeFeedOutput,
    windows: readonly WindowEntry[]
  ): ReadonlyMap<string, NoticeText> {
    const byId = new Map(windows.map((entry) => [entry.windowId, entry]));
    return new Map(
      output.lane.visible.flatMap((item): [string, NoticeText][] => {
        if (item.kind === 'notice') {
          return item.detail === null ? [] : [[item.id, item.detail]];
        }
        const entry = byId.get(item.windowId);
        return entry === undefined ? [] : [[item.id, roomNameOf(entry)]];
      })
    );
  }

  /** A closed, timed-out or pressed card; a window call stays away until its window arrives again. */
  function dismissLaneCard(item: LaneItem): void {
    if (item.kind === 'notice') {
      laneState = dismissLaneNotice(laneState, item.id);
      return;
    }
    const { windows } = get(registry);
    needsYouToasts = stepCallToasts(
      needsYouToasts,
      windows,
      currentWindowFor(workViewOf(get(shell)), windows),
      [],
      item.windowId
    );
  }

  /**
   * A card's body was pressed. A call goes to its window, and the card goes once that is the
   * window looked at; a notice's card goes, since what it opens takes its part over.
   */
  function pressLaneCard(item: LaneItem): void {
    if (item.kind === 'needs-you') {
      goToListedWindowByUser(item.windowId);
      return;
    }
    dismissLaneCard(item);
    if (item.action === null) {
      void showNoticeInCenter(item.titleSeq);
    } else {
      handleNoticeAction(item.action);
    }
  }

  function showWaitingWindows(): void {
    if (needsYouView === null) {
      toggleNeedsYouFilter();
    }
  }

  /**
   * Opens the Notifications list on the row of `initialSeq` (`null` for the list's own first
   * focus); opening marks everything listed so far as seen.
   */
  function openNoticeCenterAt(initialSeq: number | null): void {
    noticeCenterAnchor = notificationsButton?.getBoundingClientRect() ?? null;
    noticeCenterNewerThan = seenThrough;
    noticeCenterInitialSeq = initialSeq;
    seenThrough = Math.max(seenThrough, ...feed.center.map((notice) => notice.seq));
    isNoticeCenterOpen = true;
  }

  /** Opens or closes the Notifications list. */
  function toggleNoticeCenter(): void {
    if (isNoticeCenterOpen) {
      closeNoticeCenter('close-button');
      return;
    }
    openNoticeCenterAt(null);
  }

  function openNoticeCenter(): void {
    if (!isNoticeCenterOpen) {
      openNoticeCenterAt(null);
    }
  }

  /**
   * Opens the Notifications list on one notice's row. An open list is opened again, since the
   * list places its first focus once per opening.
   */
  async function showNoticeInCenter(seq: number | null): Promise<void> {
    // Not `closeNoticeCenter`, which would hand focus back to the bell before the list takes it.
    if (isNoticeCenterOpen) {
      isNoticeCenterOpen = false;
      await tick();
    }
    openNoticeCenterAt(seq);
  }

  /**
   * Closes the Notifications list. Focus goes back to the bell when the list held it, except
   * after a press outside, which put focus where the user pressed.
   */
  function closeNoticeCenter(
    reason: OutsideDismissReason | 'escape' | 'tab' | 'close-button'
  ): void {
    const shouldReturnFocus =
      reason !== 'outside' && (panelHoldsFocus('.notice-center') || isFocusOnBody());
    isNoticeCenterOpen = false;
    if (shouldReturnFocus) {
      notificationsButton?.focus();
    }
  }

  // A modal makes the list behind it unusable; the modal takes focus itself.
  function closeNoticeCenterBehindModal(modals: number): void {
    if (modals > 0) {
      isNoticeCenterOpen = false;
    }
  }

  function dismissListedNotice(notice: Notice): void {
    if (notice.source === 'state') {
      noticeState = dismissNotice(noticeState, notice.key);
    } else {
      eventLog = dismissEvent(eventLog, notice.seq);
    }
  }

  function clearNoticeEvents(): void {
    eventLog = [];
  }

  /** Opens Settings at the heading of its Notifications section, in place of the list. */
  function openNotificationSettings(): void {
    isNoticeCenterOpen = false;
    selectSettingsSection('notifications');
    void openPage('settings')?.all;
    requestView(
      'settings',
      { kind: 'heading', scopes: [settingsSectionScope('notifications')] },
      null
    );
  }

  function handleNoticeAction(action: NoticeAction): void {
    switch (action.labelKey) {
      case 'reconnect':
        void handleReconnect();
        return;
      case 'chooseWindows':
        openRestoreDialog();
        return;
      case 'howToInstall':
        showProfileInSettings(action.profileId);
        return;
    }
  }

  /** Moves focus to the home of the place `scopes` names under the section shown, once it is drawn. */
  function showInSettingsSection(scopes: readonly string[]): void {
    const section = settingsSectionScope(settingsSection);
    requestView(
      'settings',
      { kind: 'heading', scopes: [section] },
      { kind: 'home', scopes: [section, ...scopes] }
    );
  }

  /**
   * Opens Settings at the heading of its Profiles section with `id`'s row
   * open, where its guidance is shown; once the profile list is read, focus
   * moves on to that row if it is still on the heading.
   */
  function showProfileInSettings(id: string): void {
    selectSettingsSection('profiles');
    const reads = openPage('settings');
    if (openProfileDetailId !== id) {
      toggleProfileDetail(id);
    }
    const section = settingsSectionScope('profiles');
    requestView(
      'settings',
      { kind: 'heading', scopes: [section] },
      { kind: 'home', scopes: [section, profileRowScope(id)] },
      reads?.profiles
    );
  }

  /**
   * Asks the supervisor to start the daemon again (exhausted-only action).
   *
   * The command never reports a failed start: whether the daemon came back is
   * answered by the next recovery status, which moves the strip within a tick.
   * The catch below guards the bridge itself, not the start.
   */
  async function handleReconnect(): Promise<void> {
    try {
      await invokeReconnectDaemon();
    } catch (error) {
      console.error('failed to trigger a manual daemon reconnect:', error);
    }
  }

  // Initialize on mount. The enumeration is chained behind the startup
  // sequence so it does not compete with it for the one control connection.
  void initialize().then(() => loadDetections());
  void loadKeymap();
  void loadKeymapFilePath();
  void loadThemesFilePath();
  // After the themes file settles, so the daemon is never sent the state from
  // before it was read.
  let stopDefaultPaletteSync: (() => void) | null = null;
  void loadThemes().then(() => {
    stopDefaultPaletteSync = startDefaultPaletteSync(themeStore, ({ app, vendors }) =>
      invokeSetDefaultPalettes(app, vendors)
    );
  });
</script>

<svelte:window
  on:keydown|capture={handleWindowKeydown}
  on:keyup|capture={shortcutDispatcher.handleKeyup}
  on:focus={() => (appFocused = true)}
  on:blur={() => {
    appFocused = false;
    shortcutDispatcher.handleBlur();
  }}
/>
<svelte:document on:focusin={notePanelFocus} />

<main class="app">
  <NoticeAnnouncer announce={feed.announce} />

  <AlertStrip notices={feed.strip} onAction={handleNoticeAction} />

  <RestoreDialog
    isOpen={isRestoreDialogOpen}
    onCancel={closeRestoreDialog}
    candidates={restoreCandidates}
    openWindows={restoreOpenWindows}
    selected={restoreSelection}
    onToggle={toggleRestoreSelection}
    onSelectAll={selectAllRestoreCandidates}
    onClearAll={clearAllRestoreCandidates}
    onRestore={handleRestoreSelected}
  />

  <div class="layout" use:fitAppMinSize={isChatOpen ? CHAT_DRAWER_WIDTH : null}>
    <AppRail
      windowsSummary={summarizeWindowStatuses($registry.windows)}
      onWindowsSelect={showWindowsByUser}
      {chatNeedsUser}
      onChatToggle={toggleChat}
      onPlansToggle={toggleBoard}
      {isChatOpen}
      surface={$shell.surface}
      hasUnappliedPlans={unappliedPlanIds.size > 0}
      plansAttention={plansAttention(planList)}
      onSettingsToggle={toggleSettings}
      {hasUnsavedSettings}
      notificationsUnseen={feed.unseen}
      isNotificationsOpen={isNoticeCenterOpen}
      onNotificationsToggle={toggleNoticeCenter}
      onNotificationsButton={holdNotificationsButton}
    />

    <NoticeCenter
      isOpen={isNoticeCenterOpen}
      anchor={noticeCenterAnchor}
      keepOpenWithin={notificationsButton}
      notices={feed.center}
      newerThan={noticeCenterNewerThan}
      initialSeq={noticeCenterInitialSeq}
      onAction={handleNoticeAction}
      onDismiss={dismissListedNotice}
      onClear={clearNoticeEvents}
      onOpenSettings={openNotificationSettings}
      onClose={closeNoticeCenter}
    />

    <Navigator
      bind:element={sidebarElement}
      width={sidebarWidth}
      entries={$registry.windows}
      groups={sidebarGroupsNow}
      order={$registry.tabOrder}
      currentWindowId={current?.windowId ?? null}
      workMode={$shell.workMode}
      awaitingPermission={permissionWaiters}
      {needsYouView}
      {roomActions}
      {themeStore}
      onToggleNeedsYou={toggleNeedsYouFilter}
      onSelectWindow={goToWindowByUser}
      onChooseWorkMode={chooseWorkMode}
      {tileAvailability}
      {roomArrangeAvailability}
      onTileWindows={handleArrangeWindows}
      onNewWindow={openAddDialog}
      goToWindowChord={$keymapStore.keys['open-window-picker']}
      platform={keyboardPlatform}
      onGoToWindow={() => void runAction('open-window-picker')}
      onOpenChat={openChatForRoom}
      onRenameWindow={handleRenameWindow}
      onMoveWindow={registry.moveTab}
    />

    <!-- Pointer-only affordance: keyboard resize belongs to the shortcut
         layer, so the divider is not exposed to assistive technology. -->
    <div class="sidebar-resize" aria-hidden="true" use:pointerDrag={sidebarDrag}></div>

    <!-- The Chat drawer narrows the work area beside it instead of covering it. -->
    <div class="work-row">
      <div class="work-surface">
        <!-- Inert while the page covers it: no key, press or reader reaches the windows behind it. -->
        <div
          class="work-surface__windows"
          class:work-surface__windows--covered={isPageShown}
          inert={isPageShown}
        >
          <WorkArea
            bind:element={mainContentElement}
            windows={$registry.windows}
            rendered={renderedPanes}
            {workView}
            currentWindowId={current?.windowId ?? null}
            {area}
            {layout}
            {actions}
            {themeStore}
            trackArea={trackFloatArea}
            onRename={handleRenameWindow}
            ticketChips={windowTicketChips}
            onOpenTicketChip={openTicketFromChip}
            onPressed={(entry: WindowEntry, pressOnControl: boolean) =>
              activateWindow({ byUser: true, target: entry.windowId, pressOnControl })}
            exitedCard={$shell.exitedCard}
            keys={$keymapStore.keys}
            platform={keyboardPlatform}
            reopen={$registry.windows.length === 0 ? restoreOffer : null}
            onNewWindow={openAddDialog}
            onChooseWindows={openRestoreDialog}
            onExitedCardGoTo={() => dispatchShell({ type: 'exitedCardGoTo' })}
          />
        </div>
        {#if isSettingsOpen}
          <SettingsPage
            section={settingsSection}
            onSelectSection={selectSettingsSection}
            onClose={closePage}
            {appThemeValue}
            {appThemeOptions}
            onChooseAppTheme={chooseAppTheme}
            {themesFilePath}
            vendorAssignments={$themeStore.vendorAssignments}
            onCopyText={(text: string) => void copyText(text)}
            {profileOptions}
            {roles}
            {defaultRole}
            onSaveRoles={(next: RoleEntry[], nextDefaultRole: string | null) =>
              void saveRoles(next, nextDefaultRole)}
            {isSavingRoles}
            roleProfileOptions={offeredProfileOptions}
            {profileSaves}
            updateFailure={profileUpdateFailure}
            onSetProfileEnabled={handleSetProfileEnabled}
            {profileDetails}
            {profileDetailActions}
            {shippedModels}
            {modelChoices}
            {modelAliasSaves}
            onSelectModelProfile={selectModelProfile}
            onRefreshModelChoices={refreshModelChoices}
            onSaveModelAliases={(profile: string, aliases: LaunchOptionAlias[]) =>
              void saveModelAliases(profile, aliases)}
            {approvalSettings}
            {approvalNotice}
            {isApprovalReadOnly}
            {isApprovalSaving}
            approvalUpdateFailure={approvalSwitchFailure}
            onSetAutoApprove={handleSetAutoApprove}
            onSetPlanApprovalRequired={handleSetPlanApprovalRequired}
            {integrationsListed}
            {integrationStatuses}
            {integrationRunning}
            {integrationResults}
            integrationsNotice={integrationsNoticeLine}
            {integrationsFailure}
            onRunMcpRegistration={runMcpRegistration}
            keys={$keymapStore.keys}
            platform={keyboardPlatform}
            loadStatus={keymapLoadStatus}
            saveFailure={$keymapStore.saveFailure}
            keyFilePath={keymapFilePath}
            onBeginRecording={shortcutDispatcher.beginRecording}
            onCancelRecording={shortcutDispatcher.cancelRecording}
            onCommit={keymapStore.commit}
            {notificationPreferences}
            {desktopNoticesBlockedReason}
            onSetNotificationPreference={handleSetNotificationPreference}
            drafts={settingsDrafts}
            onPutDraft={putSettingsDraft}
            onDiscardDraft={discardSettingsDraft}
            onShowHome={showInSettingsSection}
          />
        {:else if isBoardOpen}
          <BoardPage
            onClose={closePage}
            activeTab={plansTab}
            plansAttention={plansAttention(planList)}
            onSelectTab={selectPlansTab}
            {planList}
            {selectedPlanId}
            plan={displayedPlan}
            windows={$registry.windows}
            drafts={shownPlanDrafts}
            {unappliedPlanIds}
            {ownerAssignmentFailure}
            onSelectPlan={selectPlan}
            onDeletePlan={(planId: string) => void deletePlan(planId)}
            onPutDraft={putPlanEdit}
            onDiscardDraft={discardPlanEdit}
            onSetTaskAssignment={(
              planId: string,
              taskId: string,
              assignment: TaskAssignment,
              sent: EditorFields
            ) => void setTaskAssignment(planId, taskId, assignment, sent)}
            onClearTaskAssignment={(planId: string, taskId: string) =>
              void clearTaskAssignment(planId, taskId)}
            onSetPlanOwner={(windowId: string) => void setPlanOwner(windowId)}
            onApprovePlan={() => void approvePlan()}
            onGoToWindow={goToListedWindowByUser}
            profileOptions={offeredProfileOptions}
            {ticketWorkspaces}
            selectedTicketWorkspaceId={ticketWorkspaceId}
            ticketMilestones={ticketOverview?.milestones ?? []}
            ticketMilestoneFilter={ticketMilestone}
            {ticketBoard}
            ticketConfig={ticketOverview?.config ?? null}
            keys={$keymapStore.keys}
            platform={keyboardPlatform}
            openFlow={openFlowRef}
            {openTicket}
            {flowTicketReading}
            {flowPlans}
            onSelectTicketWorkspace={selectTicketWorkspace}
            onSelectTicketMilestone={selectTicketMilestone}
            onOpenTicket={openTicketCard}
            onGoToWindowPicker={() => void runAction('open-window-picker')}
            onNewWindow={openAddDialog}
            onCloseTicket={backToTicketBoard}
            onReviewTicketPlan={openTicketPlan}
          />
        {/if}
        <NoticeLane
          lane={feed.lane}
          secondLines={laneSecondLines}
          {timersRunning}
          onPress={pressLaneCard}
          onDismiss={dismissLaneCard}
          onExpire={dismissLaneCard}
          onShowWaiting={showWaitingWindows}
          onShowNotifications={openNoticeCenter}
          onReturnFocus={returnFocusToSurfaceHome}
          bind:element={laneElement}
        />
      </div>
      {#if isChatOpen}
        <ChatDrawer
          room={chatRoomStates.get(currentRoomId) ?? emptyChatRoom(currentRoomId)}
          rooms={[...chatRooms.values()]}
          {currentRoomId}
          onSelectRoom={selectChatRoom}
          onRefreshRooms={refreshChatRooms}
          onClearRoom={(room: NamedChatRoom) => void removeChatRoom('clear_room', room)}
          onDeleteRoom={(room: NamedChatRoom) => void removeChatRoom('delete_room', room)}
          onClose={closeChat}
          onSend={(body: string) => postChat(body, false)}
          onBroadcast={broadcastChat}
          windowStatuses={chatWindowStatuses}
          roomHasWindows={chatRoomHasWindows}
          onShowWindows={showRoomWindows}
        />
      {/if}
    </div>
  </div>
</main>

<AddWindowDialog
  bind:this={addWindowDialog}
  isOpen={isAddDialogOpen}
  onCancel={closeAddDialog}
  warning={detectionListWarning}
  cwdValue={cwdInput}
  onCwdChange={handleCwdChange}
  onBrowse={handleBrowse}
  {isDropTarget}
  {openFolders}
  detectionValue={detectionInput}
  onDetectionChange={handleDetectionChange}
  {detectionOptions}
  onLoadDetections={() => void loadDetections()}
  profileOptions={offeredProfileOptions}
  profileValue={profileInput}
  onProfileChange={handleProfileChange}
  onFieldEdit={() => (addDialogTouched = true)}
  onSubmitAttempt={() => (addDialogSubmitted = true)}
  profileWarning={profileListWarning}
  modelValue={modelInput}
  onModelChange={handleModelChange}
  effortValue={effortInput}
  onEffortChange={handleEffortChange}
  onSubmit={handleOpenWindow}
/>

<ConfirmDialog
  isOpen={confirmDialog.isOpen}
  title={confirmWording.title}
  message={confirmWording.message}
  confirmLabel={confirmWording.confirmLabel}
  operation={confirmDialog.subject.operation}
  subject={confirmDialog.windowId}
  onConfirm={() => closeConfirm(true)}
  onCancel={() => closeConfirm(false)}
/>

<CommandPicker
  bind:this={commandPicker}
  isOpen={pickerMode !== null}
  mode={pickerMode ?? 'windows'}
  windows={pickerWindows}
  currentId={current?.windowId ?? null}
  awaitingPermission={permissionWaiters}
  keys={$keymapStore.keys}
  platform={keyboardPlatform}
  actionVerdict={availabilityOf}
  onChooseWindow={chooseWindowInPicker}
  onChooseAction={chooseActionInPicker}
  onCancel={cancelPicker}
/>

{#if approvalRequest !== null}
  <ApprovalDialog
    isOpen={isApprovalDialogOpen}
    request={approvalRequest}
    isRequesterOpen={isApprovalRequesterOpen}
    awaitingCount={approvalQueue.awaitingAnswerCount(approvals)}
    openedAt={approvalOpenedAt}
    decisionFailure={approvalQueue.decisionFailure(approvals, approvalRequest.request_id)}
    onDecide={decideApproval}
  />
{/if}

<RenameDialog
  isOpen={renameDialog.isOpen}
  title={dialogs.renameTitle}
  label={forms.windowNameLabel}
  initialValue={renameDialog.entry?.name ?? ''}
  subject={renameDialog.entry?.windowId ?? null}
  onConfirm={confirmRename}
  onCancel={cancelRename}
/>

<Tooltip />

<!-- Where tooltips and menus are drawn while no modal dialog is open; one that is
     open has its own host inside it. -->
<div id="overlay-layer"></div>

<style>
  :global(html),
  :global(body) {
    height: 100%;
    margin: 0;
    background-color: var(--bg-canvas);
    color: var(--fg-default);
    font-family: var(--font-family-base);
    font-size: var(--text-lg);
    line-height: var(--line-height-base);
  }

  .app {
    display: flex;
    flex-direction: column;
    height: 100vh;
  }

  .layout {
    display: flex;
    flex: 1 1 auto;
    min-height: 0;
    gap: 0;
  }

  /* The work area and the Chat drawer side by side; the drawer's widest is half of this row. */
  .work-row {
    display: flex;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
  }

  /* The windows over the notice lane: the lane takes its own height, so it covers nothing. */
  .work-surface {
    display: flex;
    flex-direction: column;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
  }

  /* Window z-orders grow with the window count; kept inside their own stack so panels stay above. */
  .work-surface__windows {
    display: flex;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    isolation: isolate;
  }

  /* The Settings page takes its place; the windows count as not on screen meanwhile. */
  .work-surface__windows--covered {
    display: none;
  }

  /* Both the divider and the grab target for the resize, which is why it is
     wider than the hairline it draws. */
  .sidebar-resize {
    flex: 0 0 5px;
    border-left: 1px solid var(--line);
    background-color: var(--bg-raised);
    cursor: ew-resize;
    touch-action: none;
  }

  /* Above every panel; the elements drawn in it set their own order. */
  #overlay-layer {
    position: fixed;
    inset: 0;
    z-index: 100;
    pointer-events: none;
  }

  #overlay-layer > :global(*) {
    pointer-events: auto;
  }
</style>
