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
  import ApprovalDialog from '../components/ApprovalDialog.svelte';
  import ApprovalEnded from '../components/ApprovalEnded.svelte';
  import BoardPage from '../components/BoardPage.svelte';
  import ChatDrawer from '../components/ChatDrawer.svelte';
  import CommandPicker from '../components/CommandPicker.svelte';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import NoticeAnnouncer from '../components/NoticeAnnouncer.svelte';
  import NoticeCenter from '../components/NoticeCenter.svelte';
  import NoticeLane from '../components/NoticeLane.svelte';
  import ContinueDialog from '../components/ContinueDialog.svelte';
  import RenameDialog from '../components/RenameDialog.svelte';
  import RestoreDialog from '../components/RestoreDialog.svelte';
  import SettingsPage from '../components/SettingsPage.svelte';
  import SidebarPlaces from '../components/SidebarPlaces.svelte';
  import SidebarTools from '../components/SidebarTools.svelte';
  import StartForm from '../components/StartForm.svelte';
  import Tooltip from '../components/Tooltip.svelte';
  import type { OutsideDismissReason } from '../components/dismiss-on-outside';
  import { focusSiteOf } from '../components/approval-entry';
  import type { BandFit } from '../components/band-fit';
  import type { Rect } from '../components/menu-position';
  import { domFocusTree, focusRootOf, installFocusKeeper } from '../components/focus-keeper';
  import { focusAsLastInput } from '../components/input-modality';
  import { modalPlaceOf } from '../components/modal-place';
  import { isMenuOpen } from '../components/open-menus';
  import { bodyEscapePanel, closeOnEscape } from '../components/panel-focus';
  import { moveWindows, windowBoxes, type WindowBoxes } from '../components/map-motion';
  import { pointerDrag, type PointerDragOptions } from '../components/pointer-drag';
  import { followPressedControl } from '../components/pressed-control';
  import { installUnavailableGuard } from '../components/unavailable-guard';
  import {
    anyNeedsUser,
    applyChatChangedToRooms,
    applyChatHistoryCleared,
    applyRoomsList,
    chatReloadAfterSeq,
    chatRoomGeneration,
    emptyChatRoom,
    foldChatRead,
    roomAfterRemoval,
    roomDisplayName,
    type ChatHistory,
    type ChatRoomState,
    type NamedChatRoom,
  } from '../chat/chat-store';
  import { describeRoomRemovalFailure, readRefusedForRemovedRoom } from '../chat/room-actions';
  import { FIRST_PAGE, readToLatest } from '../chat/read-to-latest';
  import { serializeRefresh } from '../chat/refresh-serializer';
  import { roomNeedingUser } from '../chat/room-needing-user';
  import { daemonProblemNotices } from '../notices/daemon-health';
  import {
    appendEvent,
    daemonReconnectedEvent,
    dismissEvent,
    failureEvent,
    roleSaveResultEvent,
    windowExitEvent,
    type EventLog,
    type FailureEventKey,
    type NewEvent,
  } from '../notices/event-log';
  import { laneCapacity, type LaneCapacity, type LaneMetrics } from '../notices/lane-capacity';
  import {
    emptyWindowCallState,
    stepWindowCalls,
    windowCallSources,
    type WindowCallState,
  } from '../notices/window-calls';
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
  import {
    invokeContinueWindow,
    invokeGetTranscriptPlace,
    type ContinueRequest,
  } from '../ipc/continue-client';
  import { pickFolder, subscribeFolderDrop } from '../ipc/folder-picker';
  import { newReceipt, receiptText, withWindowList, type Receipt } from '../session/continue-model';
  import { startFramePull, type FramePull } from '../ipc/frame-pull';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import { appThemeOptionsOf } from '../theme/window-theme-options';
  import {
    type ApprovalRequest,
    type ChatChanged,
    type ChatHistoryCleared,
    type ChatPosted,
    type ChatRoomInfo,
    type DaemonConnectedPayload,
    type DesktopNoticeTarget,
    type RestoreEntry,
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
  } from '../ipc/plan-boundary';
  import {
    invokeApprovePlan,
    invokeClearTaskAssignment,
    invokeDeletePlan,
    invokeGetPlan,
    invokeListPlans,
    invokeReadAttachment,
    invokeListRoles,
    invokeMarkPlanSeen,
    invokeSaveRoles,
    invokeSaveRolePrompt,
    invokeGetRole,
    invokeSetPlanOwner,
    invokeSetTaskAssignment,
    subscribePlanChanged,
  } from '../ipc/plan-client';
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
  import {
    invokeListMcpRegistrations,
    invokeRunMcpRegistration,
    listenMcpRegistrationReset,
    listenMcpRegistrationResult,
    listenMcpRegistrationStatus,
  } from '../ipc/mcp-registration-client';
  import {
    createIntegrationsController,
    type IntegrationsState,
  } from '../settings/integrations-controller';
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
  import {
    cascadeRect,
    maximizedRect,
    placedRect,
    type Rect as WindowRect,
    type Size,
  } from '../layout/float-layout';
  import { keptSidebarWidth, shownSidebarWidth, SIDEBAR_WIDTH } from '../layout/sidebar-width';
  import { createStoredWidth, stepStoredWidth, storedWidthRange } from '../layout/stored-width';
  import { CHAT_DRAWER_WIDTH } from '../chat/chat-drawer-width';
  import { roleLaunchValues } from '../profile/launch-profile-choices';
  import { offeredProfiles } from '../profile/offered-profiles';
  import { createLaunchForm, type LaunchForm } from '../profile/launch-form';
  import {
    beginProfileListRead,
    PROFILE_LIST_UNREAD,
    profileListArrived,
    profileListFailed,
    withoutProfileListFailure,
  } from '../profile/profile-list-read';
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
  import { fitAppMinSize, isSidebarStrip, workRowMinWidth } from '../session/app-min-size';
  import {
    approvalCardPlace,
    approvalCardWidths,
    type CardNeeds,
  } from '../session/approval-card-place';
  import {
    NOTHING_ASKED,
    isAskCovered,
    stepApprovalDisplay,
    type ApprovalDisplay,
    type ApprovalDisplayNow,
  } from '../session/approval-display';
  import {
    askedBesideEnded,
    staysAfterEnd,
    type EndedRequest,
    type EndReason,
  } from '../session/approval-ended';
  import { originAfterMove } from '../session/approval-focus';
  import { approvalFactsOf, headlineOf } from '../session/approval-target';
  import type { WithdrawReason } from '../session/approval-types';
  import {
    plansAttention,
    boardOpeningCountsAsLook,
    isSelectedPlanGone,
    planReloadFor,
    reviewMarksOf,
    shouldMarkPlanSeen,
    shouldMarkPlanSeenFromBadge,
    withRetainedMarks,
    type EditorFields,
    type PlanReload,
  } from '../plans/plan-board-model';
  import { planToOpen } from '../plans/plan-choice';
  import { ownerTicketChip, type WindowTicketChip } from '../plans/owner-ticket-chip';
  import {
    NO_REWRITE,
    assignByUser,
    lookAgainAt,
    lookAtInstruction,
    lookAtPlan,
    lookAtTask,
    pruneSeenPlans,
    rewriteSince,
    type SeenPlans,
  } from '../plans/seen-plans';
  import { createRequestLanes } from '../plans/plan-request-lane';
  import {
    discardPlanDraft,
    draftsWithoutTask,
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
  import type { ReadingSource } from '../plans/reading-pane-model';
  import {
    afterApprovalsRead,
    approvalFailureLine,
    approvalSettingsNotice,
    approvalSwitchBlock,
    approvalToolName,
    changeApproval,
    isApprovalSettingsReadOnly,
    readApprovals,
    type ApprovalSettingsState,
  } from '../settings/approval-settings-model';
  import { integrationRunName, integrationsNotice } from '../settings/integration-settings-model';
  import {
    FIRST_SETTINGS_SECTION,
    settingsSectionScope,
    type SettingsSection,
  } from '../settings/settings-sections';
  import { keyedRows, keyedValues } from '../settings/keyed-rows';
  import {
    chosenRoleIn,
    newWindowRoleOffer,
    ROLES_UNREAD,
    roleDraftRows,
    rolesReadFailed,
    rolesReadSucceeded,
    roleSaveNotices,
    rowsAfterRoleSave,
    saveRoleTable,
    type RolesReadState,
  } from '../plans/roles-editor-model';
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
  import { createFirstWindowList } from '../session/first-window-list';
  import { startLayoutSync } from '../session/layout-sync';
  import { confirmCopy, type ConfirmSubject } from '../session/confirm-target';
  import { pairPanes, type Pane } from '../session/pane-plan';
  import { openFolderCards } from '../session/open-folders';
  import { createAttentionNavigation } from '../session/attention-navigation';
  import {
    currentWindowFor,
    isEveryWindowShown,
    type Page,
    type WorkMode,
  } from '../session/current-window';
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
    canGoBackTo,
    createPendingFocus,
    findFocusPlace,
    isInputTarget,
    resolveFocusRequest,
    resolveViewContinuation,
    sidebarToggleMove,
    windowActivationMove,
    towardAsked,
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
  import { isUserAtForm, openedWindowStep, type OpenedWindowStep } from '../session/opened-window';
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
  import { emptySeenMemory, observeSeenWindows, type LookedAt } from '../session/seen-windows';
  import { SessionController } from '../session/session-controller';
  import { followTakingUp } from '../session/taken-up';
  import { createCollapsedRooms } from '../sidebar/collapsed-rooms';
  import {
    groupByRoom,
    keepRoomOrder,
    roomIdsOf,
    windowIdsOfRoom,
    type RoomGroup,
  } from '../sidebar/room-groups';
  import {
    listedWindows,
    shownSections,
    windowSections,
    type WindowSections,
  } from '../sidebar/window-sections';
  import {
    createWindowActions,
    type ConfirmPort,
    type WindowActions,
  } from '../session/window-actions';
  import { syncWindows } from '../session/window-sync';
  import { waitAt, type Wait } from '../sidebar/lamp';
  import { shownStatuses } from '../shown-status';
  import {
    attentionCount,
    beginAttentionSend,
    emptyArrivalMemory,
    emptyAttentionSendState,
    noteAttentionArrival,
    observeNeedsYouArrivals,
    settleAttentionSend,
  } from '../status-tone';
  import { createWindowSessionStore } from '../stores/session-store';
  import {
    applyListedWindow,
    applyStatusPush,
    cliNameOf,
    createWindowRegistry,
    statusBeganAtMs,
    type WindowEntry,
    type WindowRegistryState,
  } from '../stores/window-registry';
  import { bindPalette } from '../theme/theme-apply';
  import { startDefaultPaletteSync } from '../theme/default-palettes';
  import { isBuiltInSelection, type AppThemeSelection } from '../theme/theme-resolve';
  import { createBrowserThemeDeps, createThemeStore } from '../theme/theme-store';
  import {
    chat,
    continuing,
    dialogs,
    forms,
    errors,
    banners,
    buttons,
    nav,
    describeDetectionWarning,
    describeDiscardedKeymapEntries,
    describeEventTime,
    describeOperationFailure,
    foldedFailureReason,
    plans as plansText,
    settings,
    sidebar,
  } from '../ui-messages';
  import { describeWindowOpenFailure, shouldDropRememberedCwd } from '../window-open-failure-model';
  import Navigator from './Navigator.svelte';
  import MapPage from './MapPage.svelte';
  import WorkArea from './WorkArea.svelte';

  // What was launched last time at this terminal, which is what both forms below open on.
  const profileMemory = createProfileMemory(createBrowserProfileMemoryDeps());

  // The two forms that open a window: the New window dialog, and the first screen's while no window
  // is open. Their values are held here because the options are derived from them, and because
  // `Browse…` and folder drops reach Tauri, which is the shell's side of the boundary.
  const dialogForm = createLaunchForm(profileMemory);
  const startForm = createLaunchForm(profileMemory);
  let isAddDialogOpen = false;
  /** Whether the dialog was opened on what the first screen has chosen. */
  let isDialogFromStart = false;
  let addWindowDialog: { followReplacedChoice: (previous: string) => Promise<void> } | undefined;

  // Folder drag-drop. The subscription only exists while a form can take a folder;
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
  let profileListRead = PROFILE_LIST_UNREAD;

  // The dialog that continues a window's work in another CLI. Each opening is a new object.
  let continueDialog: { source: WindowEntry | null } = { source: null };
  let isContinueDialogOpen = false;
  /** What was opened last from that dialog; followed after it is closed, until it is settled. */
  let continued: { opening: typeof continueDialog; receipt: Receipt } | null = null;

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
  let windowCalls: WindowCallState = emptyWindowCallState();
  // The newest notice the user has seen in the Notifications list.
  let seenThrough = -1;
  // Counted where the modal focus port hears a dialog open and close; a reactive value so the
  // cards held behind a modal come up as soon as the last one closes.
  let openModalCount = 0;
  // Lane card timers stand still while the app is not in front.
  let appFocused = document.hasFocus();
  $: isInFront = !$appHidden && appFocused;
  $: timersRunning = isInFront;
  // Which waiting windows the user has seen and put off; every lamp, count and order reads it.
  let seenMemory = emptySeenMemory();
  // Nobody looks at what yagura happens to show as it comes to the front, until it is taken up.
  let isTakenUp = false;
  // What the user looks at as it was last drawn: one act can change the windows in several steps,
  // and a window that is current only between two of them was looked at by nobody.
  let lookedAt: LookedAt = { currentWindowId: null, isPage: false };
  // How many cards the lane fits, `null` until it has been measured.
  let laneFit: LaneCapacity | null = null;

  let isNoticeCenterOpen = false;
  /** What the Notifications list was opened from. */
  let noticeCenterOrigin: ModalOrigin<PanelId, HTMLElement> | null = null;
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
  /** Measures `area` at once, `null` while there is no float area. */
  let measureFloatArea: (() => void) | null = null;

  // Measured size of what the work area shows, a page included, without the notice lane.
  let workSurface: Size = { width: 0, height: 0 };

  // The work area element tiling measures; `area` tracks the float area inside it.
  let mainContentElement: HTMLElement | undefined;

  // How this machine shows the application, not part of the restored session,
  // so the range, the rounding and the persistence all live in ./layout/stored-width.
  const sidebarWidthStorage = createStoredWidth(SIDEBAR_WIDTH);
  let sidebarWidth = sidebarWidthStorage.load();
  // Narrower than `sidebarWidth` while the windows beside the list need the room.
  let sidebarShownWidth = sidebarWidth;

  /** The shown width as it is laid out now, which an input can ask for before it is drawn. */
  function sidebarShownWidthNow(): number {
    return shownSidebarWidth(sidebarWidth, sidebarElement?.getBoundingClientRect().width ?? null);
  }

  // The drag carries the widths it started from.
  const sidebarDrag: PointerDragOptions<{ kept: number; shown: number }> = {
    start: () => ({ kept: sidebarWidth, shown: sidebarShownWidthNow() }),
    move: ({ kept, shown }, { dx }) => {
      sidebarWidth = keptSidebarWidth(kept, shown, shown + dx);
    },
    end: () => {
      sidebarWidthStorage.save(sidebarWidth);
    },
  };
  const sidebarWidthRange = storedWidthRange(SIDEBAR_WIDTH);

  function handleSidebarHandleKeydown(event: KeyboardEvent): void {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') {
      return;
    }
    event.preventDefault();
    const shown = sidebarShownWidthNow();
    sidebarWidth = keptSidebarWidth(
      sidebarWidth,
      shown,
      stepStoredWidth(SIDEBAR_WIDTH, shown, event.key === 'ArrowRight' ? 'wider' : 'narrower')
    );
    sidebarWidthStorage.save(sidebarWidth);
  }

  // Measured width of the shell's row, `null` until it is drawn.
  let layoutWidth: number | null = null;
  // In a narrow application, sooner while Chat is open, and beside the map, the sidebar is a
  // strip, from which the list opens over the work area.
  $: isStrip = isSidebarStrip(layoutWidth, isChatOpen ? CHAT_DRAWER_WIDTH : null) || isMapOpen;
  let isListOpen = false;
  $: if (!isStrip) {
    isListOpen = false;
  }

  // Which minute of a wait it is shows on screen, so a few seconds late is soon enough.
  const CLOCK_TICK_MS = 5_000;
  let nowMs = Date.now();
  const clock = setInterval(() => {
    nowMs = Date.now();
  }, CLOCK_TICK_MS);
  onDestroy(() => clearInterval(clock));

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
  // the drawer shows, `''` until it first opens.
  // `chatNeedsUser` is the aggregate badge, held apart from both maps
  // because it has to light up from a push while the panel is closed, which
  // is the one case where no page is read.
  type PanelId = 'chat' | Page;
  const PANEL_IDS: readonly PanelId[] = ['chat', 'map', 'board', 'settings'];
  const PANEL_SELECTORS: Readonly<Record<PanelId, string>> = {
    chat: '.chat-drawer',
    map: '.map-page',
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
  // Moves on every open, close and room selection, so an open still reading
  // the rooms can tell that one of them has overtaken it.
  let chatRoomSelections = 0;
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
  // Marks the user was shown this time the page is open; the daemon clears
  // them as soon as the plan is seen, so they are kept here until it closes.
  let retainedMarks: Readonly<Record<string, ReviewMark>> = {};
  // What the user has seen of each plan that waits for approval; it outlives the page, so a plan
  // rewritten while the page is closed is told as well.
  let seenPlans: SeenPlans = new Map();
  $: planRewrite = plan === null ? NO_REWRITE : rewriteSince(seenPlans, plan);
  // What the board shows: the daemon's plan with the retained marks and the marks of what the
  // user has not seen laid over it, so no writer of `plan` has to remember them.
  $: displayedPlan =
    plan === null ? null : withRetainedMarks(plan, { ...retainedMarks, ...planRewrite.marks });
  let planList: PlanSummary[] = [];
  let selectedPlanId: string | null = null;
  // The name of the selected plan once it was deleted under the user's eyes; the board says so
  // until they choose another one.
  let gonePlanTitle: DisplayLine | null = null;
  // The plan the user is deleting: its end is no news to them.
  let planBeingDeleted: string | null = null;
  let boardPage: { stepBack: () => boolean } | undefined;
  let plan: PlanInfo | null = null;
  // Each plan as last read, for how far it is in the list of plans. One that changed since is
  // not kept: the list then has only its size.
  let knownPlans: ReadonlyMap<string, PlanInfo> = new Map();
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
  let rolesRead: RolesReadState = ROLES_UNREAD;
  let unsubscribePlanChanged: (() => void) | null = null;
  // The plan a reference badge is opening until its read ends: while it is set,
  // opening the Board counts nothing, and only that plan can count as seen.
  let badgeOpeningPlanId: string | null = null;

  // Any page covers the windows, so they stop drawing and take no input under it.
  $: isPageShown = $shell.surface !== 'windows';
  $: isMapOpen = $shell.surface === 'map';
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
  let approvalSettings: ApprovalSettingsState = { info: null, failure: null };
  let isApprovalSaving = false;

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

  // The Integrations section: its busy mark, rows and failure line follow what
  // the daemon reports, never a count of events (see the controller).
  const integrations = createIntegrationsController({
    invokeList: invokeListMcpRegistrations,
    invokeRun: invokeRunMcpRegistration,
    listenStatus: (handler) =>
      listenMcpRegistrationStatus(handler, (error) => {
        console.error('mcpRegistrationStatus boundary error:', error);
      }),
    listenResult: (handler) =>
      listenMcpRegistrationResult(handler, (error) => {
        console.error('mcpRegistrationResult boundary error:', error);
      }),
    listenReset: listenMcpRegistrationReset,
    isShown: () => isSettingsShown() && settingsSection === 'integrations',
    initialRequestId: () => window.crypto.getRandomValues(new Uint32Array(1))[0] ?? 0,
  });
  const integrationsState = integrations.state;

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
  $: isApprovalReadOnly = isApprovalSettingsReadOnly(approvalSettings.info);
  $: approvalNotice = approvalSettingsNotice(approvalSettings.info);
  $: integrationsNoticeLine = integrationsNotice($integrationsState.listed);
  $: integrationsFailureLine = integrationsFailureText($integrationsState);

  // Approval queue: the requests the daemon asks this GUI to decide.
  // Each is asked in a band or in the card; the displays hold what those show and since when.
  let approvals = approvalQueue.emptyQueue();
  let bandDisplay = NOTHING_ASKED;
  let cardDisplay = NOTHING_ASKED;
  /** Whether the request `requestId` fits in the band of its window, as last measured. */
  let bandFit: { requestId: string; fit: BandFit } | null = null;
  /** How high the card has to be for the request `requestId`, as last measured. */
  let cardNeeds: { requestId: string; needs: CardNeeds } | null = null;
  // Where the focus was when it moved into what is asked, `null` while the user is elsewhere.
  let approvalOrigin: ModalOrigin<PanelId, HTMLElement> | null = null;
  /** The request the focus came to last, `null` like the above. */
  let askedAtFocus: string | null = null;
  /** The request that ended with the focus on it, until the user leaves it. */
  let ended: EndedRequest | null = null;
  /** Whether the focus goes from it to a terminal. */
  let isEndedOverTerminal = false;
  /** How often the user came back from another application to the button of what is asked. */
  let returnsToAsked = 0;
  // Never set back, unlike the time of day; it runs only while something is asked.
  const APPROVAL_TICK_MS = 1_000;
  let approvalNowMs = performance.now();
  let approvalClock: ReturnType<typeof setInterval> | null = null;
  $: runApprovalClock(approvals.items.length > 0);
  onDestroy(() => {
    runApprovalClock(false);
  });

  function runApprovalClock(isAsked: boolean): void {
    if (isAsked && approvalClock === null) {
      approvalClock = setInterval(() => {
        approvalNowMs = performance.now();
      }, APPROVAL_TICK_MS);
    } else if (!isAsked && approvalClock !== null) {
      clearInterval(approvalClock);
      approvalClock = null;
    }
  }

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
    if (isMapTurn(surfaceBefore, step.state.surface)) {
      void moveWindowsFrom(windowBoxes(document));
    }
    shell.set(step.state);
    if (step.state.surface !== surfaceBefore && surfaceBefore !== 'windows') {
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

  /** Whether the work area turns from the windows to the map or back, where a window stays in view. */
  function isMapTurn(before: Surface, after: Surface): boolean {
    return (before === 'windows' && after === 'map') || (before === 'map' && after === 'windows');
  }

  // Moves on every turn, so that one overtaken by the next starts nothing.
  let mapTurns = 0;

  /** Moves each window from where `before` has it to where the turn under way draws it. */
  async function moveWindowsFrom(before: WindowBoxes): Promise<void> {
    mapTurns += 1;
    const turn = mapTurns;
    await tick();
    // The float area had no size while the map covered it, and its observer tells the new one late.
    measureFloatArea?.();
    await tick();
    // Moving the keyboard scrolls to where the browser finds the tile, so that comes first.
    await pendingFocus.settled();
    if (turn === mapTurns) {
      moveWindows(document, before);
    }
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

  /** Shows `entry` alone where the canvas shows it among the others. */
  function showOnly(entry: WindowEntry): void {
    isListOpen = false;
    actions.goTo(entry);
    chooseWorkMode('focus');
  }

  // The window the map was opened from, `null` for none.
  let mapStartWindowId: string | null = null;

  /**
   * **See all**: shows every window on the map, with the keyboard on the tile of `entry`, else
   * of the window that was on screen. The work area keeps its window for the way back.
   */
  function openMap(entry: WindowEntry | null): void {
    isListOpen = false;
    mapStartWindowId = (entry ?? walkOriginNow())?.windowId ?? null;
    openPage('map');
    requestScreenView('map');
  }

  function toggleMap(): void {
    if (get(shell).surface === 'map') {
      closePage();
      return;
    }
    openMap(null);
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
  // After the guard, so a press it stops is none here.
  const pressedControl = followPressedControl(document);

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
  // A window's vendor is the id of the profile it was opened from.
  let cliNames: ReadonlyMap<string, DisplayLine>;
  $: cliNames = new Map(profileOptions.map(({ id, displayName }) => [id, displayName]));
  // The Role picker lists every role of the table, judged against every listed profile.
  $: roleOffer = newWindowRoleOffer(rolesRead, roles, profileOptions);
  $: dialogForm.settleRole(chosenRoleIn(roleOffer, $dialogForm.role));
  $: detectionOptions = detectionChoices(detectionNames, $dialogForm.detection);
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
  // The lane is an input so a closed or timed-out card runs the feed again; the
  // function writes them back, which a statement reading them could not do itself.
  $: feed = runNoticeFeed(
    noticeDrafts,
    eventLog,
    seenThrough,
    windowCalls,
    notificationPreferences,
    openModalCount,
    laneState,
    laneFit,
    windowNames,
    isNoticeCenterOpen
  );
  $: closeNoticeCenterBehindModal(openModalCount);
  // Recomputed on every registry change so the already-open hint (cwd + name
  // match) tracks which windows are actually open right now.
  $: restoreOpenWindows = $registry.windows.map((entry) => ({ cwd: entry.cwd, name: entry.name }));
  $: appThemeValue = fromAppThemeSelection($themeStore.selection);
  $: appThemeOptions = appThemeOptionsOf($themeStore.userPalettes);

  $: currentRoomName = roomDisplayName(chatRooms.get(currentRoomId), currentRoomId);
  $: confirmWording =
    confirmDialog.subject.operation === 'broadcast'
      ? {
          ...confirmCopy(confirmDialog.subject),
          message: chat.broadcastConfirmRoomMessage(currentRoomName),
        }
      : confirmCopy(confirmDialog.subject);

  // The window being looked at is asked about in place. The band is drawn there first to see
  // whether it fits, and what does not fit is asked in the card; until it is measured, neither
  // place shows the request.
  $: currentId = current?.windowId ?? null;
  $: askedInPlace = approvalQueue.askedIn(approvals, currentId, shownByPlace());
  $: bandRequest = approvalQueue.head(askedInPlace.band);
  // A request that is over keeps its place, and like any other goes to the card for want of a band.
  let endedIn: 'band' | 'card' | null;
  $: endedIn =
    ended === null
      ? null
      : ended.windowId !== null &&
          ended.windowId === currentId &&
          !(bandFit?.requestId === ended.requestId && !bandFit.fit.fits)
        ? 'band'
        : 'card';
  $: bandId = endedIn === 'band' ? ended?.requestId : bandRequest?.request_id;
  $: measuredFit = bandFit?.requestId === bandId ? (bandFit?.fit ?? null) : null;
  $: asked =
    measuredFit?.fits === false
      ? approvalQueue.askedIn(approvals, null, shownByPlace())
      : askedInPlace;
  $: cardRequest = approvalQueue.head(asked.card);
  let currentRect: WindowRect | null;
  $: currentRect =
    current === null
      ? null
      : workView.mode === 'canvas'
        ? placedRect(current.display, area)
        : maximizedRect(area);
  $: cardWidths = approvalCardWidths(workSurface.width);
  $: cardId = endedIn === 'card' ? ended?.requestId : cardRequest?.request_id;
  $: measuredNeeds = cardNeeds?.requestId === cardId ? (cardNeeds?.needs ?? null) : null;
  $: cardPlace = approvalCardPlace(
    workSurface,
    measuredFit?.fits === true && currentRect !== null
      ? {
          position: {
            x: currentRect.position.x,
            y: currentRect.position.y + measuredFit.top,
          },
          size: { width: currentRect.size.width, height: measuredFit.height },
        }
      : null,
    measuredNeeds
  );
  $: isBandReady = measuredFit?.fits === true;
  $: isCardReady = measuredNeeds !== null;
  $: besideEnded =
    endedIn === null
      ? null
      : askedBesideEnded(approvals, asked, endedIn, {
          isOtherReady: endedIn === 'band' ? isCardReady : isBandReady,
          isEndedReady: endedIn === 'band' ? isBandReady : isCardReady,
          haveRoom: !cardPlace.coversBand,
          inView: drawnRequestIds(),
          isInFront: appFocused,
        });
  $: void giveWayTo(besideEnded?.givesWayTo ?? null);
  $: askedNow =
    besideEnded ??
    approvalQueue.askedAtOnce(approvals, asked, {
      isBandReady,
      isCardReady,
      haveRoom: !cardPlace.coversBand,
      inView: drawnRequestIds(),
    });
  $: totalAsked = approvalQueue.awaitingAnswerCount(approvals);
  $: isCovered = isAskCovered({
    openDialogs: openModalCount,
    isPaletteRunning: isPickerRunPending,
    isMenuOpen: $isMenuOpen,
    isNoticeListOpen: isNoticeCenterOpen,
    isWindowListOpen: isListOpen,
  });
  // Coming back to a button counts as a move, as what it answers may have changed meanwhile.
  // The size of the area too, as what changes it can also move the area.
  $: bandSpot = JSON.stringify([area, currentRect, measuredFit?.top, returnsToAsked]);
  // What the work area shows under it does not move it.
  $: cardSpot = JSON.stringify([workSurface, cardPlace.top, cardPlace.width, returnsToAsked]);
  $: syncBandDisplay({
    requestId: askedNow.band.isShown ? (bandRequest?.request_id ?? null) : null,
    isCovered,
    place: bandSpot,
  });
  $: syncCardDisplay({
    requestId: askedNow.card.isShown ? (cardRequest?.request_id ?? null) : null,
    isCovered,
    place: cardSpot,
  });
  $: endedSeenAs = isCovered ? null : `${endedIn} ${endedIn === 'band' ? bandSpot : cardSpot}`;
  $: endedCloseLabel = isEndedOverTerminal ? buttons.backToTerminal : buttons.close;
  $: takeFocusToEnded(ended?.requestId, endedIn);
  $: void rereadEndedReturn(ended, $registry.windows, workView);

  $: workView = workViewOf($shell);
  // The window keyboard operations act on; derived so no second record of it can drift.
  $: current = currentWindowFor(workView, $registry.windows);
  // The same as the current window, but for a page: then the one behind it.
  $: walkOriginId = currentWindowFor(windowsViewOf($shell), $registry.windows)?.windowId ?? null;
  $: lookedAt = { currentWindowId: current?.windowId ?? null, isPage: workView.mode === 'page' };
  $: seenMemory = observeSeenWindows(seenMemory, {
    windows: $registry.windows,
    view: lookedAt,
    isUserHere: isInFront && isTakenUp,
  });
  $: ({ seen } = seenMemory);
  // A call goes once its window is the one being looked at, so moving the view re-steps it.
  $: windowCalls = stepCalls(windowCalls, $registry.windows, current);

  // The single source the float-area render loop pairs from: an
  // entry only renders once its pane exists, so no flush can read a pane off
  // an entry that has none.
  $: renderedPanes = pairPanes($registry.windows, $panes);

  // The form for the first window is there while the list is known to be empty and no card of an
  // ended window stands in its place.
  $: isStartFormShown =
    $firstWindowList.kind === 'read' &&
    $registry.windows.length === 0 &&
    $shell.exitedCard === null;
  $: showStartForm(isStartFormShown);
  // The form a dropped folder goes to: the one in front.
  let dropForm: 'dialog' | 'start' | null;
  $: dropForm = isAddDialogOpen
    ? 'dialog'
    : isStartFormShown && !isPageShown && openModalCount === 0
      ? 'start'
      : null;

  // Delegated to a function rather than written inline: a reactive statement
  // that assigns the subscription handle it also reads is an infinite
  // reactive loop as far as Svelte is concerned.
  $: void syncFolderDropSubscription(dropForm !== null);

  async function syncFolderDropSubscription(isWanted: boolean): Promise<void> {
    if (!isWanted) {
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
      if (dropForm !== null) {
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
      if (dropForm !== null) {
        (dropForm === 'dialog' ? dialogForm : startForm).edit({ cwd: signal.path });
      }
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
    chatRoomSelections += 1;
    restoreFocusFrom('chat', shouldReturnFocus);
  }

  async function toggleChat(): Promise<void> {
    if (isChatOpen) {
      closeChat();
    } else {
      await openChat();
    }
  }

  /**
   * Opens the drawer on `chosenRoomId`; left out, on the room whose message to
   * the user is the newest, else on the room shown last or the first listed.
   * The room is decided here only: a message that arrives later moves nothing.
   */
  async function openChat(chosenRoomId?: string): Promise<void> {
    chatRoomSelections += 1;
    const selections = chatRoomSelections;
    isChatOpen = true;
    panelOrigins.set('chat', panelOpening());
    requestScreenView('chat');
    if (chosenRoomId !== undefined) {
      currentRoomId = chosenRoomId;
    }
    // Read on every open: while the drawer is closed, pushes move only the
    // attention flags of `chatRooms`, and participant counts follow the window
    // registry without any push.
    await refreshChatRooms();
    const roomId =
      chosenRoomId ??
      (await roomNeedingUser(chatRooms.values(), (needing) => invokeReadChat(needing))) ??
      (currentRoomId === '' ? [...chatRooms.keys()][0] : currentRoomId);
    // Closed, or a room was chosen, while the rooms were read: that stands.
    if (roomId !== undefined && selections === chatRoomSelections) {
      selectChatRoom(roomId);
    }
  }

  /**
   * Reads the currently selected room (`currentRoomId`) up to its newest message:
   * from `afterSeq`, or left out from where the panel last left off. A room nothing
   * is held of is read from its newest page. Does nothing while no room is selected,
   * and a read of a room that was left or cleared meanwhile is dropped.
   */
  async function refreshChat(afterSeq?: number): Promise<void> {
    const roomId = currentRoomId;
    if (roomId === '') {
      return;
    }
    const generation = chatRoomGeneration(chatRoomGenerations, roomId);
    const heldTo = chatRoomStates.get(roomId)?.nextAfterSeq;
    const read = await readToLatest(
      (after, limit) => invokeReadChat(roomId, after, limit),
      heldTo === undefined ? null : { afterSeq: afterSeq ?? heldTo, heldTo },
      () =>
        roomId === currentRoomId && generation === chatRoomGeneration(chatRoomGenerations, roomId)
    );
    if (read === null) {
      return;
    }
    // Folded into what is held once the read is done, not when it was asked for.
    chatRoomStates = foldChatRead(chatHistory(), roomId, generation, read);
    if (read.failure !== null && !(await giveWayIfRoomRemoved(roomId, read.failure.error))) {
      reportOperationFailure(chat.panelTitle, read.failure.error);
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
   * while it was not the selected room, or while the panel was closed). The
   * newest messages held are read with what follows, as their deliveries may
   * have moved on too.
   */
  function selectChatRoom(roomId: string): void {
    chatRoomSelections += 1;
    currentRoomId = roomId;
    const held = chatRoomStates.get(roomId)?.messages ?? [];
    const rereadFrom = held[Math.max(0, held.length - FIRST_PAGE)];
    void refreshChat(rereadFrom === undefined ? undefined : rereadFrom.seq - 1);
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
    void refreshChat();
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

  /**
   * The sidebar's Board and its shortcut: opens the page at its heading, on the plan
   * `planToOpen` chooses, or closes it.
   */
  async function toggleBoard(): Promise<void> {
    if (isBoardShown()) {
      closePage();
      return;
    }
    const planId = planToOpen(planList, selectedPlanId);
    if (planId !== null && planId !== selectedPlanId) {
      selectPlanToRead(planId);
    }
    const reads = openPage('board');
    requestScreenView('board');
    await reads?.all;
  }

  /**
   * Reads what the Board page shows: pushes are not read while it is closed. The list in hand
   * when the page opened may have missed a plan, so the plan is chosen once more from the new
   * one; from then on only the user changes it.
   * The page opening is a look at the plan shown, except when a badge opens it:
   * the badge counts its own plan once that is read.
   */
  async function readBoardSources(): Promise<void> {
    const opened = selectedPlanId;
    await applyPlanReload({ list: true, roles: true, planId: opened });
    if (!boardOpeningCountsAsLook(badgeOpeningPlanId, isBoardShown())) {
      return;
    }
    const planId = planToOpen(planList, opened);
    if (opened !== null && selectedPlanId === opened && planId !== null && planId !== opened) {
      await showPlan(planId);
    } else {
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

  /** The page the work area shows now, or null while it shows the windows. */
  function shownPage(): Page | null {
    const { surface } = get(shell);
    return surface === 'windows' ? null : surface;
  }

  /**
   * Closes the page that covers the windows at the user's word (Escape, its ✕,
   * its button in the sidebar or the shortcut). Focus goes back to where the page was opened
   * from if the page held it or focus fell to the body; from the map it goes to the window,
   * unless the user is in Chat, whose words must not end up in the window's program.
   */
  function closePage(): void {
    const page = shownPage();
    if (page === null) {
      return;
    }
    if (page === 'map') {
      const staysInChat = panelHoldsFocus(PANEL_SELECTORS.chat);
      isListOpen = false;
      dispatchShell({ type: 'closePage' });
      if (!staysInChat) {
        returnFocusToSurfaceHome();
      }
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
  function pageClosed(page: Page): void {
    forgetPanel(page);
    switch (page) {
      case 'settings':
        profileUpdateFailure = null;
        approvalSettings = { ...approvalSettings, failure: null };
        integrations.pageClosed();
        openProfileDetailId = null;
        profileDetail = null;
        profileDetailFailure = null;
        profileCommandFailure = null;
        modelChoices = new Map();
        latestChoicesRequestIds.clear();
        return;
      case 'board':
        retainedMarks = {};
        ownerAssignmentFailure = null;
        if (gonePlanTitle !== null) {
          gonePlanTitle = null;
          selectedPlanId = null;
        }
        return;
      case 'map':
        return;
    }
  }

  /** The sidebar's Settings and its shortcut: opens the page at its home, or closes it. */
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
  function openPage(page: Page): { profiles?: Promise<unknown>; all: Promise<void> } | null {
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
      case 'map':
        // Drawn from what is pushed at all times, so there is nothing to read.
        return { all: Promise.resolve() };
    }
  }

  async function readSettingsSources(profilesRead: Promise<unknown>): Promise<void> {
    await Promise.all([profilesRead, readRoles()]);
    const before = approvalSettings;
    const read = await readApprovals(invokeGetApprovalSettings);
    if (read.failure !== null) {
      console.error('failed to read approval settings:', read.failure.error);
    }
    approvalSettings = afterApprovalsRead(before, approvalSettings, read);
    await integrations.readList();
  }

  function selectSettingsSection(section: SettingsSection): void {
    settingsSection = section;
    void integrations.readList();
  }

  /** The line the Integrations section shows for its failure, named after the row it concerns. */
  function integrationsFailureText({ failure, listed }: IntegrationsState): UiText | null {
    if (failure === null) {
      return null;
    }
    const { error, key } = failure;
    return commandFailureLine(error, () =>
      describeOperationFailure(
        key === null
          ? settings.integrationsListFailure
          : settings.integrationRunFailure(integrationRunName(listed, key.profile)),
        error
      )
    );
  }

  /** Switches one gated tool's auto-approve on or off from the Permissions section. */
  function handleSetAutoApprove(tool: string, autoApprove: boolean): Promise<void> {
    return savePermission(approvalToolName(tool), () => invokeSetAutoApprove(tool, autoApprove));
  }

  /** Switches the plan-review gate on or off from the Permissions section. */
  function handleSetPlanApprovalRequired(required: boolean): Promise<void> {
    return savePermission(settings.planWithoutReviewName, () =>
      invokeSetPlanApprovalRequired(required)
    );
  }

  /**
   * Carries out the switch of the row `name` in the Permissions section, where every switch shows
   * as saving meanwhile. When it fails, the section shows why, and what is in force as read again.
   */
  async function savePermission(
    name: UiText | DisplayLine,
    change: () => Promise<ApprovalSettingsInfo>
  ): Promise<void> {
    if (approvalSwitchBlock(isApprovalSaving, isApprovalReadOnly) !== null) {
      return;
    }
    isApprovalSaving = true;
    approvalSettings = { ...approvalSettings, failure: null };
    approvalSettings = await changeApproval(name, change, invokeGetApprovalSettings);
    if (approvalSettings.failure !== null) {
      console.error('failed to change an approval setting:', approvalSettings.failure.error);
    }
    isApprovalSaving = false;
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
      const loaded = await loadProfiles();
      // The first screen may stand behind Settings with the CLI that was just switched off chosen.
      if (!enabled && loaded !== null) {
        startForm.settleProfile(offeredProfiles(loaded));
      }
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
    knownPlans = new Map([...knownPlans].filter(([planId]) => planId !== payload.plan_id));
    void refreshPlanList();
    // Issued in this same turn as the board's reads, so the lane folds them into one.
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
    selectPlanToRead(planId);
    return readPlan(planId).then(() => {
      if (selectedPlanId === planId) {
        notePlanViewed();
      }
    });
  }

  /** Selects `planId` and clears what belonged to the plan shown before. */
  function selectPlanToRead(planId: string): void {
    selectedPlanId = planId;
    gonePlanTitle = null;
    plan = null;
    retainedMarks = {};
    ownerAssignmentFailure = null;
  }

  /**
   * Tells the daemon the user has looked at the selected plan's marked
   * tasks, but only when opening it is what "seen" means here:
   * a push re-reading the plan is not a look.
   */
  function notePlanViewed(): void {
    if (!isBoardShown()) {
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
    const sentRows = sent?.rows ?? [];
    isSavingRoles = true;
    let failures: { name: string; error: unknown }[];
    let notices: ReturnType<typeof roleSaveNotices>;
    try {
      const saved = await saveRoleTable(
        { saveRoles: invokeSaveRoles, saveRolePrompt: invokeSaveRolePrompt },
        { table: next, defaultRole: nextDefaultRole, rows: keyedValues(sentRows) }
      );
      ({ roles, default_role: defaultRole } = saved.table);
      rolesRead = rolesReadSucceeded();
      failures = saved.failures;
      notices = roleSaveNotices(saved);
    } catch (error) {
      reportOperationFailure(settings.rolesSection, error);
      // The stored table may differ from the rows on screen; re-read it
      // without a second notification for the same failure.
      await readRoles((readError) =>
        console.error('re-reading the role table after a failed save failed', readError)
      );
      return;
    } finally {
      isSavingRoles = false;
    }
    for (const failure of failures) {
      reportOperationFailure(settings.rolesSection, failure.error);
    }
    for (const notice of notices) {
      recordEvent(roleSaveResultEvent(notice));
    }
    // The saved table is stored: each row is now saved under the name it was sent with,
    // and a prompt that was written is what its field was opened on.
    const now = draftValue(settingsDrafts, rolesDraftKey());
    if (now !== null) {
      settingsDrafts = putDraft(
        settingsDrafts,
        rolesDraftKey(),
        { rows: rowsAfterRoleSave(now.rows, sentRows, failures), defaultRole: now.defaultRole },
        { rows: keyedRows(roleDraftRows(roles)), defaultRole }
      );
    }
    settleRolesDraft();
    // The table decides which assignment each task resolves to, so the shown
    // plan and every plan holding drafts are stale as well; a plan in both is read once.
    await Promise.all([
      applyPlanReload(planReloadFor({ kind: 'roles-saved' }, selectedPlanId)),
      readPlansToSettle(plansToSettle({ kind: 'roles-saved' }, planDrafts)),
    ]);
  }

  async function readRoles(
    onFailure: (error: unknown) => void = (error) => logBoundaryFailure('rolesList', error)
  ): Promise<void> {
    try {
      ({ roles, default_role: defaultRole } = await invokeListRoles());
      rolesRead = rolesReadSucceeded();
      settleRolesDraft();
    } catch (error) {
      rolesRead = rolesReadFailed(
        rolesRead,
        describeBoundaryNotice({ operation: 'rolesList', detail: error })
      );
      onFailure(error);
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

  // The Board page's heading, which is the name of the plan it shows.
  const BOARD_HEADING: FocusPlace = { kind: 'heading', scopes: [] };

  /**
   * An owner window's reference badge: the Board opens on the plan the badge
   * names, with focus on the page's heading, which is that plan's name. The plan is
   * selected and read first, so opening the Board is never counted as a look at
   * the plan shown before; only the badge's plan is counted, once it is read.
   */
  function openPlanFromBadge(chip: WindowTicketChip): void {
    const planId = chip.planId;
    badgeOpeningPlanId = planId;
    selectPlanToRead(planId);
    const opened = isBoardShown() ? null : openPage('board');
    void Promise.all([readPlan(planId), opened?.all]).then(() => {
      if (badgeOpeningPlanId === planId) {
        badgeOpeningPlanId = null;
      }
      if (
        shouldMarkPlanSeenFromBadge({
          badgePlanId: planId,
          selectedPlanId,
          boardShown: isBoardShown(),
          loaded: plan,
        })
      ) {
        void markPlanSeen();
      }
    });
    requestView('board', BOARD_HEADING, null);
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
    const planId = selectedPlanId === null ? planToOpen(planList, null) : null;
    if (planId !== null) {
      selectPlan(planId);
    }
  }

  /** A plan list read: the edits of a plan no longer listed end with it. */
  function takePlanList(list: PlanSummary[]): void {
    planList = list;
    const listed = new Set(list.map((entry) => entry.plan_id));
    planDrafts = prunePlanDrafts(planDrafts, listed);
    seenPlans = pruneSeenPlans(seenPlans, (planId) => listed.has(planId));
    knownPlans = new Map([...knownPlans].filter(([planId]) => listed.has(planId)));
  }

  /**
   * A read of one plan: its edits of a task it no longer has, or now showing
   * the edited value, end; the board takes it only if it is still selected.
   * A plan that waits for approval no more is forgotten as seen: should it wait
   * again, the user looks at it afresh.
   */
  function takePlan(next: PlanInfo): void {
    seenPlans = lookAgainAt(seenPlans, next.plan_id, draftsWithoutTask(planDrafts, next));
    planDrafts = settleReadPlan(planDrafts, next);
    knownPlans = new Map(knownPlans).set(next.plan_id, next);
    if (next.review !== 'pending') {
      seenPlans = pruneSeenPlans(seenPlans, (planId) => planId !== next.plan_id);
    }
    if (selectedPlanId === next.plan_id) {
      if (isBoardShown()) {
        seenPlans = lookAtPlan(seenPlans, next);
      }
      plan = next;
      refreshForPlanWindows(next);
    }
  }

  /**
   * A plan can name a window before the next look at the window list finds it; until then the
   * board would say that window had closed.
   */
  function refreshForPlanWindows(shown: PlanInfo): void {
    const listed = new Set(get(registry).windows.map(({ windowId }) => windowId));
    if (shown.tasks.some(({ window_id: id }) => id !== null && !listed.has(id))) {
      void refreshWindowList();
    }
  }

  /** Reads one plan; the answer is dropped if another plan was selected meanwhile. */
  function readPlan(planId: string): Promise<void> {
    return planRequests.read(planId, (settled) => {
      if (settled.ok) {
        takePlan(settled.value);
        return;
      }
      if (isSelectedPlanGone(selectedPlanId, planId, settled.error)) {
        loseSelectedPlan(planId);
      } else if (selectedPlanId === planId) {
        reportOperationFailure(nav.plans, settled.error);
      }
    });
  }

  /**
   * The selected plan is no more. On the board its name and that it was deleted stay until the
   * user chooses another plan: one put in its place by itself would be taken for it.
   */
  function loseSelectedPlan(planId: string): void {
    if (planId === planBeingDeleted) {
      return;
    }
    const lastTitle =
      plan?.title ?? planList.find((entry) => entry.plan_id === planId)?.title ?? gonePlanTitle;
    plan = null;
    if (isBoardShown() && lastTitle !== null) {
      gonePlanTitle = lastTitle;
      void refreshPlanList();
    } else {
      selectedPlanId = null;
      void readPlanList();
    }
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
    planBeingDeleted = planId;
    try {
      await invokeDeletePlan(planId);
    } catch (error) {
      reportOperationFailure(nav.plans, error);
      planBeingDeleted = null;
      // What was read of the plan meanwhile was not looked at.
      if (selectedPlanId === planId) {
        await readPlan(planId);
      }
      return;
    }
    if (selectedPlanId === planId) {
      const next = planToOpen(
        planList.filter((entry) => entry.plan_id !== planId),
        null
      );
      if (next === null) {
        selectedPlanId = null;
        gonePlanTitle = null;
        plan = null;
      } else {
        void showPlan(next);
      }
    }
    planBeingDeleted = null;
    const read = readPlanList();
    requestView('board', BOARD_HEADING, null);
    await read;
  }

  function lookAtPlanTask(planId: string, taskId: string): void {
    if (plan?.plan_id === planId) {
      seenPlans = lookAtTask(seenPlans, plan, taskId);
    }
  }

  function lookAtPlanInstruction(planId: string, taskId: string, source: ReadingSource): void {
    seenPlans = lookAtInstruction(seenPlans, planId, taskId, source);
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
          seenPlans = assignByUser(seenPlans, settled.value, taskId);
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
          seenPlans = assignByUser(seenPlans, settled.value, taskId);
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

  /** What each place shows; a function, as the statement that asks for it also decides it. */
  function drawnRequestIds(): readonly (string | null)[] {
    return [bandDisplay.drawnId, cardDisplay.drawnId];
  }

  /** The same by place. */
  function shownByPlace(): Record<'band' | 'card', string | null> {
    return { band: bandDisplay.drawnId, card: cardDisplay.drawnId };
  }

  function syncBandDisplay(now: ApprovalDisplayNow): void {
    const before = bandDisplay;
    bandDisplay = stepApprovalDisplay(before, now);
    noteAsked(before, bandDisplay);
  }

  function syncCardDisplay(now: ApprovalDisplayNow): void {
    const before = cardDisplay;
    cardDisplay = stepApprovalDisplay(before, now);
    noteAsked(before, cardDisplay);
  }

  /**
   * Follows one place from one step to the next. The buttons go with the request they were
   * about, however that ended, so the keyboard goes back to where it came from if it was on one
   * of them, unless the user has already sent it elsewhere or to the other request. While that
   * request only waits out of view, the keyboard stays with what is asked; on one that is over it
   * stays until the user leaves that. A request that is drawn, and one the user has seen, is
   * recorded as such.
   */
  function noteAsked(before: ApprovalDisplay, after: ApprovalDisplay): void {
    const isGone = before.drawnId !== null && before.drawnId !== after.drawnId;
    if (isGone && approvalOrigin !== null && ended === null) {
      const at = document.activeElement?.closest<HTMLElement>('[data-approval]') ?? null;
      if (at === null || at.dataset['approval'] === before.drawnId) {
        const isStillAsked = approvalQueue.isAwaitingAnswer(approvals, before.drawnId);
        pendingFocus.offer({ kind: 'after-approval', origin: approvalOrigin, isStillAsked });
        approvalOrigin = isStillAsked ? approvalOrigin : null;
      }
    }
    const { drawnId, seenAs } = after;
    if (drawnId !== null && drawnId !== before.drawnId) {
      approvals = approvalQueue.markDrawn(approvals, drawnId);
    }
    if (drawnId !== null && seenAs !== null && !approvalQueue.wasShown(approvals, drawnId)) {
      approvals = approvalQueue.markShown(approvals, drawnId);
    }
  }

  /**
   * The request the keyboard is on or comes back to, `null` for none. Asked of the page first, as
   * no move of the focus is heard while another application is in front.
   */
  function requestAtKeyboard(): string | null {
    const at = document.activeElement?.closest<HTMLElement>('[data-approval]') ?? null;
    return approvalOrigin === null ? null : (at?.dataset['approval'] ?? askedAtFocus);
  }

  /** Leaves word of `requestId` in its place if the keyboard is on it; called before it is dropped. */
  function noteEnded(requestId: string, reason: EndReason): void {
    const request = approvals.items.find((entry) => entry.request_id === requestId);
    const keyboard = {
      onRequest: requestAtKeyboard(),
      site: focusSiteOf(document.activeElement),
    };
    if (
      request === undefined ||
      !staysAfterEnd(approvals, requestId, drawnRequestIds(), keyboard)
    ) {
      return;
    }
    isEndedOverTerminal = returnsToTerminal();
    ended = {
      requestId,
      windowId: bandDisplay.drawnId === requestId ? currentId : null,
      headline: headlineOf(request, true),
      reason,
    };
  }

  /** Whether the focus goes from what is asked to a terminal, where the next keys are typed. */
  function returnsToTerminal(): boolean {
    if (approvalOrigin === null) {
      return false;
    }
    const back = resolveFocusRequest(
      { kind: 'after-modal', subject: null, origin: approvalOrigin },
      focusNow()
    );
    return back.kind === 'element'
      ? isTerminalInput(back.element)
      : back.kind === 'move' && back.move.kind === 'terminal';
  }

  /** Reads {@link returnsToTerminal} again once `_changed`, which it depends on, is drawn. */
  async function rereadEndedReturn(
    now: EndedRequest | null,
    ..._changed: unknown[]
  ): Promise<void> {
    if (now !== null) {
      await tick();
      isEndedOverTerminal = returnsToTerminal();
    }
  }

  /**
   * Takes the focus to the request that is over where it is drawn now, each time that changes,
   * unless it is somewhere else by then.
   */
  function takeFocusToEnded(requestId: string | undefined, place: 'band' | 'card' | null): void {
    if (requestId !== undefined && place !== null && approvalOrigin !== null) {
      pendingFocus.offer({ kind: 'after-approval', origin: approvalOrigin, isStillAsked: true });
    }
  }

  /**
   * Has the request that is over make room for `next`, if there is one it has to give way to. The
   * keyboard goes on to that one's Deny, so that a key pressed on coming back is not for a terminal.
   *
   * It is called from a reactive statement, whose own change would not reach the ones that ran before
   * it. So it waits until what is drawn and the focus have settled, and acts if that still holds.
   */
  async function giveWayTo(next: string | null): Promise<void> {
    const over = ended;
    if (next === null || over === null) {
      return;
    }
    await tick();
    await pendingFocus.settled();
    if (ended !== over || besideEnded?.givesWayTo !== next) {
      return;
    }
    ended = null;
    askedAtFocus = next;
    if (approvalOrigin !== null) {
      pendingFocus.offer({ kind: 'after-approval', origin: approvalOrigin, isStillAsked: true });
    }
  }

  /** The user is done with the request that is over: the focus goes back to where it came from. */
  function closeEnded(): void {
    const origin = approvalOrigin;
    leaveEnded();
    if (origin !== null) {
      pendingFocus.offer({ kind: 'after-approval', origin, isStillAsked: false });
    }
  }

  /** The focus has gone elsewhere, so nothing is left to be told of the request that is over. */
  function leaveEnded(): void {
    ended = null;
    approvalOrigin = null;
  }

  /**
   * Drops a request the daemon withdrew. One that expired before it was ever
   * displayed is counted for its notice instead of disappearing without the
   * user ever learning it was asked -- but only when it actually timed out:
   * a decision made elsewhere, or the requester
   * disconnecting, is not an unnoticed expiry.
   */
  function withdrawApproval(requestId: string, reason: WithdrawReason): void {
    noteEnded(requestId, reason);
    const request = approvals.items.find((entry) => entry.request_id === requestId);
    if (request !== undefined) {
      // The notice reports the request from the same facts it is asked with.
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
  /** Whether the sidebar lists only the windows that need the user, or may. */
  let onlyNeedsYou = false;

  /** Every open window, in the order the sidebar lists them. */
  function windowsBySection(): WindowSections<WindowEntry> {
    const { windows, tabOrder } = get(registry);
    return windowSections(windows, tabOrder, seenMemory.seen);
  }

  /** What Next and Previous walk: the list as it is drawn, and the rows of the hidden rooms too. */
  function walkedWindows(): WindowEntry[] {
    return listedWindows(shownSections(windowsBySection(), { onlyNeedsYou, hidden: new Set() }));
  }

  const attentionNavigation = createAttentionNavigation({
    ...revealDeps,
    // Jumps that name a window start from the one behind a page, as Next and Previous do.
    current: walkOriginNow,
    isCurrentShown: () => currentWindowNow() !== null,
    parts: windowsBySection,
  });

  function toggleNeedsYouFilter(): void {
    onlyNeedsYou = !onlyNeedsYou;
  }

  function goToNextWindowNeedingYou(): WindowEntry | null {
    isListOpen = false;
    return attentionNavigation.goToNextWindowNeedingYou();
  }

  /** A window the user chose, in the sidebar or the picker: it comes on screen and takes the keyboard. */
  function goToWindowByUser(entry: WindowEntry): void {
    isListOpen = false;
    revealWindow(revealDeps, entry);
  }

  /**
   * Opens the list over the work area when the sidebar is a strip, and moves the keyboard to the
   * row of `windowId`, or to the list's start when it has none.
   */
  async function openSidebarList(windowId: string | undefined): Promise<void> {
    if (isStrip) {
      isListOpen = true;
    }
    // The list may just have been opened, or the row's room shown in it: the row is drawn by then.
    await tick();
    moveFocus(
      windowId !== undefined && sidebarRow(windowId) !== null
        ? { kind: 'sidebar-row', windowId }
        : { kind: 'sidebar-start' }
    );
  }

  async function closeSidebarList(reason: 'escape' | 'away'): Promise<void> {
    isListOpen = false;
    if (reason === 'escape') {
      await tick();
      moveFocus({ kind: 'sidebar-start' });
    }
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

  // Told where windows would be, until a list says which are open.
  const firstWindowList = createFirstWindowList();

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

  /**
   * Marks the first window list as arrived, shows a window of it in Focus and
   * follows the notice that waited for it.
   */
  function hearWindowList(): void {
    if (isWindowListHeard) {
      return;
    }
    isWindowListHeard = true;
    // A list that came late may find a window the user has opened meanwhile, which stays in front.
    if (isFocusMode() && walkOriginNow() === null) {
      // Not the user's choice, so the keyboard stays where it is.
      const first = firstWindowAtStartup(
        listedWindows(windowsBySection()),
        currentWindowFor({ mode: 'canvas' }, get(registry).windows)
      );
      if (first !== null) {
        selectWindow(first.windowId);
      }
    }
    // After the start-up choice, so a clicked notice's window is the one left in front.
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
    void openChat(roomId);
  }

  /**
   * The drawer's Show windows: the sidebar shows the room and the keyboard goes
   * to the room's first window row there. What the work area shows stays.
   */
  function showRoomWindows(roomId: string): void {
    collapsedRooms.expand(roomId);
    const inRoom = new Set(windowIdsOfRoom(get(registry).windows, roomId));
    const first = walkedWindows().find((entry) => inRoom.has(entry.windowId));
    if (first !== undefined) {
      void openSidebarList(first.windowId);
    }
  }

  const FOCUSABLE =
    'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

  let sidebarElement: HTMLElement | null = null;

  // The rooms in the order the map last had them, kept while it is closed as well.
  let mapRoomIds: readonly string[] = [];

  function groupedForMap(windows: readonly WindowEntry[]): RoomGroup<WindowEntry>[] {
    const groups = keepRoomOrder(mapRoomIds, groupByRoom(windows, new Set<string>(), []));
    mapRoomIds = groups.map(({ roomId }) => roomId);
    return groups;
  }

  $: sidebarGroupsNow = groupByRoom($registry.windows, $collapsedRooms, $registry.tabOrder);
  // Without the user's order of the rows: on the map a window keeps the place it was opened in.
  $: mapGroups = groupedForMap($registry.windows);
  $: hiddenWindows = new Set(
    sidebarGroupsNow
      .filter((group) => group.collapsed)
      .flatMap((group) => group.entries.map((entry) => entry.windowId))
  );
  $: sectionsNow = windowSections($registry.windows, $registry.tabOrder, seen);
  $: sidebarSections = shownSections(sectionsNow, { onlyNeedsYou, hidden: hiddenWindows });
  $: chatWindowStatuses = shownStatuses($registry.windows);
  $: chatRoomHasWindows = sidebarGroupsNow.some(
    (group) => group.roomId === currentRoomId && group.entries.length > 0
  );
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
      case 'start-form':
        startFormElement()?.focus({ preventScroll: true });
        return;
      case 'none':
        return;
    }
  }

  function exitedCardElement(): HTMLElement | null {
    return document.querySelector<HTMLElement>('.exited-card');
  }

  function startFormElement(): HTMLElement | null {
    return document.querySelector<HTMLElement>('.start-form');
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
    const start = startFormElement();
    return {
      focus: focusFacts(document.activeElement),
      current: currentWindowNow(),
      hasTerminal,
      isUsable: isUsableElement,
      canGoBackTo: (element) => canGoBackTo(focusFacts(element)),
      isOpen: isPanelOpen,
      deny: denyToReturnTo(),
      recentPanels,
      exitedCardShown: card !== null && isUsableElement(card),
      startFormShown: start !== null && isUsableElement(start),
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
  const viewGenerations: Record<PanelId, number> = {
    chat: 0,
    map: 0,
    board: 0,
    settings: 0,
  };

  function resolveHeldFocus(request: HeldFocusRequest): FocusReturn {
    if (request.kind !== 'view-continuation') {
      const now = focusNow();
      const asked = now.deny === null ? null : approvalOrigin;
      return resolveFocusRequest(
        towardAsked(request, asked, now.focus, (element) => !element.isConnected),
        now
      );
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

  // A screen opened from its button or a shortcut: its home (the chat input), else
  // its heading.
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

  /** The sidebar's Windows names the windows: the work area shows them, and the keyboard follows. */
  function showWindowsByUser(): void {
    isListOpen = false;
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

  /**
   * Where to go back to, and the current window, remembered by a modal dialog that is opening: the
   * button whose press opens it, which need not have taken focus, else where focus is.
   */
  function modalOrigin(
    element = pressedControl.current() ?? document.activeElement
  ): ModalOrigin<PanelId, HTMLElement> {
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
    menuOpened: (opener) => {
      const origin = modalOrigin(opener ?? document.activeElement);
      return (isPressed) => {
        void returnAfterMenu(origin, isPressed);
      };
    },
  });

  /**
   * Once a menu or the Notifications list is gone, takes focus back to `origin` if it was left on
   * nothing. A press outside gives focus to what it lands on, so its end is waited for.
   */
  async function returnAfterMenu(
    origin: ModalOrigin<PanelId, HTMLElement>,
    isPressed: boolean
  ): Promise<void> {
    if (isPressed) {
      await pressEnd();
    }
    await tick();
    // What the menu opened gives focus back itself, to the place the menu left it at.
    if (!hasOpenModal()) {
      pendingFocus.offer({ kind: 'after-menu', origin });
    }
  }

  /** Resolves when the press going on ends, whatever it becomes. */
  function pressEnd(): Promise<void> {
    return new Promise((resolve) => {
      const ends = new AbortController();
      for (const type of ['pointerup', 'pointercancel', 'dragend'] as const) {
        window.addEventListener(
          type,
          () => {
            ends.abort();
            resolve();
          },
          { capture: true, signal: ends.signal }
        );
      }
    });
  }

  /**
   * Moves focus between the sidebar and what the work area shows; it depends
   * only on where focus is now, and never changes what the work area shows.
   */
  function toggleSidebarFocus(): void {
    const focusInSidebar = sidebarElement?.contains(document.activeElement) ?? false;
    if (isStrip && !focusInSidebar) {
      void openSidebarList(walkOriginNow()?.windowId);
      return;
    }
    const move = sidebarToggleMove(
      focusInSidebar,
      walkOriginNow(),
      (windowId: string) => sidebarRow(windowId) !== null,
      get(shell).surface
    );
    pendingFocus.request(move.kind === 'surface-home' ? move : { kind: 'move', move });
  }

  /**
   * The button to come to first of each request that is drawn: of the one that is over, then Deny
   * of the others in the order they are asked.
   */
  function drawnDenyButtons(): HTMLElement[] {
    const drawn = drawnRequestIds();
    const asked = approvals.items.map(({ request_id }) => request_id);
    return [
      ...(ended === null ? [] : [ended.requestId]),
      ...asked.filter((requestId) => drawn.includes(requestId)),
    ].flatMap(
      (requestId) =>
        document.querySelector<HTMLElement>(
          `[data-approval="${CSS.escape(requestId)}"] [data-approval-first]`
        ) ?? []
    );
  }

  /** The button for the focus to come back to; see `FocusNow`. */
  function denyToReturnTo(): HTMLElement | null {
    const denyButtons = drawnDenyButtons();
    const isOfFocused = (button: HTMLElement): boolean =>
      button.closest<HTMLElement>('[data-approval]')?.dataset['approval'] === askedAtFocus;
    return denyButtons.find(isOfFocused) ?? denyButtons[0] ?? null;
  }

  /**
   * Moves focus into the current window's header, or back into its terminal from there. While
   * yagura asks something, the answer is the first thing to reach, whatever the work area shows:
   * of the first request, then of the other one if two are drawn, then back to where it was.
   */
  function toggleHeaderFocus(): void {
    const active = document.activeElement;
    const denyButtons = drawnDenyButtons();
    const at = denyButtons.findIndex(
      (button) => button.closest('[data-approval]')?.contains(active) === true
    );
    const next = denyButtons[at + 1];
    if (next !== undefined) {
      focusAsLastInput(next);
      return;
    }
    if (ended !== null && focusSiteOf(active) === 'asked') {
      closeEnded();
      return;
    }
    if (approvalOrigin !== null && focusSiteOf(active) === 'asked') {
      pendingFocus.request({ kind: 'after-modal', subject: null, origin: approvalOrigin });
      return;
    }
    const now = currentWindowNow();
    if (now === null) {
      return;
    }
    const frame = document.querySelector(`[data-window-frame="${CSS.escape(now.windowId)}"]`);
    const target = frame?.querySelector<HTMLElement>('[data-window-menu]');
    const isInHeader = active !== null && !isTerminalInput(active) && frame?.contains(active);
    if (isInHeader === true || target === null || target === undefined) {
      focusTerminalOf(now.windowId);
      return;
    }
    focusAsLastInput(target);
  }

  /** The rooms that hold a window, as the sidebar lists them. */
  function sidebarGroups(): RoomGroup<WindowEntry>[] {
    return groupByRoom(get(registry).windows, get(collapsedRooms), get(registry).tabOrder);
  }

  /** Ends the waits a registry change ended, ahead of what is told and listed from the change. */
  function observeSeenWaits({ windows }: WindowRegistryState): void {
    seenMemory = observeSeenWindows(seenMemory, {
      windows,
      view: lookedAt,
      isUserHere: isInFront && isTakenUp,
    });
  }

  // Before the other subscriptions, which read what it decided.
  const unsubscribeSeenWaits = registry.subscribe(observeSeenWaits);

  // The act that takes yagura up may itself go on from the window, which has been looked at by then.
  const takingUp = followTakingUp(
    window,
    () => appFocused && !get(appHidden),
    () => {
      isTakenUp = true;
      observeSeenWaits(get(registry));
    }
  );

  function leaveFront(): void {
    isTakenUp = false;
    takingUp.leave();
  }
  // A minimized window need not tell that it lost the focus.
  $: if ($appHidden) {
    leaveFront();
  }

  // The sidebar order as of the last registry change: the order a vanished
  // window's next window is read from. Which windows left or joined is the
  // shell-state diff's call, not this view's.
  let listedBefore: OrderedWindow[] = [];

  function observeWindowList(state: WindowRegistryState): void {
    const listed: OrderedWindow[] = listedWindows(windowsBySection()).map((entry) => ({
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
    windowCalls = stepCalls(
      windowCalls,
      state.windows,
      currentWindowFor(workViewOf(get(shell)), state.windows),
      observed.arrived
    );
    sendAttentionSummary(state, seenMemory.seen, approvals, false);
  }

  /**
   * Applies a change to the approval queue. The requests it put there for the first time are its
   * arrivals, whichever route changed it, for the attention mark and the desktop notices alike.
   */
  function applyApprovalQueue(change: (nowMs: number) => approvalQueue.ApprovalQueueState): void {
    approvalNowMs = performance.now();
    const next = change(approvalNowMs);
    const arrived = approvalQueue.newlyHeld(approvals, next);
    const atKeyboard = requestAtKeyboard();
    if (atKeyboard !== null && !approvalQueue.holds(next, atKeyboard)) {
      noteEnded(atKeyboard, 'reconnected');
    }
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

  /** One step of the window calls over `windows`; having seen one before silences no call. */
  function stepCalls(
    state: WindowCallState,
    windows: readonly WindowEntry[],
    seen: WindowEntry | null,
    arrived: readonly string[] = []
  ): WindowCallState {
    return stepWindowCalls(state, {
      arrived,
      windows: windowCallSources(windows),
      seenWindowId: seen?.windowId ?? null,
    });
  }

  /** Sends when the totals moved or an arrival is pending, or always when `always`. */
  function sendAttentionSummary(
    registryState: WindowRegistryState,
    seenWindows: ReadonlySet<string>,
    queue: approvalQueue.ApprovalQueueState,
    always: boolean
  ): void {
    const began = beginAttentionSend(
      attentionSend,
      {
        needsYou: attentionCount(registryState.windows, seenWindows),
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
  $: sendAttentionSummary(get(registry), seen, approvals, false);

  const runnerDeps: ShortcutRunnerDeps<WindowEntry> = {
    isWindowListRead: () => get(firstWindowList).kind === 'read',
    current: currentWindowNow,
    walkOrigin: walkOriginNow,
    workView: () => workViewOf(get(shell)),
    showWindows,
    exitedCard: () => get(shell).exitedCard,
    displayOrder: walkedWindows,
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
    toggleMap,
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
    isAsked: () => ended !== null || bandDisplay.drawnId !== null || cardDisplay.drawnId !== null,
    toggleHeaderFocus,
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
    void [$shell, $registry, $collapsedRooms, onlyNeedsYou, $firstWindowList];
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

  $: pickerWindows = listedWindows(sectionsNow);

  // The newest plan first: it is what its owner is at.
  let ownedPlans: ReadonlyMap<string, readonly DisplayLine[]>;
  $: ownedPlans = new Map(
    $registry.windows.map(({ windowId }) => [
      windowId,
      planList
        .filter((plan) => plan.owner_window === windowId)
        .map((plan) => plan.title)
        .reverse(),
    ])
  );

  let pickerCliNames: ReadonlyMap<string, DisplayLine | null>;
  $: pickerCliNames = new Map(
    pickerWindows.map((entry) => [entry.windowId, cliNameOf(entry, cliNames)])
  );
  let pickerLasting: ReadonlyMap<string, Wait>;
  $: pickerLasting = new Map(
    pickerWindows.map((entry) => [entry.windowId, waitAt(statusBeganAtMs(entry), nowMs)])
  );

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
      case 'map':
      case 'board':
      case 'settings':
        return get(shell).surface === panel;
    }
  }

  function closePanel(panel: PanelId): void {
    switch (panel) {
      case 'chat':
        closeChat();
        return;
      case 'map':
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

  /** Remembers where the focus came from to what is asked; heard before the panels are. */
  function noteApprovalFocus({ target, relatedTarget }: FocusEvent): void {
    const from = focusSiteOf(relatedTarget);
    const to = focusSiteOf(target);
    approvalOrigin = originAfterMove(approvalOrigin, { from, to }, () =>
      modalOrigin(from === 'page' && relatedTarget instanceof Element ? relatedTarget : null)
    );
    if (to === 'asked' && target instanceof Element) {
      const at = target.closest<HTMLElement>('[data-approval]');
      askedAtFocus = at?.dataset['approval'] ?? null;
    } else if (to === 'page') {
      askedAtFocus = null;
    }
    if (ended !== null && (to === 'page' || (to === 'asked' && askedAtFocus !== ended.requestId))) {
      ended = null;
    }
  }

  function notePanelFocus(event: FocusEvent): void {
    noteApprovalFocus(event);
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

  function shownMap(): 'map' | null {
    return get(shell).surface === 'map' ? 'map' : null;
  }

  /** The strip beside the map belongs to it, so an Escape pressed there closes the map as well. */
  function closeMapFromSidebar(): void {
    if (shownMap() !== null && sidebarElement?.contains(document.activeElement) === true) {
      closePage();
    }
  }

  /** The list open over the work area or a page, `null` for none. */
  function listOnTop(): 'notifications' | 'windows' | null {
    if (isNoticeCenterOpen) {
      return 'notifications';
    }
    return isListOpen ? 'windows' : null;
  }

  /** The window-level capture listener: shortcuts first, then the Escape no panel received. */
  function handleWindowKeydown(event: KeyboardEvent): void {
    shortcutDispatcher.handleKeydown(event);
    const closing = bodyEscapePanel<PanelId | 'notifications' | 'windows'>(event, {
      focusOnBody: isFocusOnBody(),
      isModalOpen: hasOpenModal(),
      onTop: listOnTop(),
      // The map has no window beside it that could want the key, whatever was pressed last.
      lastFocusedPanel: lastFocusedPanel ?? shownMap(),
      isOpen: (panel) => panel !== 'notifications' && panel !== 'windows' && isPanelOpen(panel),
    });
    if (closing === null) {
      return;
    }
    event.preventDefault();
    switch (closing) {
      case 'notifications':
        closeNoticeCenter('escape');
        return;
      case 'windows':
        void closeSidebarList('escape');
        return;
      case 'board':
        // What is open on the page closes before it, as when the page itself gets the key.
        if (boardPage?.stepBack() !== true) {
          closePage();
        }
        return;
      default:
        closePanel(closing);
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
    pressedControl.stop();
    unsubscribeSeenWaits();
    takingUp.stop();
    unsubscribeListObservation();
    unsubscribeArrivals();
    unbindAppPalette();
    stopDefaultPaletteSync?.();
    stopLayoutSync();
    firstWindowList.dispose();
    unsubscribeSession?.();
    void framePull?.stop();
    unsubscribeWindowList?.();
    unsubscribeChatChanged?.();
    unsubscribeChatParticipantsChanged?.();
    unsubscribeChatHistoryCleared?.();
    unsubscribePlanChanged?.();
    unsubscribeModelChoices?.();
    integrations.dispose();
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
          applyApprovalQueue((now) => approvalQueue.enqueue(approvals, payload.request, now));
        },
        onApprovalWithdrawn: (payload) => {
          withdrawApproval(payload.request_id, payload.reason);
        },
        onApprovalReset: (payload) => {
          applyApprovalQueue((now) => approvalQueue.reset(approvals, payload.requests, now));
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

    // A dropped model-list push leaves that profile fetching until the
    // request is overdue, which the tab reports with a refresh beside it.
    unsubscribeModelChoices = await listenModelChoices(applyModelChoices, (error) => {
      console.error('modelChoices boundary error:', error);
    });

    try {
      const outcome = await invokeSyncApprovals();
      if (outcome.status === 'registered') {
        const { pending } = outcome;
        applyApprovalQueue((now) => approvalQueue.merge(approvals, pending, now));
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
    sendAttentionSummary(get(registry), seenMemory.seen, approvals, true);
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
    profileListRead = beginProfileListRead(profileListRead);
    const read = profileListRead.begun;
    try {
      const result = await invokeListProfiles();
      const warning =
        result.warnings.length > 0
          ? describeBoundaryNotice({ operation: 'profilesIncomplete', detail: result.warnings })
          : null;
      const loaded = result.profiles
        .slice()
        .sort((left, right) => left.displayName.localeCompare(right.displayName));
      profileOptions = loaded;
      settleProfileDrafts(loaded);
      startForm.reloaded(offeredProfiles(loaded));
      profileListRead = profileListArrived(profileListRead, warning);
      return loaded;
    } catch (error) {
      logBoundaryFailure('profilesList', error);
      const warning = commandFailureLine(error, () =>
        describeBoundaryNotice({ operation: 'profilesList', detail: error })
      );
      profileListRead = profileListFailed(profileListRead, read, warning);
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
      firstWindowList.failed(commandFailureOf(error));
      return false;
    }
  }

  /** Reads the first window list again at the user's request, which starts the daemon if none runs. */
  async function retryFirstWindowList(): Promise<void> {
    if (firstWindowList.retry() && (await refreshWindowList())) {
      hearWindowList();
      returnFocusIfLost();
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
    await readRoles();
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
    knownPlans = new Map();
    await refreshPlanList();
    const shownPlanId = isBoardShown() ? selectedPlanId : null;
    await Promise.all([
      readPlansToSettle(plansToSettle({ kind: 'resubscribed' }, planDrafts)),
      shownPlanId === null ? Promise.resolve() : readPlan(shownPlanId),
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
   * expanded server-side, the same way {@link openSubmittedWindow}'s `'profile'`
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
        role: launch.role ?? undefined,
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

  /**
   * Brings the receipt of the window opened to go on with another's work up to
   * a window list. Its end is told where its dialog no longer does.
   */
  function followContinued(windows: readonly WindowInfo[]): void {
    if (continued === null) {
      return;
    }
    const { opening, receipt: before } = continued;
    const receipt = withWindowList(before, windows);
    continued = { opening, receipt };
    if (
      receipt !== before &&
      receipt.outcome.kind === 'ended' &&
      !(isContinueDialogOpen && opening === continueDialog) &&
      !get(shell).closingHere.has(receipt.windowId)
    ) {
      recordFailure('operation-failure', receiptText(receipt).text);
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
    followContinued(windows);
    // Along with its windows, so the work area never shows as empty in between.
    firstWindowList.read();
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
    measureFloatArea = measure;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return {
      destroy: () => {
        measureFloatArea = null;
        observer.disconnect();
      },
    };
  }

  /**
   * Keeps `workSurface` on the size of what the work area shows, whatever it shows, and `laneFit`
   * on how many notice cards fit under it, which is known before there is one.
   */
  function trackWorkSurface(element: HTMLElement): { destroy: () => void } {
    const measure = (): void => {
      const { clientWidth: width, clientHeight: height } = element;
      if (width !== workSurface.width || height !== workSurface.height) {
        workSurface = { width, height };
      }
      const next = laneCapacityOf(width);
      if (next?.all !== laneFit?.all || next?.withMore !== laneFit?.withMore) {
        laneFit = next;
      }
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

  // The sizes are read from the stylesheet, which stays their one source. With no width the page
  // has not been laid out yet, so how many cards fit is not known.
  function laneCapacityOf(width: number): LaneCapacity | null {
    const style = getComputedStyle(document.documentElement);
    const px = (property: string): number => Number.parseFloat(style.getPropertyValue(property));
    const metrics: LaneMetrics = {
      card: px('--lane-card-width'),
      gap: px('--lane-gap'),
      padding: px('--lane-padding-inline'),
      chip: px('--lane-chip-width'),
    };
    const readable = Object.values(metrics).every((value) => Number.isFinite(value) && value >= 0);
    return width > 0 && readable && metrics.card > 0 ? laneCapacity(width, metrics) : null;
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
    const controller = new SessionController(windowId, sessionStore, () => {
      const name = windowNames.get(windowId);
      recordFailure(
        'operation-failure',
        name === undefined
          ? errors.pasteGivenUp
          : describeOperationFailure(name, errors.pasteGivenUp)
      );
    });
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

  /** Opens the window the dialog submitted, which stays open on a refusal: the rejected input is in it. */
  async function openFromDialog(input: OpenWindowSubmission): Promise<void> {
    const windowId = await launchSubmitted(input);
    if (isDialogFromStart) {
      startForm.launched();
    }
    // The dialog is in front until it closes here, so the user is still at it.
    const step = await showOpened(windowId, () => true);
    if (step === 'tell' && isDialogFromStart) {
      restartStartForm();
    }
    closeAddDialog();
  }

  /** Opens the window the first screen submitted, and tells a refusal elsewhere once that is not in view. */
  async function openFromStart(input: OpenWindowSubmission): Promise<void> {
    let windowId: string;
    try {
      windowId = await launchSubmitted(input);
    } catch (error) {
      if (!isStartFormShown || isPageShown) {
        recordFailure(
          'operation-failure',
          describeWindowOpenFailure(errors.openWindowFailed, commandFailureOf(error))
        );
      }
      throw error;
    }
    // Before the list is read, which takes the form away.
    startForm.launched();
    if ((await showOpened(windowId, isUserAtStartForm)) === 'tell') {
      restartStartForm();
    }
  }

  /** Whether the user is at the first screen's form, or was when it went away. */
  function isUserAtStartForm(): boolean {
    const focused = document.activeElement;
    return isUserAtForm({
      focus: focusFacts(focused),
      isFocusInForm: startFormElement()?.contains(focused) ?? false,
      isCovered: get(shell).surface !== 'windows' || hasOpenModal(),
    });
  }

  /** The first screen starts anew where it stays up after a launch, so nothing sent is sent again. */
  function restartStartForm(): void {
    if (isStartFormShown) {
      startForm.open(offeredProfileOptions, null);
    }
  }

  /**
   * Launches a window as a form asked for it, and returns its id. A refusal is left to propagate:
   * the form is where the rejected input still is, so that is where it is shown.
   */
  async function launchSubmitted(input: OpenWindowSubmission): Promise<string> {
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
          detection: input.detection,
        });
      } else {
        opened = await invokeOpenWindow({
          command: [],
          cwd: input.cwd,
          name: input.name,
          profile: input.profile,
          model: input.model,
          effort: input.effort,
          role: input.role,
        });
      }
    } catch (failed) {
      // A refusal can make the remembered directory not worth offering again.
      // The refusal itself still reaches the form.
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
    // What opened is what both forms offer next time, the first screen as soon
    // as this window is gone; a profile launch also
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
    return windowId;
  }

  /**
   * Shows a window the user has just opened, and goes to it with the keyboard while they are still
   * where they opened it from.
   */
  async function showOpened(
    windowId: string,
    isUserHere: () => boolean
  ): Promise<OpenedWindowStep> {
    // The pane is created from the window list, the same path the core's
    // poll takes, so opening twice cannot produce two panes for one window.
    const isListRead = await refreshWindowList();
    const step = openedWindowStep({
      isShown: get(registry).windows.some((entry) => entry.windowId === windowId),
      isListRead,
      isUserHere: isUserHere(),
    });
    if (step === 'go') {
      dispatchShell({ type: 'openedByUser', windowId });
    } else if (step === 'tell') {
      recordFailure('operation-failure', errors.openedWindowNotListed);
    }
    return step;
  }

  /**
   * Opens the dialog at once on the list at hand, then reloads the profiles
   * once; the answer re-picks the selection only while the user has neither
   * edited nor submitted this opening, so opening never waits on the daemon.
   */
  function openAddDialog(): void {
    openAddDialogIn(null);
  }

  /** {@link openAddDialog} with `folder` filled in, whatever the launch profile asks for. */
  function openAddDialogIn(folder: string | null): void {
    showAddDialog(dialogForm.open(offeredProfileOptions, folder));
  }

  /** Opens the dialog on what the first screen has chosen, which stays as it is there. */
  function openAddDialogFromStart(): void {
    showAddDialog(dialogForm.openWith($startForm));
    isDialogFromStart = true;
  }

  function showAddDialog(opening: number): void {
    isAddDialogOpen = true;
    isDialogFromStart = false;
    void reloadAddDialogProfiles(opening);
  }

  async function reloadAddDialogProfiles(opening: number): Promise<void> {
    const loaded = await loadProfiles();
    await readRoles();
    if (loaded === null) {
      return;
    }
    // Read from the answer, not the derived list, which updates a flush later.
    const previous = dialogForm.reloaded(offeredProfiles(loaded), opening);
    if (previous !== null) {
      await addWindowDialog?.followReplacedChoice(previous);
    }
  }

  /**
   * The first screen's form starts anew each time it comes up, but for what the user had entered
   * when a window opened elsewhere took it away. It then reads the profiles itself: at start-up
   * nothing has yet, and what failed earlier may have been for want of a daemon.
   */
  function showStartForm(isShown: boolean): void {
    if (isShown) {
      startForm.open(offeredProfileOptions, null);
      profileListRead = withoutProfileListFailure(profileListRead);
      void loadProfiles();
    } else {
      startForm.putAside();
    }
  }

  /**
   * Every dismissal reaches here, and dismissing discards what was typed. A
   * refused submission never gets here: it leaves the dialog open on the
   * input so it can be corrected.
   */
  function closeAddDialog(): void {
    dialogForm.close();
    isAddDialogOpen = false;
  }

  // Choosing a role fills the profile, model and effort below; changing any of them
  // afterwards wins, and the role then gives the window its prompt only.
  function handleRoleChange(value: string): void {
    dialogForm.edit({ role: value, ...roleLaunchValues(roles, value) });
  }

  /** Runs the native folder picker for `form`, which takes nothing once it is closed. */
  async function browseFor(form: LaunchForm): Promise<void> {
    const path = await pickFolderOrNone();
    if (path !== null) {
      form.edit({ cwd: path });
    }
  }

  function handleContinueWindow(entry: WindowEntry): void {
    continueDialog = { source: entry };
    isContinueDialogOpen = true;
    void loadProfiles();
  }

  function closeContinueDialog(): void {
    isContinueDialogOpen = false;
  }

  /** Opens the window that goes on; a refusal is the dialog's to show while it is still there. */
  async function openContinued(request: ContinueRequest): Promise<void> {
    const opening = continueDialog;
    let opened: OpenWindowResult;
    try {
      opened = await invokeContinueWindow(request);
    } catch (error) {
      if (!isContinueDialogOpen || opening !== continueDialog) {
        recordFailure(
          'operation-failure',
          commandFailureLine(error, () => describeOperationFailure(continuing.openFailed, error))
        );
      }
      throw error;
    }
    continued = { opening, receipt: newReceipt(opened.windowId) };
    if (opened.detectionWarning !== null) {
      noticeState = {
        ...noticeState,
        detectionWarning: describeDetectionWarning(opened.detectionWarning),
      };
    }
    await refreshWindowList();
  }

  /** Goes to the new window once the dialog's focus return, to the window it was opened from, has run. */
  function goToContinued(windowId: string): void {
    closeContinueDialog();
    void tick()
      .then(() => pendingFocus.settled())
      .then(() => {
        goToListedWindowByUser(windowId);
      });
  }

  async function pickFolderOrNone(): Promise<string | null> {
    try {
      return await pickFolder();
    } catch (error) {
      // A picker that could not be opened looks the same as a cancel from here.
      console.error('failed to open folder picker:', error);
      return null;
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
    calls: WindowCallState,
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
      calls,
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

  /** A closed, timed-out or pressed card; the Notifications list keeps its notice. */
  function dismissLaneCard(item: LaneItem): void {
    laneState = dismissLaneNotice(laneState, item.id);
  }

  /** A card's body was pressed. The card goes, since what it opens takes its part over. */
  function pressLaneCard(item: LaneItem): void {
    dismissLaneCard(item);
    if (item.action === null) {
      void showNoticeInCenter(item.titleSeq);
    } else {
      handleNoticeAction(item.action);
    }
  }

  /** The bell's height at the edge of the sidebar, so that the list opens beside it and covers none of its buttons. */
  function noticeCenterPlace(): Rect | null {
    const bell = notificationsButton?.getBoundingClientRect();
    if (bell === undefined) {
      return null;
    }
    // The list opened from the strip is wider than the strip's own box.
    const drawn = sidebarElement?.getBoundingClientRect().right ?? bell.right;
    const edge = isListOpen ? Math.max(drawn, sidebarShownWidth) : drawn;
    return { left: bell.left, top: bell.top, width: edge - bell.left, height: bell.height };
  }

  /**
   * Opens the Notifications list on the row of `initialSeq` (`null` for the list's own first
   * focus); opening marks everything listed so far as seen.
   */
  function openNoticeCenterAt(
    initialSeq: number | null,
    origin: ModalOrigin<PanelId, HTMLElement> = modalOrigin()
  ): void {
    noticeCenterOrigin = origin;
    noticeCenterAnchor = noticeCenterPlace();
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

  /** The same from the bell, which a press need not have focused. */
  function toggleNoticeCenterByBell(): void {
    if (isNoticeCenterOpen || notificationsButton === undefined) {
      toggleNoticeCenter();
      return;
    }
    openNoticeCenterAt(null, modalOrigin(notificationsButton));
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
    // Not `closeNoticeCenter`, which would hand focus back before the list takes it.
    if (isNoticeCenterOpen && noticeCenterOrigin !== null) {
      isNoticeCenterOpen = false;
      await tick();
      openNoticeCenterAt(seq, noticeCenterOrigin);
      return;
    }
    openNoticeCenterAt(seq);
  }

  /**
   * Closes the Notifications list. Focus goes back to where it was opened from when the list
   * held it, unless a press outside or Tab puts it somewhere else.
   */
  function closeNoticeCenter(
    reason: OutsideDismissReason | 'escape' | 'tab' | 'close-button'
  ): void {
    const heldFocus = panelHoldsFocus('.notice-center') || isFocusOnBody();
    isNoticeCenterOpen = false;
    if (heldFocus && noticeCenterOrigin !== null) {
      if (reason === 'tab') {
        // The key is let through, and goes on from the bell the list is drawn beside.
        notificationsButton?.focus();
      }
      void returnAfterMenu(noticeCenterOrigin, reason === 'outside');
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
  on:focus={() => {
    appFocused = true;
    if (requestAtKeyboard() !== null) {
      returnsToAsked += 1;
    }
  }}
  on:blur={() => {
    appFocused = false;
    leaveFront();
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

  <div
    class="layout"
    bind:clientWidth={layoutWidth}
    use:closeOnEscape={closeMapFromSidebar}
    use:fitAppMinSize={isChatOpen ? CHAT_DRAWER_WIDTH : null}
  >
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
      onShownWidth={(shown: number) => {
        sidebarShownWidth = shown;
      }}
      entries={$registry.windows}
      isWindowListRead={$firstWindowList.kind === 'read'}
      sections={sidebarSections}
      {seen}
      {nowMs}
      groups={sidebarGroupsNow}
      order={$registry.tabOrder}
      currentWindowId={current?.windowId ?? null}
      workMode={$shell.workMode}
      awaitingPermission={permissionWaiters}
      {onlyNeedsYou}
      {isStrip}
      {isListOpen}
      onOpenList={() => void openSidebarList(walkOriginNow()?.windowId)}
      onCloseList={(reason: 'escape' | 'away') => void closeSidebarList(reason)}
      {roomActions}
      windowActions={actions}
      {cliNames}
      onSeeAll={isMapOpen ? null : openMap}
      onShowOnly={isEveryWindowShown(workView, $registry.windows) ? showOnly : null}
      ticketChips={windowTicketChips}
      onOpenTicketChip={openPlanFromBadge}
      {themeStore}
      onToggleNeedsYou={toggleNeedsYouFilter}
      onSelectWindow={goToWindowByUser}
      onChooseWorkMode={chooseWorkMode}
      {tileAvailability}
      {roomArrangeAvailability}
      onTileWindows={handleArrangeWindows}
      onNewWindow={openAddDialog}
      goToWindowChord={$keymapStore.keys['open-window-picker']}
      nextWaitingChord={$keymapStore.keys['focus-next-attention']}
      platform={keyboardPlatform}
      onNextWaiting={() => void runAction('focus-next-attention')}
      onGoToWindow={() => void runAction('open-window-picker')}
      onOpenChat={openChatForRoom}
      onRenameWindow={handleRenameWindow}
      onContinueWindow={handleContinueWindow}
      onMoveWindow={registry.moveTab}
    >
      <SidebarPlaces
        slot="places"
        let:isIconOnly
        let:hasUntoldUnknown
        {isIconOnly}
        {hasUntoldUnknown}
        surface={$shell.surface}
        onWindowsSelect={showWindowsByUser}
        plansAttention={plansAttention(planList)}
        hasUnappliedPlans={unappliedPlanIds.size > 0}
        onBoardToggle={() => void toggleBoard()}
        {chatNeedsUser}
        {isChatOpen}
        onChatToggle={() => void toggleChat()}
      />
      <SidebarTools
        slot="tools"
        surface={$shell.surface}
        notificationsUnseen={feed.unseen}
        isNotificationsOpen={isNoticeCenterOpen}
        onNotificationsToggle={toggleNoticeCenterByBell}
        onNotificationsButton={holdNotificationsButton}
        {hasUnsavedSettings}
        onSettingsToggle={() => void toggleSettings()}
      />
    </Navigator>

    <div class="sidebar-resize">
      <!-- The strip has one width, so there is nothing to set beside it. -->
      {#if !isStrip}
        <!-- A focusable separator is a widget (WAI-ARIA window splitter); the check reads the role as static. -->
        <!-- A press leaves the keyboard where it is: only Tab moves the focus here. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex a11y_no_noninteractive_element_interactions -->
        <div
          class="sidebar-resize__handle"
          role="separator"
          aria-orientation="vertical"
          aria-label={sidebar.width}
          aria-valuenow={sidebarShownWidth}
          aria-valuemin={sidebarWidthRange.min}
          aria-valuemax={sidebarWidthRange.max}
          tabindex="0"
          use:pointerDrag={sidebarDrag}
          on:mousedown|preventDefault
          on:keydown={handleSidebarHandleKeydown}
        ></div>
      {/if}
    </div>

    <!-- The Chat drawer narrows the work area beside it instead of covering it. -->
    <div
      class="work-row"
      style:min-width={isStrip
        ? undefined
        : `${workRowMinWidth(isChatOpen ? CHAT_DRAWER_WIDTH : null)}px`}
    >
      <div class="work-surface">
        <div class="work-surface__main" use:trackWorkSurface>
          <!-- Ahead of what it lies over, so that Tab goes on from it to the header below it. -->
          {#if ended !== null && endedIn === 'card'}
            {#key ended.requestId}
              <ApprovalEnded
                {ended}
                card={cardPlace}
                closeLabel={endedCloseLabel}
                waitingCount={besideEnded?.waitingCount ?? 0}
                seenAs={endedSeenAs}
                isBehindModal={openModalCount > 0}
                onClose={closeEnded}
                onLeave={leaveEnded}
                {cardWidths}
                onNeeds={(requestId: string, needs: CardNeeds) => {
                  cardNeeds = { requestId, needs };
                }}
              />
            {/key}
          {:else if cardRequest !== null}
            <!-- Drawn anew for the next request, so that no press on the last one answers it. -->
            {#key cardRequest.request_id}
              <ApprovalDialog
                request={cardRequest}
                card={cardPlace}
                isRequesterOpen={isRequesterWindowOpen(cardRequest, $registry.windows)}
                awaitingCount={askedNow.card.awaitingCount}
                totalCount={totalAsked}
                remainingMs={approvalQueue.remainingMs(
                  approvals,
                  cardRequest.request_id,
                  approvalNowMs
                )}
                seenAs={cardDisplay.seenAs}
                isShown={askedNow.card.isShown}
                {cardWidths}
                onNeeds={(requestId: string, needs: CardNeeds) => {
                  cardNeeds = { requestId, needs };
                }}
                decisionFailure={approvalQueue.decisionFailure(approvals, cardRequest.request_id)}
                onDecide={decideApproval}
                isBehindModal={openModalCount > 0}
              />
            {/key}
          {/if}
          <!-- Inert while the page covers it: no key, press or reader reaches the windows behind it. -->
          <div
            class="work-surface__windows"
            class:work-surface__windows--covered={isPageShown}
            inert={isPageShown}
          >
            <WorkArea
              bind:element={mainContentElement}
              windows={$registry.windows}
              firstWindowList={$firstWindowList}
              startupEnvFailure={noticeState.startupEnvFailure}
              onRetryFirstWindowList={() => void retryFirstWindowList()}
              rendered={renderedPanes}
              {workView}
              currentWindowId={current?.windowId ?? null}
              {area}
              {layout}
              {actions}
              {themeStore}
              trackArea={trackFloatArea}
              {cliNames}
              {seen}
              {nowMs}
              onSeeAll={openMap}
              onShowOnly={showOnly}
              band={bandRequest === null || currentId === null
                ? null
                : {
                    windowId: currentId,
                    request: bandRequest,
                    awaitingCount: askedNow.band.awaitingCount,
                    totalCount: totalAsked,
                    remainingMs: approvalQueue.remainingMs(
                      approvals,
                      bandRequest.request_id,
                      approvalNowMs
                    ),
                    seenAs: bandDisplay.seenAs,
                    isBehindModal: openModalCount > 0,
                    decisionFailure: approvalQueue.decisionFailure(
                      approvals,
                      bandRequest.request_id
                    ),
                    onDecide: decideApproval,
                    isShown: askedNow.band.isShown,
                    onFit: (requestId: string, fit: BandFit) => {
                      bandFit = { requestId, fit };
                    },
                  }}
              endedBand={ended === null || endedIn !== 'band' || currentId === null
                ? null
                : {
                    windowId: currentId,
                    ended,
                    closeLabel: endedCloseLabel,
                    waitingCount: besideEnded?.waitingCount ?? 0,
                    seenAs: endedSeenAs,
                    isBehindModal: openModalCount > 0,
                    onClose: closeEnded,
                    onLeave: leaveEnded,
                    onFit: (requestId: string, fit: BandFit) => {
                      bandFit = { requestId, fit };
                    },
                  }}
              onRename={handleRenameWindow}
              onContinue={handleContinueWindow}
              ticketChips={windowTicketChips}
              onOpenTicketChip={openPlanFromBadge}
              onPressed={(entry: WindowEntry, pressOnControl: boolean) =>
                activateWindow({ byUser: true, target: entry.windowId, pressOnControl })}
              exitedCard={$shell.exitedCard}
              keys={$keymapStore.keys}
              platform={keyboardPlatform}
              isConnected={noticeState.daemonRecovery === 'idle' &&
                !noticeState.isDaemonIncompatible}
              reopen={$registry.windows.length === 0 ? restoreOffer : null}
              onNewWindow={openAddDialog}
              onChooseWindows={openRestoreDialog}
              onExitedCardGoTo={() => dispatchShell({ type: 'exitedCardGoTo' })}
            >
              <StartForm
                slot="start"
                keys={$keymapStore.keys}
                platform={keyboardPlatform}
                reopen={restoreOffer}
                onChooseWindows={openRestoreDialog}
                isProfileListRead={profileListRead.isRead}
                profileWarning={profileListRead.warning}
                profileOptions={offeredProfileOptions}
                values={$startForm}
                onProfileChange={startForm.chooseProfile}
                onEdit={startForm.edit}
                onBrowse={() => void browseFor(startForm)}
                isDropTarget={isDropTarget && dropForm === 'start'}
                onSubmitAttempt={startForm.submitted}
                onSubmit={openFromStart}
                isUserHere={isUserAtStartForm}
                onMoreOptions={openAddDialogFromStart}
              />
            </WorkArea>
          </div>
          {#if isMapOpen}
            <MapPage
              groups={mapGroups}
              sections={sectionsNow}
              {seen}
              {nowMs}
              currentWindowId={walkOriginId}
              startWindowId={mapStartWindowId}
              workMode={$shell.workMode}
              awaitingPermission={permissionWaiters}
              onOpenWindow={goToWindowByUser}
              onNewWindow={openAddDialogIn}
              onClose={closePage}
            />
          {:else if isSettingsOpen}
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
              rolesKnown={rolesRead.known}
              rolesReadFailure={rolesRead.failure}
              {defaultRole}
              onSaveRoles={(next: RoleEntry[], nextDefaultRole: string | null) =>
                void saveRoles(next, nextDefaultRole)}
              {isSavingRoles}
              onReadRole={invokeGetRole}
              onReadRoleFailure={(error: unknown) =>
                reportOperationFailure(settings.rolesSection, error)}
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
              approvalSettings={approvalSettings.info}
              {approvalNotice}
              {isApprovalReadOnly}
              {isApprovalSaving}
              approvalFailure={approvalFailureLine(approvalSettings)}
              onSetAutoApprove={handleSetAutoApprove}
              onSetPlanApprovalRequired={handleSetPlanApprovalRequired}
              integrationsListed={$integrationsState.listed}
              integrationStatuses={$integrationsState.statuses}
              integrationRunning={$integrationsState.busy?.profile ?? null}
              integrationResults={$integrationsState.results}
              integrationsNotice={integrationsNoticeLine}
              integrationsFailure={integrationsFailureLine}
              onRunMcpRegistration={integrations.run}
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
              bind:this={boardPage}
              onClose={closePage}
              plansAttention={plansAttention(planList)}
              {planList}
              {selectedPlanId}
              plan={displayedPlan}
              {gonePlanTitle}
              rewrite={planRewrite}
              {knownPlans}
              windows={$registry.windows}
              {seen}
              {nowMs}
              drafts={shownPlanDrafts}
              {unappliedPlanIds}
              {ownerAssignmentFailure}
              onSelectPlan={selectPlan}
              onDeletePlan={(planId: string) => void deletePlan(planId)}
              onLookAtTask={lookAtPlanTask}
              onLookAtInstruction={lookAtPlanInstruction}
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
              onReadAttachment={invokeReadAttachment}
              onCopyText={writeClipboardText}
            />
          {/if}
        </div>
        <NoticeLane
          lane={feed.lane}
          {timersRunning}
          onPress={pressLaneCard}
          onDismiss={dismissLaneCard}
          onExpire={dismissLaneCard}
          onShowNotifications={openNoticeCenter}
          onReturnFocus={returnFocusToSurfaceHome}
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
  commandValue={$dialogForm.command}
  onCommandChange={(command: string) => dialogForm.edit({ command })}
  cwdValue={$dialogForm.cwd}
  onCwdChange={(cwd: string) => dialogForm.edit({ cwd })}
  onBrowse={() => void browseFor(dialogForm)}
  isDropTarget={isDropTarget && dropForm === 'dialog'}
  {openFolders}
  detectionValue={$dialogForm.detection}
  onDetectionChange={(detection: string) => dialogForm.edit({ detection })}
  {detectionOptions}
  onLoadDetections={() => void loadDetections()}
  profileOptions={offeredProfileOptions}
  profileValue={$dialogForm.profile}
  onProfileChange={dialogForm.chooseProfile}
  roleOptions={roleOffer.options}
  roleWarning={roleOffer.warning}
  roleValue={$dialogForm.role}
  onRoleChange={handleRoleChange}
  nameValue={$dialogForm.name}
  onNameChange={(name: string) => dialogForm.edit({ name })}
  onSubmitAttempt={dialogForm.submitted}
  profileWarning={profileListRead.warning}
  modelValue={$dialogForm.model}
  onModelChange={(model: string) => dialogForm.edit({ model })}
  effortValue={$dialogForm.effort}
  onEffortChange={(effort: string) => dialogForm.edit({ effort })}
  onSubmit={openFromDialog}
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
  isWindowListRead={$firstWindowList.kind === 'read'}
  {seen}
  currentId={current?.windowId ?? null}
  {ownedPlans}
  cliNames={pickerCliNames}
  lasting={pickerLasting}
  awaitingPermission={permissionWaiters}
  keys={$keymapStore.keys}
  platform={keyboardPlatform}
  actionVerdict={availabilityOf}
  onChooseWindow={chooseWindowInPicker}
  onChooseAction={chooseActionInPicker}
  onCancel={cancelPicker}
/>

<ContinueDialog
  isOpen={isContinueDialogOpen}
  source={continueDialog.source}
  profileOptions={offeredProfileOptions}
  profileWarning={profileListRead.warning}
  askPlace={invokeGetTranscriptPlace}
  onOpen={openContinued}
  receipt={continued?.opening === continueDialog ? continued.receipt : null}
  pickFolder={pickFolderOrNone}
  onGoToWindow={goToContinued}
  onClose={closeContinueDialog}
/>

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
    font-size: var(--text-md);
    line-height: var(--leading);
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

  /* The work area and the Chat drawer side by side; the drawer leaves the work area its room. */
  .work-row {
    display: flex;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    /* What is too wide for a window smaller than the application asks for is cut off here instead
       of making the whole page scroll. */
    overflow-x: clip;
  }

  /* What the work area shows over the notice lane: the lane takes its own height, so it covers nothing. */
  .work-surface,
  .work-surface__main {
    display: flex;
    flex-direction: column;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
  }

  /* The card that asks for permission lies over the top right of this. */
  .work-surface__main {
    position: relative;
    isolation: isolate;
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
    background-color: var(--bg-chrome);
  }

  .sidebar-resize__handle {
    height: 100%;
    cursor: ew-resize;
    touch-action: none;
  }

  .sidebar-resize__handle:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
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
