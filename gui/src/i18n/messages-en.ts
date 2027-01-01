import type {
  NotificationGroupId,
  NotificationTableRow,
} from '../settings/notification-settings-model';
import type { DisplayLine } from '../display/untrusted-text';
import type { UiText } from '../display/ui-text';

/**
 * The consequence shared by every message that tells the user to restart the
 * daemon: restarting closes every window that is
 * currently open. Held as one constant so the sentence travels identically
 * wherever it is quoted, rather than being restated with drift.
 */
const RESTART_CLOSES_ALL_WINDOWS =
  'Restarting the daemon closes every window that is currently open.';

/** What sets the parts of one line apart, held once so every such line is spelled alike. */
const PART_SEPARATOR = ' · ';

/** Counts are written with thousands grouped, as "16,384". */
const COUNT = new Intl.NumberFormat('en-US');

/** The words around a name, which the maker joins with the name. */
export interface TitleWords {
  before: string;
  after: string;
}

/** The words of an approval heading, which the maker joins with the names. */
export interface HeadlineWords {
  verb: string;
  /** The words between a tool this build does not know and what it would act on. */
  toolLink: string;
}

/** `focusNextWindow` -> `focus-next-window`, at the type level. */
type KebabCase<S extends string> = S extends `${infer Head}${infer Tail}`
  ? `${Head extends Lowercase<Head> ? Head : `-${Lowercase<Head>}`}${KebabCase<Tail>}`
  : S;

/**
 * The Keyboard section's tables are keyed by the camelCase form of an id, so this
 * file holds no quoted copy of an action, group or refusal id. The
 * parameter types of the functions below are the ids those keys spell, so a
 * caller holding an id the table lacks fails to compile.
 */
function camelCase(id: string): string {
  return id.replace(/-([a-z])/g, (_match, letter: string) => letter.toUpperCase());
}

/** Looks `id` up in a camelCase-keyed table. */
function lookup<T>(table: Readonly<Record<string, T>>, id: string): T {
  const found = table[camelCase(id)];
  // The id types keep a miss out of reach; one would be a table that lost a row, not a value to guess.
  if (found === undefined) {
    throw new Error(`no entry for ${id}`);
  }
  return found;
}

// 24-hour with two digits whatever the system's locale, as the restore timestamp is.
const EVENT_TIME = new Intl.DateTimeFormat('en', {
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h23',
});

// Hours and minutes as the system's locale writes them.
const CLOCK_TIME = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' });

/**
 * When something was recorded, as local `YYYY-MM-DD HH:mm`; `null` for a
 * non-positive or non-finite value, which is no plausible recording time.
 */
function recordedTime(epochS: number): string | null {
  if (!Number.isFinite(epochS) || epochS <= 0) {
    return null;
  }
  const date = new Date(epochS * 1000);
  const pad = (n: number): string => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** {@link recordedTime} of a value that may be missing. */
function recordedTimeOrNull(epochS: number | null): string | null {
  return epochS === null ? null : recordedTime(epochS);
}

// What asks for permission and its desktop notice name the same thing.
const PERMISSION_REQUEST = 'Permission request';

/**
 * One row per gated tool (protocol `DestructiveTool::ALL`), keyed by its wire name.
 * `whenOn` says what happens once the tool runs without asking.
 */
const APPROVAL_TOOL_INFO = {
  open_window: {
    name: 'Open a window',
    whenOn: 'An agent can run any command as you, also for a plan task.',
  },
  send_chat: {
    name: 'Post in a chat room',
    whenOn: 'An agent can post in the chat rooms its window is in.',
  },
  broadcast_chat: {
    name: 'Broadcast to a chat room',
    whenOn: 'An agent can reach every window of a chat room at once.',
  },
  send_message: {
    name: 'Send a message to a window',
    whenOn: 'An agent can give another agent new instructions.',
  },
  send_handoff: {
    name: 'Hand off work to a window',
    whenOn:
      'An agent can start work in another window; in a new one, only if Open a window is on too.',
  },
  interrupt_window: {
    name: 'Interrupt a window',
    whenOn: "An agent can stop another agent's work in progress.",
  },
  close_window: {
    name: 'Close a window',
    whenOn: 'An agent can end a window you use, and all it started.',
  },
};

/** One heading per gated tool: who asks, then what it would do to what. */
const APPROVAL_HEADLINE_WORDS = {
  open_window: { verb: ' wants to open ', toolLink: '' },
  send_chat: { verb: ' wants to post in ', toolLink: '' },
  broadcast_chat: { verb: ' wants to post to everyone in ', toolLink: '' },
  send_message: { verb: ' wants to send a message to ', toolLink: '' },
  send_handoff: { verb: ' wants to hand off work to ', toolLink: '' },
  interrupt_window: { verb: ' wants to interrupt ', toolLink: '' },
  close_window: { verb: ' wants to close ', toolLink: '' },
} satisfies Record<keyof typeof APPROVAL_TOOL_INFO, HeadlineWords>;

/** The same of a request that is over. */
const APPROVAL_ENDED_WORDS = {
  open_window: { verb: ' wanted to open ', toolLink: '' },
  send_chat: { verb: ' wanted to post in ', toolLink: '' },
  broadcast_chat: { verb: ' wanted to post to everyone in ', toolLink: '' },
  send_message: { verb: ' wanted to send a message to ', toolLink: '' },
  send_handoff: { verb: ' wanted to hand off work to ', toolLink: '' },
  interrupt_window: { verb: ' wanted to interrupt ', toolLink: '' },
  close_window: { verb: ' wanted to close ', toolLink: '' },
} satisfies Record<keyof typeof APPROVAL_TOOL_INFO, HeadlineWords>;

/**
 * One settings row per table row; a row added to `NotificationTableRow` fails to compile until it
 * is named here. Each description says what turning the row on does.
 */
const NOTIFICATION_ROWS: Readonly<
  Record<NotificationTableRow, { name: string; description: string }>
> = {
  'permission-requests': {
    name: 'Permission requests',
    description: 'Tells you an agent waits for your permission. A request always shows in yagura.',
  },
  'needs-approval': {
    name: 'Needs approval',
    description:
      'Tells you a CLI waits for your permission or asks you a question. In app only reads it aloud.',
  },
  'needs-input': {
    name: 'Needs input',
    description: 'Tells you a window waits for your answer. In app only reads it aloud.',
  },
  'window-exits': {
    name: 'Window exits',
    description: 'Shows a pop-up when a window ends without you closing it.',
  },
  reconnected: {
    name: 'Reconnected',
    description: 'Shows a pop-up when the connection to the daemon is back.',
  },
  'failed-actions': {
    name: 'Failed actions',
    description: 'Shows a pop-up when something you asked for could not be done.',
  },
  'setup-problems': {
    name: 'Setup problems',
    description: 'Shows a pop-up when one of your settings files cannot be used as written.',
  },
  'last-session': {
    name: 'Last session',
    description: 'Shows a pop-up when windows of your last session can be reopened.',
  },
};

const NOTIFICATION_GROUP_HEADINGS: Readonly<Record<NotificationGroupId, string>> = {
  'needs-you': 'Needs you',
  'for-your-information': 'For your information',
};

function commandsInWords(count: number): string {
  return count === 1 ? '1 command' : `${count} commands`;
}

/** How many settings go to which file, the files in their order. */
function settingsInWords(files: readonly { file: DisplayLine; count: number }[]): string {
  return files
    .map(({ file, count }) => `${count} ${count === 1 ? 'setting' : 'settings'} to ${file}`)
    .join(', ');
}

const KEYBOARD_GROUP_HEADINGS = {
  find: 'Go to and commands',
  windows: 'Windows',
  focusAndPanels: 'Focus and panels',
};

const KEYBOARD_ACTION_NAMES = {
  openWindowPicker: 'Go to window…',
  openCommandPalette: 'Commands…',
  focusNextWindow: 'Next window',
  focusPreviousWindow: 'Previous window',
  focusNextAttention: 'Next window needing you',
  openWindowForm: 'New window',
  closeWindow: 'Close window',
  interruptWindow: 'Interrupt window',
  renameWindow: 'Rename window…',
  minimizeWindow: 'Minimize window',
  toggleMaximizeWindow: 'Maximize or restore window',
  toggleMap: 'See all windows / back to one',
  toggleWorkMode: 'Switch Focus / Arrange freely',
  tileWindows: 'Tile windows',
  toggleSidebarFocus: 'Move to sidebar / back to window',
  toggleHeaderFocus: 'Move to window header / back to window',
  toggleNeedsYouFilter: 'Needs you filter',
  toggleChat: 'Chat',
  togglePlans: 'Board',
  toggleSettings: 'Settings',
  toggleNotifications: 'Notifications',
};

/**
 * Extra words the command palette finds an action by, never shown. English
 * UI words only; no vendor is named. Every action has an entry, empty when its
 * name is enough, so a new action without one fails to compile.
 */
const PICKER_ACTION_KEYWORDS: Readonly<Record<keyof typeof KEYBOARD_ACTION_NAMES, string>> = {
  openWindowPicker: 'find search switch jump',
  openCommandPalette: '',
  focusNextWindow: 'switch cycle',
  focusPreviousWindow: 'switch cycle back',
  focusNextAttention: 'waiting approval input jump',
  openWindowForm: 'open add create launch',
  closeWindow: 'quit exit',
  interruptWindow: 'stop cancel',
  renameWindow: 'name title',
  minimizeWindow: 'hide',
  toggleMaximizeWindow: 'zoom full screen expand',
  toggleMap: 'map overview',
  toggleWorkMode: 'focus canvas view layout',
  tileWindows: 'arrange grid layout',
  toggleSidebarFocus: 'navigator list',
  toggleHeaderFocus: 'menu permission request allow deny',
  toggleNeedsYouFilter: 'waiting attention',
  toggleChat: 'room messages',
  togglePlans: 'plans',
  toggleSettings: 'preferences options keyboard theme',
  toggleNotifications: 'bell alerts',
};

/** What each action does, under its name in the Keyboard section. */
const KEYBOARD_ACTION_NOTES: Readonly<Record<keyof typeof KEYBOARD_ACTION_NAMES, string>> = {
  openWindowPicker: 'Finds a window by its name or by what it does.',
  openCommandPalette: 'Finds an operation by its name.',
  focusNextWindow: 'Goes one window on, in sidebar order.',
  focusPreviousWindow: 'Goes one window back, in sidebar order.',
  focusNextAttention: 'Goes to the longest wait first.',
  openWindowForm: 'Opens the form for a new window.',
  closeWindow: 'Asks first, then ends the program in it.',
  interruptWindow: 'Stops what the program in it is doing.',
  renameWindow: 'Gives the window another name.',
  minimizeWindow: 'Puts the window away, in Arrange freely.',
  toggleMaximizeWindow: 'Fills the work area or undoes it, in Arrange freely.',
  toggleMap: 'Shows a tile for each window, by folder.',
  toggleWorkMode: 'One window at a time, or all beside each other.',
  tileWindows: 'Lays the windows out side by side, in Arrange freely.',
  toggleSidebarFocus: 'Moves the keyboard to the list of windows.',
  toggleHeaderFocus: 'Moves the keyboard to the header, or to Deny.',
  toggleNeedsYouFilter: 'Lists only the windows that may need you.',
  toggleChat: 'Opens or closes the chat rooms.',
  togglePlans: 'Opens or closes the plans.',
  toggleSettings: 'Opens or closes this page.',
  toggleNotifications: 'Opens or closes the list of notifications.',
};

const KEYBOARD_REJECTIONS = {
  invalidChord: (chord: UiText) =>
    `Not saved: ${chord} is not a key combination yagura understands.`,
  needsModifier: () =>
    'Not saved: add Ctrl (or Cmd on macOS). A key without a modifier would be taken away from the programs in your windows.',
  altReachesTerminal: (chord: UiText) =>
    `Not saved: ${chord} uses Alt or Option, which the programs in your windows use. Use Ctrl+Shift (Cmd on macOS) instead.`,
  typesCharacters: (chord: UiText) =>
    `Not saved: ${chord} types characters on some keyboard layouts, so it is not accepted.`,
  reservedForClipboard: (chord: UiText) => `Not saved: ${chord} is kept for copy and paste.`,
  reservedByAppMenu: (chord: UiText) => `Not saved: ${chord} belongs to the app menu.`,
  reachesTerminal: (chord: UiText) =>
    `Not saved: ${chord} reaches the shell or CLI inside your windows (for example, a shell searches its history with it). Add Shift or use another key.`,
  reservedForReload: (chord: UiText) =>
    `Not saved: ${chord} would reload yagura, so it is kept switched off.`,
};

const KEYBOARD_SAVE_FAILURES = {
  no_config_root: 'Not saved: this instance has no place to keep keymap.toml.',
  too_large: 'Not saved: the keymap would be too large to load back.',
  write_failed: 'Not saved: keymap.toml could not be written.',
  unexpected: 'Not saved: something unexpected went wrong while saving.',
};

const KEYBOARD_EDIT_BLOCKS = {
  not_loaded: (location: DisplayLine) =>
    `The keyboard settings are still loading. Changes are possible once ${location} has been read.`,
  rejected: (location: DisplayLine) =>
    `yagura could not read ${location}, so keyboard changes are turned off to avoid overwriting it.`,
  read_failed: (location: DisplayLine) =>
    `${location} could not be read, so keyboard changes are turned off to avoid overwriting it.`,
  invalid_toml: (location: DisplayLine) =>
    `${location} is not valid TOML, so keyboard changes are turned off. Fix or delete the file, then restart yagura.`,
  too_large: (location: DisplayLine) =>
    `${location} is too large to read, so keyboard changes are turned off. Make it smaller, then restart yagura.`,
};

/** `a`, `a and b`, `a, b, and c`: the English list form, serial comma included. */
function englishList(items: readonly string[]): string {
  const last = items[items.length - 1] ?? '';
  return items.length <= 2 ? items.join(' and ') : `${items.slice(0, -1).join(', ')}, and ${last}`;
}

/**
 * English display strings — the only place display text lives.
 *
 * No type annotation on this object: `Messages` (`./messages.ts`) derives its
 * type via `typeof`, so a second locale missing a key is a compile error
 * there rather than a runtime fallback here.
 */
export const messagesEn = {
  statusLabels: {
    running: 'Running',
    waiting_input: 'Needs input',
    waiting_approval: 'Needs approval',
    /** A wait for approval whose CLI told that it asks a question; no status of its own. */
    waiting_answer: 'Needs answer',
    interrupted: 'Interrupted',
    idle: 'Idle',
    exited: 'Exited',
    unknown: 'Unknown',
  },

  buttons: {
    close: 'Close',
    interrupt: 'Interrupt',
    rename: 'Rename',
    /** Opens the window the New window dialog describes. */
    openWindow: 'Open',
    cancel: 'Cancel',
    minimize: 'Minimize',
    maximize: 'Maximize',
    restore: 'Restore',
    chooseWindows: 'Choose windows…',
    selectAll: 'Select all',
    clearAll: 'Clear',
    approve: 'Allow',
    backToTerminal: 'Back to the terminal',
    deny: 'Deny',
    reconnect: 'Reconnect',
    /** Opens a profile's row in Settings, where its install guidance is shown. */
    howToInstall: 'How to install',
    /** Tries a read that failed again. */
    retry: 'Retry',
    /** Stands on that button while the read it started is under way. */
    retrying: 'Retrying…',
  },

  dialogs: {
    closeWindowConfirmTitle: (name: DisplayLine): string => `Close “${name}”?`,
    closeWindowConfirmMessage: 'This ends the window and every process it started.',
    closeWindowConfirmLabel: 'Close window',
    interruptWindowConfirmTitle: (name: DisplayLine): string => `Interrupt “${name}”?`,
    interruptWindowConfirmMessage: 'This sends an interrupt to what is running in the window.',
    renameTitle: 'Rename window',
    approvalTitle: PERMISSION_REQUEST,
    /**
     * Shown while more than one request awaits an answer where this one is asked. The shown request
     * is always the first of them, so its position is always 1.
     */
    approvalQueuePosition: (count: number): string => `1 of ${count}`,
    approvalRequesterExternal: 'External client',

    /** What a desktop notice of a permission request says it is; it names nothing of the operation. */
    approvalDesktopNotice: PERMISSION_REQUEST,

    /** The status a requesting window shows once it is no longer in the window list. */
    approvalRequesterClosed: 'Closed',

    /** Heads the card of who asked. */
    approvalFrom: 'From',

    /** Heads the card of what a request would act on. */
    approvalTo: 'To',

    /** How long until the request is denied by itself; the exact second matters only near the end. */
    approvalTimeLeft: (seconds: number): string =>
      seconds < 120
        ? `Denied automatically in ${seconds} s`
        : `Denied automatically in ${Math.floor(seconds / 60)} min ${seconds % 60} s`,

    /** Below the text of a request, while there is more of it to scroll to. */
    approvalMoreBelow: 'More below',

    /** Why Allow does nothing where a request cannot be shown whole. */
    approvalNoRoom: 'To allow this, make the yagura window larger until all of it can be read.',

    /** Introduces the gated tool's name beside what it would do. */
    approvalToolLabel: 'Tool',

    /** Stands in for a target window when the request names no room either. */
    approvalTargetRoom: 'the chat room',

    /** Stands in for a target window when the request is to open one that does not exist yet. */
    approvalTargetNewWindow: 'a new window',

    /**
     * The words around the chat room a request names. The name is drawn apart
     * from them rather than quoted, as a room's name may hold quotes.
     */
    approvalRoomWords: { before: 'the chat room ', after: '' } satisfies TitleWords,

    /** The approval dialog's heading words, keyed like `settings.approvalToolInfo`. */
    approvalHeadlineWords: APPROVAL_HEADLINE_WORDS,

    /** The heading words of a tool this build does not know, which names the tool rather than guess what it does. */
    approvalHeadlineOtherWords: (hasTarget: boolean): HeadlineWords => ({
      verb: ' wants to use ',
      toolLink: hasTarget ? ' on ' : '',
    }),

    /** The same words of a request that is over. */
    approvalEndedWords: APPROVAL_ENDED_WORDS,
    approvalEndedOtherWords: (hasTarget: boolean): HeadlineWords => ({
      verb: ' wanted to use ',
      toolLink: hasTarget ? ' on ' : '',
    }),

    /** Heads what is left of a request that ended while the user was about to answer it. */
    approvalEndedTitle: 'This request is over',

    /** Ends the sentence of what was asked, before the one of how it ended. */
    approvalEndedStop: '.',

    /** How it ended, keyed by `EndReason`. */
    approvalEndedReasons: {
      timeout: 'Time ran out before an answer, so it was denied.',
      resolved: 'It was already answered somewhere else.',
      requester_disconnected: 'Whoever asked stopped waiting for an answer, so it was not done.',
      unknown: 'It was withdrawn before an answer.',
      reconnected: 'yagura connected to the daemon again, and the request was no longer waiting.',
    },

    /** How many requests come up here once this is closed. */
    approvalEndedWaiting: (count: number): string => `${count} more waiting`,

    /** Names a requester that is no window, where a heading would name the window. */
    approvalHeadlineExternal: 'An external client',

    /** Heads what a request would send or run. */
    approvalBodyHeadings: {
      message: 'Message',
      handoff: 'Handoff',
      command: 'Command',
      details: 'Details',
    },

    /** Heads each part of what a request would send. */
    approvalPassageHeadings: {
      mentions: 'Handed to',
      message: 'Message',
      opens: 'Opens',
      reference: 'Reference',
      base: 'Relative to',
      note: 'Note',
      attachment: 'Attachment',
    },
    /** A heading with nothing under it: a window could have any words for its name. */
    approvalHandedToNone: 'Handed to no window',
    /** Opens the text that the parts above it were read from. */
    approvalWhole: 'All that is sent',
  },

  forms: {
    commandLabel: 'Command (one token per line)',
    cwdLabel: 'Folder',
    windowNameLabel: 'Enter a window name',
    commandPlaceholder: 'line 1: python\nline 2: script.py\nline 3: --option',
    /** A folder as this computer writes it, also for a CLI in WSL: its folder is given as Windows reaches it. */
    cwdPlaceholder: {
      windows: 'e.g. C:\\Users\\you\\project',
      mac: 'e.g. /Users/you/project',
      linux: 'e.g. /home/you/project',
    },
    commandHelp: 'Each line is treated as one token, so paths containing spaces work as well.',
    nameLabel: 'Name',
    namePlaceholder: 'e.g. builder',
    detectionLabel: 'Detection definition',
    /** The same beside More options, where there is one line for all that is set. */
    detectionShortLabel: 'Detection',
    detectionDefaultOption: 'Use the default detection definition',
    profileLabel: 'Launch profile',
    /** Why a profile cannot be chosen, short enough to follow its name in a select. */
    profileUnavailableShort: {
      not_found: 'not found',
      metacharacter: "command can't be passed safely",
      no_command: 'no command for this OS',
      no_default_shell: 'no default shell',
      needs_native_program: 'needs a different install (see Settings › Profiles)',
      invalid_detection: 'invalid detection name',
    },
    /** A profile option that cannot be chosen: its name, then why. */
    profileChoiceUnavailable: (name: DisplayLine, why: UiText | DisplayLine): string =>
      `${name} — ${why}`,
    /** The New window dialog's last choice beside the CLIs, for a command typed by hand. */
    customCommand: 'Custom command',
    /** Heads the launch profiles of the New window dialog, one for each CLI. */
    profileLegend: 'CLI',
    /** Heads the folders of the open windows, offered as the next one's folder. */
    openFoldersLabel: 'Open folders',
    /** The New window dialog's folded section: all that a window opens without. */
    moreOptionsLabel: 'More options',
    profileSummaryCommandLabel: 'Command:',
    profileSummaryCommandUnavailable: 'Provided by the daemon at launch',
    profileSummaryDetectionLabel: 'Detection definition:',
    addWindowTitle: 'New window',
    reopenTitle: 'Reopen windows',
    browseButton: 'Browse…',
    folderDropHint: 'Drop a folder here',
    /** Always under the Folder field, so dropping is found before a drag starts. */
    folderDropAlternative: 'You can also drop a folder onto this window.',
    closeDialog: 'Close dialog',
    terminalInput: 'Terminal input',
    optionalSuffix: 'optional',
    modelLabel: 'Model',
    effortLabel: 'Effort',
    /** Under a disabled launch-option field: why it cannot be used with the chosen profile here. */
    modelLimited: "A model can't be set for this profile on this computer.",
    effortLimited: "An effort level can't be set for this profile on this computer.",
    /** The New window dialog's Role picker. */
    roleLabel: 'Role',
    roleNoneOption: 'None',
    /** A role option: its name, the profile and options it opens with, then whether it has a prompt. */
    roleChoiceLabel: (
      name: DisplayLine,
      parts: readonly (UiText | DisplayLine)[],
      prompt: 'present' | 'absent' | 'waiting' | 'unreadable'
    ): string =>
      [
        name,
        ...parts,
        ...(prompt === 'present'
          ? ['prompt']
          : prompt === 'waiting'
            ? ['prompt waiting']
            : prompt === 'unreadable'
              ? ["can't read prompt"]
              : []),
      ].join(PART_SEPARATOR),
    /** A role option that cannot be chosen: its name and profile, then why. */
    roleChoiceUnavailable: (
      name: DisplayLine,
      profile: DisplayLine,
      why: UiText | DisplayLine
    ): string => `${name}${PART_SEPARATOR}${profile} — ${why}`,
    roleUnavailableReason: "its profile doesn't set up yagura's MCP, which roles are read through",
    /** Under the Role picker once a role is chosen. */
    roleFilledHint: (role: DisplayLine): string =>
      `The ${role} role filled in the CLI, model and effort. Change them to open with your choice; the role still gives the window its prompt.`,
    /** Beside a launch profile that cannot be chosen while a role is. */
    profileRoleBlockShort: "Can't take a role",
    profileRoleBlockWhy:
      "Can't take a role: roles are read through yagura's MCP, and this profile doesn't set it up for its windows, at launch or by registration. Set Role to None to choose it.",
    customRoleBlock: 'Not with a role',
  },

  themes: {
    systemOption: 'System',
    windowFollowsAppOption: 'Same as app',
    windowSelectLabel: 'Theme for this window',
  },

  /**
   * Display names of the built-in themes, kept as an object independent of
   * `themes`: `themes` is re-exported by the facade, and nesting this under
   * it would put it on the public surface even though the facade does not
   * intend to re-publish it.
   */
  builtInThemeLabels: {
    dark: 'Dark',
    light: 'Light',
  },

  errors: {
    missingCommand: 'A command is required',
    closeWindowFailed: 'Could not close the window',
    interruptWindowFailed: 'Could not interrupt the process',
    renameWindowFailed: 'Could not rename the window',
    shortcutFailed: 'Could not carry out the keyboard shortcut',
    pasteGivenUp:
      'The clipboard could not be read, so the paste and what you typed after it were not sent',
    openWindowFailed: 'Could not open the window',
    openedWindowNotListed:
      'The window opened, but the window list could not be read, so it may not show yet',
    /**
     * A `name_taken` refusal when opening a window, followed by how to get past
     * it: the default name is one the daemon numbers. The reason carries no closing period.
     */
    nameTakenOpenFailure: (reason: UiText | DisplayLine): string =>
      `${reason}. Choose another name, or leave the name empty to get a numbered one.`,
    detectionLoadFailed: 'Could not load the detection definition',

    // One summary per boundary-failure call site. Each names only the
    // operation that could not be carried out, so it stays true whatever the
    // cause turned out to be; the cause itself arrives as the detail. The
    // three that end in "so the view may be behind" are the ones where the
    // WebView itself knows it dropped a payload.
    boundarySessionEvent: 'Could not apply a session event, so the view may be behind',
    boundarySessionEvents: "Could not subscribe to the daemon's events",
    boundaryWindowList: 'Could not refresh the window list, so the view may be behind',
    boundaryChatChanged: 'Could not apply a chat update, so the view may be behind',
    boundaryThemes: 'Could not load the theme settings',
    boundaryDetectionsRefresh: 'Could not refresh the detection definitions',
    boundaryDetectionsList: 'Could not list the detection definitions',
    boundaryProfilesIncomplete: 'Not all launch profiles could be read',
    boundaryProfilesList: 'Could not list the launch profiles',
    boundaryRolesList: 'Could not list the roles',

    /**
     * Puts the count in front of the first diagnosis when a boundary failure
     * carries several. Leading rather than trailing: the detail is capped at
     * its tail, so a trailing count would be the first thing cut off.
     */
    boundaryDetailWithCount: (count: number, first: DisplayLine): string =>
      `${count} problems, first: ${first}`,
    /** A failed operation's summary followed by the reason it failed with. */
    operationFailure: (summary: UiText | DisplayLine, reason: DisplayLine): string =>
      `${summary}: ${reason}`,
  },

  banners: {
    connectionFailed: 'Cannot reach the daemon',
    windowSuperseded: 'Another client is operating this window',
    keymapLoadFailed: 'Could not load the keymap. Falling back to the default key bindings.',
    themesLoadFailed: 'Could not load the theme settings. Falling back to the built-in themes.',

    /** Plural form policy lives with the resource, not the machinery. */
    discardedKeymapEntries: (count: number): string =>
      count === 1
        ? 'Discarded 1 invalid keymap entry. That key falls back to its default binding.'
        : `Discarded ${count} invalid keymap entries. Those keys fall back to their default bindings.`,

    themeIssues: (count: number): string =>
      count === 1
        ? 'Excluded 1 invalid theme entry. That theme cannot be selected.'
        : `Excluded ${count} invalid theme entries. Those themes cannot be selected.`,

    restoreAvailable: (count: number, savedAtEpochS: number | null): string => {
      const subject = count === 1 ? '1 window' : `${count} windows`;
      const base = `${subject} from last time can be reopened`;
      const saved = recordedTimeOrNull(savedAtEpochS);
      return saved === null ? `${base}.` : `${base} (saved ${saved}).`;
    },
    restoreLoadFailed: 'Previous session could not be read.',
    daemonWindowsUnavailable:
      'Windows cannot be opened: the console host bundled with yagura (conpty.dll, OpenConsole.exe) is missing or damaged. Reinstall yagura.',

    /** Plural form policy lives with the resource, not the machinery. */
    approvalExpiredUnseen: (count: number): string =>
      `${count === 1 ? '1 permission request expired' : `${count} permission requests expired`} before you could answer.`,

    approvalDecisionFailed: 'Could not send your decision to the daemon. Please try again.',
    approverRegistrationRefused: `Approvals are unavailable: restart the daemon (yagura-daemon --shutdown). ${RESTART_CLOSES_ALL_WINDOWS}`,

    // What daemon recovery reports, and why the client settings that
    // drive it were not used.
    daemonReconnecting: 'Lost the connection to the daemon. Reconnecting…',
    daemonReconnectFailed: 'Could not reconnect to the daemon after several attempts.',
    daemonReconnected: 'Reconnected to the daemon',

    // The one line a blocking notice leads with; the sentence beneath it is its detail.
    noticeTitles: {
      startupEnvFailure: 'Started without a daemon',
      daemonReconnecting: 'Lost the connection to the daemon',
      daemonUnreachable: "Can't reach the daemon",
      daemonHealth: "Windows can't be opened",
      approverRegistrationRefused: 'Approvals are unavailable',
      daemonIncompatible: "The daemon can't be used with this version of yagura",
    },
    clientConfigLoadFailed:
      'Could not load the client settings. Falling back to the default reconnection settings.',

    // The connected daemon does not speak this build's wire revision, so
    // nothing but the revision probe is sent to it. Says neither older nor
    // newer: the GUI only knows the two revisions differ.
    daemonIncompatible: `This daemon can't be used with this version of yagura: restart it (yagura-daemon --shutdown). ${RESTART_CLOSES_ALL_WINDOWS}`,

    /** Enabled profiles whose program is installed as a Windows .cmd / .bat file, which they cannot run through. */
    profileNeedsNativeProgram: (names: readonly DisplayLine[]): string =>
      names.length === 1
        ? `${names[0] ?? ''} can't be used: it's installed as a Windows .cmd / .bat file.`
        : `${names.join(', ')} can't be used: they're installed as Windows .cmd / .bat files.`,

    // Why the system does not show yagura's desktop notices. No button opens
    // the system's settings: the sentence says where to look.
    desktopNoticesBlockedForApp:
      "Desktop notifications are turned off for yagura. To get them, turn on notifications for yagura in your system's notification settings.",
    desktopNoticesBlockedForUser:
      'Desktop notifications are turned off for all apps in your system settings.',
    desktopNoticesBlockedByPolicy:
      'Desktop notifications are turned off by a policy on this computer.',
    desktopNoticesNoServer:
      "Desktop notifications can't appear: no notification service is running in this desktop session.",

    // This GUI does not hold its instance's presence, so a later start does not bring it forward.
    guiPresenceUnavailable:
      "yagura couldn't confirm this is its only window, so starting yagura again may open a second window instead of switching to this one.",
    guiPresenceLost:
      'yagura can no longer confirm this is its only window, so starting yagura again may open a second window instead of switching to this one.',

    // Start-up could not work out which instance
    // this window belongs to, so no daemon was started or connected. The
    // rejected identifier comes from the environment and is never quoted
    // back here; the rules it broke are stated instead.
    invalidInstanceId:
      'YAGURA_INSTANCE is not a usable instance name, so yagura started without a daemon. An instance name is 1 to 16 characters of lowercase letters, digits and hyphens, and begins and ends with a letter or a digit. Correct the value, or unset YAGURA_INSTANCE to use the default instance, then start yagura again.',
    storeOverrideWithNamedInstance:
      'A named instance cannot run while YAGURA_STORE_DB is set, so yagura started without a daemon: both instances would open the same database, and whichever started last would discard the previous session saved by the other. Unset YAGURA_STORE_DB in this terminal and start yagura again.',
    // Older kernels cannot tell the daemon which process connected to it.
    unsupportedKernel:
      "yagura requires Linux kernel 6.5 or later. This system's kernel is older, so yagura started without a daemon. Upgrade the kernel, then start yagura again.",

    // The lead of the one notice listing the windows a restore could not open.
    restoreNotRestored: (count: number, lines: UiText): string =>
      `${count === 1 ? 'Not restored' : `Not restored (${count})`}: ${lines}`,
    // The lines of that notice, one per window; the external-text cap is measured on this.
    restoreNotRestoredLines: (lines: readonly (UiText | DisplayLine)[]): string => lines.join('; '),
    // Ends that notice when the lines that did not fit are only counted.
    restoreNotRestoredMore: (count: number): string => `+${count} more`,

    // The notice lane, the Notifications list and what is read out.
    actionsAvailable: 'Actions available',
    /** A card that later events of its kind were folded into: the latest event's sentence first. */
    noticeAndMore: (sentence: UiText | DisplayLine, count: number): string =>
      `${sentence} and ${count} more`,
    windowNeedsApproval: (name: DisplayLine): string => `“${name}” needs approval`,
    windowNeedsAnswer: (name: DisplayLine): string => `“${name}” needs an answer`,
    windowNeedsInput: (name: DisplayLine): string => `“${name}” needs input`,
    notificationsMore: (count: number): string => `+${count} more in Notifications`,
    // Read out, so the count is said as a number rather than the "+N" the chip shows.
    waitingForYouMoreAnnouncement: (count: number): string => `${count} more waiting for you`,
    notificationsMoreAnnouncement: (count: number): string => `${count} more in Notifications`,
    notifications: 'Notifications',
    notificationsUnseen: (count: number): string =>
      `Notifications, ${count > 9 ? '9+' : String(count)} new`,
    noNotifications: 'No notifications',
    clearNotifications: 'Clear',
    notificationSettings: 'Notification settings',
    // The band at the foot of the work surface; a different word from the bell's list.
    noticeLane: 'Notification bar',
    // A lane card's name: its whole sentence, then what pressing it does.
    laneCardName: (sentence: UiText | DisplayLine, action: UiText | DisplayLine): string =>
      `${sentence}, ${action}`,
    // The short count on a lane card or a count of cards left over; the whole sentence is the name.
    laneCount: (count: number): string => (count > 99 ? '99+' : `+${count}`),
    showInNotifications: 'Show in Notifications',
    screenReaderAnnouncements: 'Screen reader announcements',
    // Names each tone's icon, so a tone is never told by colour alone.
    noticeTones: { info: 'Information', warning: 'Warning', error: 'Error' },
    noticeDetails: 'Details',
    // Marks a notice in the list that came after the list was last opened.
    noticeNew: 'New',
  },

  hints: {
    noWindows: 'No windows are open yet',
    interruptWindow: 'Interrupt the process',
    whyUnknown: 'Why is the status unknown?',
    dismissNotice: 'Dismiss this notice',
    tileWindows: 'Tile windows',
    restoreAlreadyOpen: 'Already open',
    restoreNoteExecution: 'Running state and unsaved output are not restored.',
    restoreNoteUnselected:
      "Windows you don't restore now won't be offered again after the daemon's next restart.",
    restoreChooseFirst: 'Choose at least one window',

    // Why the interrupt button is disabled. The two reasons are
    // separate facts -- nothing is left to interrupt, versus nothing is known
    // about what the window is doing -- so they stay separate sentences.
    interruptUnavailableExited: 'Cannot interrupt: the process has already exited',
    interruptUnavailableUnknown: "Cannot interrupt: this window's state is unknown",

    // Told in the menu of a window whose child is connected to
    // yagura over MCP.
    mcpConnected: 'Connected to yagura',

    // Told in the menu of a window whose CLI was given hooks but whose
    // status reports are not arriving.
    statusReportsMissing:
      "Status reports from this CLI aren't arriving. yagura is reading the screen only.",
  },

  formats: {
    /** When a notification event was recorded, `HH:mm` in local time. */
    eventTime: (date: Date): string => EVENT_TIME.format(date),
    /** When a chat message was posted, in the system locale's hours and minutes. */
    chatPostedAt: (atMs: number): string => CLOCK_TIME.format(atMs),
    /** When something was recorded, local `YYYY-MM-DD HH:mm`; `null` for no plausible time. */
    recordedTime,
    windowListTitle: (label: DisplayLine, count: number): string => `${label} (${count})`,

    restoreSelectionCount: (selected: number, total: number): string =>
      `${selected} of ${total} selected`,

    /** The parts that are there, in order, on one line; `null` when none is. */
    joinedParts: (parts: readonly (UiText | DisplayLine | null)[]): string | null => {
      const present = parts.filter((part) => part !== null && part !== '');
      return present.length === 0 ? null : present.join(PART_SEPARATOR);
    },

    /** The label of the button that reopens the checked windows. */
    restoreConfirm: (count: number): string =>
      count === 1 ? 'Reopen 1 window' : `Reopen ${count} windows`,

    /** The tooltip of a window's waiting-messages mark. */
    queuedMessages: (count: number): string =>
      `${count} queued ${count === 1 ? 'message' : 'messages'} — delivered on its next turn`,

    /** How long a window has waited or been in its status, in whole minutes; short, for the end of a row. */
    waitedFor: (minutes: number): string => {
      if (minutes < 1) {
        return 'Just now';
      }
      const hours = Math.floor(minutes / 60);
      return hours < 1 ? `${minutes} min` : `${hours} h ${minutes % 60} min`;
    },
    /** The same as a sentence, for a screen reader. */
    waiting: (waited: UiText): string => `Waiting: ${waited}`,

    /** A sidebar row's accessible name: the window's name and its status word. */
    windowRow: (name: DisplayLine, status: UiText): string => `${name}, ${status}`,
    /** A sidebar row's accessible name when the window waits for the user's permission. */
    windowRowAwaitingPermission: (label: UiText): string => `${label}, waiting for your permission`,
    /** The same once the user has looked at the window that waits and gone on. */
    windowRowSeen: (label: UiText): string => `${label}, seen`,

    /** Where a window runs. */
    windowHeaderVendorCwd: (vendor: DisplayLine, cwd: DisplayLine): string => `${vendor} in ${cwd}`,
    windowHeaderCwd: (cwd: DisplayLine): string => `In ${cwd}`,
    /** A status word followed by the short reason the status is unknown. */
    statusWithUnknownReason: (status: UiText, reason: UiText): string =>
      `${status}${PART_SEPARATOR}${reason}`,
    /** Why a status is unknown, followed by the warning the detection definition left. */
    unknownExplanationWithWarning: (explanation: UiText, warning: DisplayLine): string =>
      `${explanation} (${warning})`,
    /** Joins sentences into one text, ending each that lacks one with a full stop. */
    sentences: (parts: readonly (UiText | DisplayLine)[]): string =>
      parts.map((part) => (/[.!?]$/.test(part) ? part : `${part}.`)).join(' '),
  },

  /**
   * Why a window's status is Unknown, in the three forms the sidebar suffix,
   * the title-bar/tooltip explanation, and the chat delivery chip each need.
   * Top-level rather than nested under `statusLabels`, so that group keeps
   * its own key-set equality contract.
   */
  unknownReasons: {
    short: {
      no_definition: 'No definition',
      no_rule_matched: 'No rule matched',
      screen_lost: 'Screen lost',
      detector_stopped: 'Detector stopped',
      not_yet_judged: 'Not judged yet',
      declared_unknown: 'Reported unknown',
    },
    explanation: {
      no_definition:
        "No usable detection definition is assigned, so the status can never be detected. Assign one with open_window's detection argument or fix the profile.",
      no_rule_matched:
        'The screen matches no rule of the detection definition. Look at the window; messages stay refused until a rule matches or the definition settles this window on time alone.',
      screen_lost:
        'The screen model was lost and has not been trusted again. Look at the window; the status recovers once the window settles on a state that accepts input.',
      detector_stopped:
        'Detection stopped reporting for this window. Close the window and open it again.',
      not_yet_judged: 'The window just opened and nothing has been judged yet. Wait for output.',
      declared_unknown:
        'A detection rule or a status event reported the status as unknown. Look at the window.',
    },
    chatWord: {
      no_definition: 'no definition',
      no_rule_matched: 'no rule matched',
      screen_lost: 'screen lost',
      detector_stopped: 'detector stopped',
      not_yet_judged: 'not judged yet',
      declared_unknown: 'reported unknown',
    },
  },

  /** How a key combination is written: the modifier names, and the parts joined into one text. */
  keyNames: {
    cmd: 'Cmd',
    ctrl: 'Ctrl',
    option: 'Option',
    alt: 'Alt',
    shift: 'Shift',
    win: 'Win',
    chord: (parts: readonly (UiText | DisplayLine)[]): string => parts.join('+'),
  },

  menus: {
    theme: 'Theme',
    rename: 'Rename…',
    closeWindow: 'Close…',
    moveUp: 'Move up',
    moveDown: 'Move down',
    openPlan: 'Open plan in the Board',
    continueInAnotherCli: 'Continue in another CLI…',
    // Names what the menu only tells about the window.
    continues: 'Continues',
    cli: 'CLI',
    folder: 'Folder',
    room: 'Room',
    windowId: 'Window ID',
    copy: 'Copy',
    paste: 'Paste',
    // Why a menu item cannot act now.
    alreadyFirst: 'Already first in its part of the list',
    alreadyLast: 'Already last in its part of the list',
    copyNeedsSelection: 'Select text to copy',
    transcriptNeverTold:
      "This window's CLI doesn't tell yagura where the transcript of its conversation is.",
    transcriptAwaited:
      "yagura doesn't know where this conversation's transcript is. It may become known after the first exchange ends. A transcript in a shared folder can't be handled.",
  },

  /** Continuing a window's work in a new window of another CLI, which reads the conversation's transcript. */
  continuing: {
    title: (name: DisplayLine): string => `Continue ${name} in another CLI`,
    intro: (name: DisplayLine): string =>
      `Opens a new window whose CLI reads the transcript of ${name} and goes on with its work. ${name} stays open and keeps running.`,
    cliLegend: 'Continue in',
    cliTakesNoRequestShort: "Can't take a request at launch",
    cliTakesNoRequestWhy:
      "This profile doesn't say how its CLI is given a request when it starts, so the transcript can't be handed to it.",
    cliLimitedShort: "Can't take a request here",
    cliLimitedWhy:
      "On this computer, this profile can't give its CLI a request when it starts. See Settings › Profiles.",
    folderHelp: (name: DisplayLine): string => `Left empty, it is the folder of ${name}.`,
    requestLabel: 'Next request',
    requestHelp: 'Sent as the first request of the new window, together with the place above.',
    requestPlaceholder: 'e.g. Go on with the tests that are left.',
    placeHeading: 'What is handed over',
    placeLabel: 'Transcript',
    realPlaceLabel: 'A link, which leads to',
    handedPlaceLabel: 'Given to the new CLI as',
    environmentLabel: 'WSL distribution',
    readingPlace: 'Looking up where the transcript is…',
    /** Beside the place, since a CLI tells the place of a new conversation late. */
    mayBePrevious:
      'Right after you switch conversations in the window, this may still be the transcript of the previous one.',
    outsideUsual:
      "This is outside the folder where this window's CLI usually keeps its transcripts. Make sure it is the file you mean.",
    /** `leadsTo` is `null` when the daemon did not say. */
    linkedUsual: (leadsTo: DisplayLine | null): string =>
      `The folder where this window's CLI usually keeps its transcripts is a link${leadsTo === null ? '' : `, which leads to ${leadsTo}`}. Make sure the transcripts are meant to be there.`,
    /** What handing the place over means, each a line of its own. */
    disclosures: {
      readsAll: 'The new CLI can read the whole original conversation.',
      mayBeSent:
        "What it reads may be sent to that CLI's provider, including any secrets in the conversation.",
      placeOnly: 'yagura hands over only the place of the file. It never opens the file.',
    },
    changed:
      'The transcript was no longer as shown, so nothing was opened. Check the place below, then open again.',
    /** Why the place cannot be handed over. */
    blocks: {
      missing: "There is no file at this place, so it can't be handed over.",
      not_a_file: "What is at this place isn't an ordinary file, so it can't be handed over.",
      on_network:
        "This place is, or may be, on another computer or a shared folder, so it can't be handed over.",
      environment_unknown:
        "yagura can't tell which environment this place belongs to, so it can't be handed over.",
      not_convertible:
        "yagura can't work out a path by which the new CLI is sure to read the same file, so it can't be handed over. Choose a CLI that runs where this one does.",
      unreadable: "yagura couldn't check this place, so it can't be handed over.",
      timed_out:
        "Checking this place took too long, so it can't be handed over. The environment it belongs to may not be answering.",
    },
    checkAgain: 'Check again',
    placeFailed: 'Could not look up the transcript',
    chooseCli: 'Choose a CLI to continue in',
    writeRequest: 'Write the next request',
    requestTooLong: 'The next request is too long. Shorten it.',
    openButton: 'Open and hand over',
    opening: 'Opening…',
    openFailed: 'Nothing was handed over. Could not open the window',
    resultTitle: (name: DisplayLine): string => `Continuing ${name}`,
    unconfirmedHeading: 'Not confirmed yet',
    unconfirmed: (name: DisplayLine | null): string =>
      `${name ?? 'The new window'} is open, but its CLI hasn't reported that it started on the request. It may be waiting for an answer, such as whether to trust the folder. Look at the new window.`,
    receivedHeading: 'Received',
    received: (name: DisplayLine | null): string =>
      `The CLI in ${name ?? 'the new window'} reported that it started on the request.`,
    failedHeading: 'Not received',
    ended: (exitCode: number | null): string =>
      exitCode === null
        ? 'The new window ended before its CLI reported that it started on the request.'
        : `The new window ended with code ${exitCode} before its CLI reported that it started on the request.`,
    gone: 'The new window was closed before its CLI reported that it started on the request.',
    goToWindow: 'Go to the new window',
    close: 'Close',
    /** What the window menu says of a window that goes on with another's work. */
    factUnconfirmed: (name: DisplayLine): string => `${name}. Not confirmed as received yet`,
    factReceived: (name: DisplayLine): string => `${name}. Received`,
  },

  /**
   * The Chat drawer, its delivery chips, its halt banner and its badge. A
   * group of its own so the confirmation wording the drawer needs does not
   * enter `buttons` / `dialogs`, whose key sets are frozen elsewhere.
   */
  chat: {
    panelTitle: 'Chat',
    closePanel: 'Close chat',
    rosterLabel: 'In this room',
    participantsSummary: (count: number): string => `Participants (${count})`,
    /** How many participants the line has no room for; pressing it lists them all. */
    moreParticipants: (count: number): string => `+${count}`,
    messagesLabel: 'Messages',
    emptyMessages: 'No messages in this room yet.',
    /** On top of the messages when more arrived meanwhile than are read at once. */
    earlierLeftOut: 'Earlier messages are not shown: too many arrived since you were here.',
    inputPlaceholder: 'Write to the room. Type @ to pick a participant.',
    /** The composer's name; the placeholder is not a name. */
    inputLabel: (room: DisplayLine): string => `Message to ${room}`,
    sendButton: 'Send',
    moreSendOptions: 'More ways to send',
    broadcastItem: 'Send to everyone…',
    /** Why Send and To everyone cannot act: the box is empty, or a post is on its way. */
    writeFirst: 'Write a message first',
    sending: 'Sending…',
    sendHint: 'Enter sends, Shift+Enter adds a line',
    haltedHint: 'Your message clears the halt',
    broadcastMarker: 'To everyone',
    needsYouBadge: 'The chat room needs you',
    resizeDrawer: 'Chat width',
    newMessages: (count: number): string =>
      count === 1 ? '1 new message' : `${count} new messages`,
    showWindows: 'Show windows',
    noWindowsInRoom: 'No windows in this room',

    // The senders that are no window. A window called like one of them is shown with its ID.
    senderYou: 'You',
    senderExternal: 'External',
    senderYagura: 'yagura',
    // What the icon beside each of them says. No window has one, whatever its name.
    kindYou: 'the user',
    kindExternal: 'a caller that is no window',
    kindYagura: 'the application itself',
    // After the name of the sender of a message to the user: before and after the user wrote back.
    asksYou: 'asks you',
    askedYou: 'asked you',
    // Who wrote a message, as a reading tool says it. What kind of sender it is and a window's ID
    // go ahead of its name, so that no name passes for another kind or for another window.
    windowSender: (name: DisplayLine, id: DisplayLine | null): string =>
      id === null ? `Window ${name}` : `Window ${id}, ${name}`,
    ownSender: (name: UiText, kind: UiText): string => `${name}, ${kind}`,
    /** What a reading tool calls a message. That it is to the user is told ahead of any name. */
    messageLabel: (sender: UiText, toUser: 'asks' | 'asked' | null, postedAt: UiText): string =>
      `${toUser === null ? '' : toUser === 'asks' ? 'Asks you: ' : 'Asked you: '}${sender}, ${postedAt}`,
    showWholeMessage: 'Show all',
    showStartOfMessage: 'Show less',
    codeLabel: 'Code',

    haltedRepetition:
      'The room stopped: repeated exchange. The same message came back too many times. Write something to start it again.',
    haltedTurnBudget:
      'The room stopped: turn budget spent. The participants used up the messages allowed since your last one. Write something to start it again.',
    haltedUnknown: 'The room stopped. Write something to start it again.',

    /** `mentions` arrive written as mentions (`@name`), in the order the daemon reported them. */
    unresolvedMentions: (mentions: readonly DisplayLine[]): string =>
      `Not delivered to ${englishList(mentions)}: no one in this room has ${
        mentions.length === 1 ? 'that name' : 'those names'
      }. The message stays in the room.`,

    /** The post waits in the window's inbox until its CLI takes it, which can be at its next turn. */
    deliveryPending: 'Queued',
    deliveryTaken: 'Delivered',
    /** Before the names of the windows; from two on it counts them, as a name can hold a comma. */
    deliveredTo: (count: number): string =>
      count === 1 ? 'Delivered to' : `Delivered to ${count}:`,
    deliveryUndeliveredUnknown: 'Not sent (status unknown)',
    /** The reason-aware variant, shown when the daemon reported why the addressed window's status is unknown. */
    deliveryUndeliveredUnknownReason: (word: UiText): string =>
      `Not sent (status unknown: ${word})`,
    deliveryUndeliveredHalted: 'Not sent (room halted)',
    deliveryUndeliveredExhausted: 'Not sent (too many deliveries)',
    deliveryUndeliveredRestart: 'Not sent (daemon restarted)',
    deliveryUnknown: 'Unknown delivery state',

    broadcastConfirmTitle: 'Send to everyone?',
    broadcastConfirmMessage: 'This message goes to every participant in the room. Continue?',
    broadcastConfirmLabel: 'Broadcast',

    // The room switch menu and the room-aware broadcast confirmation.
    roomsHeading: 'Rooms',
    roomParticipantCount: (count: number): string =>
      count === 0 ? 'no participants' : count === 1 ? '1 participant' : `${count} participants`,
    roomStoppedLabel: 'Room stopped',
    roomNeedsYouLabel: 'This room needs you',
    broadcastConfirmRoomMessage: (name: DisplayLine): string =>
      `This message goes to every participant in the chat room “${name}”. Continue?`,

    // The current room's menu and its confirmations.
    roomActionsLabel: 'Room actions',
    clearHistoryItem: 'Clear history…',
    deleteRoomItem: 'Delete room…',
    deleteMainRoomNote: "The main room can't be deleted.",
    deleteRoomWithWindowsNote: "Close this room's windows first.",
    clearHistoryConfirmTitle: (name: DisplayLine): string => `Clear the history of “${name}”?`,
    clearHistoryConfirmMessage:
      "Every message in this room is deleted, and messages a window has not received yet are taken back. This can't be undone.",
    clearHistoryConfirmLabel: 'Clear history',
    deleteRoomConfirmTitle: (name: DisplayLine): string => `Delete the room “${name}”?`,
    deleteRoomConfirmMessage:
      "The room and all its messages are deleted. If a window in this folder uses chat later, the room comes back empty. This can't be undone.",
    deleteRoomConfirmLabel: 'Delete room',
  },

  /**
   * The Board page: its heading with the list of plans, the columns, the details of
   * a task and what it is read in; the role table editor; and one label per assignment
   * source. The source keys are the ones `assignmentSourceKey` returns, looked up by that value.
   */
  plans: {
    noOwnerBanner:
      'No open window owns this plan, so no agent can update it. Assign a window to take it over.',
    // Under the plan's name, and the menu item that opens the windows that can take it over.
    ownerLine: (name: DisplayLine): string => `Owner: ${name}`,
    changeOwner: 'Change owner…',
    planMenu: 'Plan menu',
    choosePlan: 'Choose a plan',
    assignOwnerFailed: 'Could not assign that window as the owner. It may have closed.',
    applyAssignmentButton: 'Apply',
    clearAssignmentButton: 'Reset to default',
    // Why a Board button cannot act now.
    applyNeedsProfile: 'Choose a profile first',
    nothingToReset: 'This task already uses its default',
    nothingToDiscard: 'No assignment changes to discard',
    deletePlanItem: 'Delete plan…',
    deletePlanButton: 'Delete plan',
    deletePlanConfirmTitle: (title: DisplayLine): string => `Delete the plan “${title}”?`,
    deletePlanConfirmMessage:
      'Its tasks and their assignments are removed. Windows it opened stay open.',
    addRoleButton: 'Add role',
    removeRoleButton: 'Remove role',
    sourceUser: 'Set by you',
    sourceParent: 'Set by the plan',
    sourceRole: 'From the role',
    sourceDefault: 'From the default role',
    sourceUnassigned: 'Unassigned',
    reportSucceeded: 'Succeeded',
    reportFailed: 'Failed',

    // How far the plan is, and the columns.
    /** `underWay` counts the ones that wait too, so what waits is told as a part of it. */
    progress: (done: number, total: number, underWay: number, waiting: number): string =>
      `${done} of ${total} done${underWay === 0 ? '' : `, ${underWay} under way`}${
        waiting === 0 ? '' : `, ${waiting} waiting for you`
      }`,
    /** The same in the list of plans, where a plan that was not read yet has only its size. */
    doneOfTotal: (done: number, total: number): string => `${done} of ${total} done`,
    taskCount: (count: number): string => (count === 1 ? '1 task' : `${count} tasks`),
    otherPending: (count: number): string =>
      count === 1
        ? '1 other plan is waiting for your review'
        : `${count} other plans are waiting for your review`,
    stageNow: 'Now',
    stageNext: 'Next',
    stageDone: 'Done',
    stageNowEmpty: 'No task is under way.',
    stageNextEmpty: 'No task is left to start.',
    stageDoneEmpty: 'No task is done yet.',

    // A card, and the details of its task.
    taskWindowClosed: 'Window closed',
    /** What an unstarted task waits for: the first task by its title, and how many more. */
    startsAfter: (title: DisplayLine, more: number): string =>
      `Starts after “${title}”${more === 0 ? '' : ` and ${more} more`}`,
    startsOnApproval: 'Starts once you approve the plan',
    startsAnyTime: 'Ready to start',
    /** Its window would not open; the details say why. */
    startsRefused: "Can't start with its profile",
    taskDetails: (title: DisplayLine): string => `Details of “${title}”`,
    taskPaneWidth: 'Details width',
    taskPaneRegion: 'Details',
    closeDetails: 'Close details',
    detailStartsAfter: 'Starts after',
    detailStartsAfterNone: 'No other task',
    detailRole: 'Role',
    detailAssignment: 'Runs with',
    detailWrites: 'Writes',
    detailReport: 'Report',

    // The full report or the instruction of a task, read in the place of its details.
    openReportButton: 'Full report',
    openInstructionButton: 'Instruction',
    instructionChangedNote: 'It has changed since you looked at this plan.',
    readerBack: 'Back to the details',
    readerReportHeading: 'Report',
    readerInstructionHeading: 'Instruction',
    readerReportRegion: 'Report text',
    readerInstructionRegion: 'Instruction text',
    readingReport: 'Reading the report…',
    readingInstruction: 'Reading the instruction…',
    loadMoreButton: 'Load more',
    loadingMoreButton: 'Loading…',
    readerProgress: (shown: UiText, total: UiText): string => `${shown} of ${total}`,
    /** A text size: bytes below 1 KB, else kilobytes of 1,024 bytes with one decimal. */
    textSize: (bytes: number): string =>
      bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} KB`,
    reportEnd: 'End of report',
    instructionEnd: 'End of instruction',
    reportGoneTitle: 'The full report is no longer available.',
    reportGoneDetail: 'The summary beside the task is all that remains.',
    instructionGoneTitle: 'This instruction is no longer available.',
    instructionGoneDetail: "The plan's owner can give the task a new one.",
    reportReadFailed: "Couldn't read the report.",
    instructionReadFailed: "Couldn't read the instruction.",
    readFailedDetail: "yagura's daemon did not answer.",
    copyReportButton: 'Copy report',
    copyInstructionButton: 'Copy instruction',
    copiedBubble: 'Copied',
    copyFailedBubble: "Couldn't copy",
    copyNeedsAll: 'Load the rest first to copy the whole text',
    newerReport: 'This task has a newer report.',
    newerInstruction: 'This task has a newer instruction.',
    showNewerReport: 'Show newer report',
    showNewerInstruction: 'Show newer instruction',
    showingNewerReport: 'Showing the newer report.',
    showingNewerInstruction: 'Showing the newer instruction.',

    // The review notices above the columns, the word for it beside the plan's name, and the
    // tags on tasks added or changed after approval.
    reviewPendingTitle: 'Waiting for your review.',
    reviewPendingDetail:
      'Open each task to check what it runs with. No task window can open until you approve this plan. Tasks added or changed after that open without another approval.',
    // In their place while the plan is not what the user looked at.
    reviewRewrittenTitle: (count: number): string =>
      `${count === 1 ? '1 task has' : `${count} tasks have`} changed since you looked at this plan.`,
    reviewRewrittenDetail: 'Open the tasks marked New or Changed to check them before you approve.',
    reviewRewrittenRemoved: (title: DisplayLine, more: number): string =>
      `Taken out: “${title}”${more === 0 ? '' : ` and ${more} more`}.`,
    planGoneTitle: (title: DisplayLine): string => `“${title}” was deleted.`,
    planGoneDetail: 'Choose another plan from the name above.',
    planApproved: 'Approved',
    reviewChangedTitle: 'Changed since you approved it.',
    reviewChangedDetail:
      "The tasks marked New or Changed were added or changed by the plan's owner. They open as planned; open a task to change what it runs with before its window opens.",
    approvePlanButton: 'Approve plan',
    approvePlanBlockedHint: 'Apply or discard your assignment changes before approving the plan.',
    discardAssignmentButton: 'Discard',

    // The list of plans: the marks told in words beside a title, and what an owner window's menu names.
    /** The title of the plan the menu opens, drawn after its reference: the part that is cut short first. */
    windowBadgeTitle: (planTitle: DisplayLine): string => `${PART_SEPARATOR}${planTitle}`,
    /** How many other references the window's plans carry. */
    windowBadgeOthers: (count: number): string => `+${count} more`,
    planPendingTag: 'Needs review',
    planUnseenTag: 'Changed',
    planUnappliedTag: 'Unapplied',
    noPlansTitle: 'No plans yet',
    noPlansDetail: 'Plans appear here when an AI in one of your windows makes one.',
    reviewMarkNew: 'New',
    reviewMarkChanged: 'Changed',

    // The sidebar's Plans badge tooltip: which kind of attention (pending
    // review, or changed since approval) and how many plans, pluralized.
    plansAttentionBadge: (isPending: boolean, count: number): string =>
      isPending
        ? count === 1
          ? '1 plan is waiting for your review'
          : `${count} plans are waiting for your review`
        : count === 1
          ? '1 plan changed since you approved it'
          : `${count} plans changed since you approved them`,

    // The role table's default role picker; the first option picks none.
    defaultRoleLabel: 'Default role',
    defaultRoleNone: 'None',
    defaultRoleHint: 'Used for any task whose role is missing or not in this list.',
    /** Under a role row, and on a task card: the profile cannot take a task's instruction at launch here. */
    roleLaunchLimited: (profile: DisplayLine, guidance: DisplayLine | null): string =>
      `On this computer, tasks with this role can't open a ${profile} window, because their instruction is handed over at launch.${
        guidance === null ? '' : ` ${guidance}`
      }`,
    taskOpenLimited: (profile: DisplayLine, guidance: DisplayLine | null): string =>
      `Can't open on this computer: ${profile} takes no instruction at launch here.${
        guidance === null ? '' : ` ${guidance}`
      }`,

    // A role row's prompt: the folded mark, the field, the counter and the notes.
    rolePromptSummary: 'Prompt',
    rolePromptMarkNone: 'No prompt',
    rolePromptMarkUnreadable: "Can't read",
    rolePromptMarkNotRead: 'Not read',
    /** On a folded row whose prompt file waits in roles/removed/, to be moved into place or back. */
    rolePromptMarkWaiting: 'Waiting',
    /** The size on a folded row: bytes below 1 KB, else kilobytes of 1,024 bytes with one decimal. */
    rolePromptSize: (bytes: number): string =>
      bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} KB`,
    rolePromptCounter: (bytes: number, limit: number): string =>
      `${COUNT.format(bytes)} / ${COUNT.format(limit)} bytes`,
    /** Under the field: where the text is saved. A row with no name yet has no file name to show. */
    rolePromptSavedAs: (name: DisplayLine): string =>
      name.length === 0
        ? 'Saved in roles/ next to roles.toml, under the role name'
        : `Saved as roles/${name}.md next to roles.toml`,
    rolePromptPlaceholder: 'What done means for this role, and how to check it.',
    rolePromptFieldLabel: (name: DisplayLine): string => `Prompt for ${name}`,
    rolePromptReading: 'Reading the prompt…',
    rolePromptDelivery:
      "A window gets this text when it starts. Over 10,000 bytes (the bundled CLIs' limit), or in Grok, it gets a line telling it to read the text with get_role instead.",
    rolePromptAdvice:
      "Write what done means and how to check it. A prompt cannot forbid anything; use the plan's writes and the CLI's permissions for that.",
    rolePromptFiles:
      'Renaming this role takes its prompt with it. Removing the role moves its prompt to roles/removed/; nothing is deleted.',
    /** Over the field of a row whose profile does not set up yagura's MCP. */
    rolePromptNotRead:
      "Windows of this profile may never see this prompt: it doesn't set up yagura's MCP for them. Pick a launch profile that does, or keep this text for later.",
    /** Why a prompt file could not be read, by kind; every line names the file and what saving does. */
    rolePromptUnreadable: {
      io: (name: DisplayLine): string =>
        `roles/${name}.md could not be opened or read, so windows with this role get no prompt. Saving here moves it to roles/removed/ first.`,
      too_large: (name: DisplayLine, limit: number): string =>
        `roles/${name}.md is larger than ${COUNT.format(limit)} bytes, so windows with this role get no prompt. Saving here moves it to roles/removed/ first.`,
      not_utf8: (name: DisplayLine): string =>
        `roles/${name}.md is not UTF-8 text, so windows with this role get no prompt. Saving here moves it to roles/removed/ first.`,
      empty: (name: DisplayLine): string =>
        `roles/${name}.md has no text in it, so windows with this role get no prompt. Saving here moves it to roles/removed/ first.`,
      forbidden_char: (name: DisplayLine): string =>
        `roles/${name}.md has a character a prompt can't hold, so windows with this role get no prompt. Saving here moves it to roles/removed/ first.`,
    },
    /** Over the field of a row whose prompt waits in roles/removed/; the file name is the row's own. */
    rolePromptWaiting: (name: DisplayLine): string =>
      `This role's prompt is still in roles/removed/: it couldn't be moved to roles/${name}.md, perhaps because another program has the file open. yagura moves it the next time it reads the roles. Saving here keeps that text in roles/removed/.`,
    /** After a save of the roles, naming the rows whose prompt waits to be moved. */
    roleSavedWaitingTitle: (names: readonly DisplayLine[]): string =>
      names.length === 1
        ? `Saved the roles. The prompt of ${names[0]} is waiting to be moved.`
        : `Saved the roles. The prompts of ${names.slice(0, -1).join(', ')} and ${names[names.length - 1]} are waiting to be moved.`,
    roleSavedWaitingDetail: (names: readonly DisplayLine[]): string =>
      names.length === 1
        ? `It's in roles/removed/ and couldn't be moved to roles/${names[0]}.md, perhaps because another program has the file open. yagura moves it the next time it reads the roles.`
        : "They're in roles/removed/ and couldn't be moved to their roles/<name>.md files, perhaps because another program has them open. yagura moves them the next time it reads the roles.",
    /** After a save of one prompt that found text it had not seen and moved it aside. */
    rolePromptSavedTitle: (name: DisplayLine): string => `Saved the prompt for ${name}.`,
    rolePromptMovedAsideDetail: (name: DisplayLine): string =>
      `roles/${name}.md had changed since you opened it, so the earlier text was moved to roles/removed/. Nothing was deleted.`,
    /** One sentence for the notification log, which keeps a single line per event. */
    roleSaveNoticeSentence: (title: UiText, detail: UiText): string => `${title} ${detail}`,
    /** Shown where Save is, while a prompt is over the limit. */
    rolePromptTooLarge: (limit: number): string =>
      `A prompt is over ${COUNT.format(limit)} bytes. Shorten it before saving.`,

    // A profile's Model aliases in Settings: the model each alias of the profile stands for.
    modelAliasColumn: 'Alias',
    modelValueColumn: 'Model',
    modelShippedColumn: 'Shipped',
    modelChoicesFromProfile: 'Choices from this profile',
    modelChoicesFromCommand: 'Models from',
    modelChoicesFetchedAt: (fetchedAtMs: number): string =>
      `${PART_SEPARATOR.trimStart()}fetched ${CLOCK_TIME.format(fetchedAtMs)}`,
    modelChoicesFetching: 'Listing models…',
    modelChoicesFailed: (reason: UiText | DisplayLine): string =>
      `Could not read the model list: ${reason}. You can still type model names.`,
    /** One model of the list: its id, then its display name when the list gives one. */
    modelChoiceOption: (id: DisplayLine, label: DisplayLine | null): string =>
      label === null ? `${id}` : `${id}${PART_SEPARATOR}${label}`,
    modelChoicesOverdueReason: 'the request timed out',
    modelOtherOption: 'Other…',
    modelEditedMark: 'edited',
    saveModelAliasesButton: 'Save',
    discardModelAliasesButton: 'Discard',
    refreshModelChoices: 'Refresh',
    refreshingModelChoices: 'Refreshing…',
    resetToShippedLabel: 'Reset to the shipped value',
    alreadyShippedValue: 'Already the shipped value',
    modelForAliasLabel: (alias: DisplayLine): string => `Model for ${alias}`,
  },

  settings: {
    panelTitle: 'Settings',
    sectionsNav: 'Settings sections',
    appearanceSection: 'Appearance',
    rolesSection: 'Roles',
    rolesDescription:
      'A role gives a task or a new window its CLI, its model and a prompt. Changes are kept in roles.toml.',
    /** Heads the row of a role that has no name yet. */
    roleUnnamed: 'New role',
    /** What a role does: its CLI, then the model and the effort that are set. */
    roleOpensWith: (assignment: UiText): string => `Opens its windows with ${assignment}.`,
    roleWithoutCli: 'Has no CLI yet; choose one in its fields.',
    roleShowFields: 'Edit',
    roleHideFields: 'Hide fields',
    /** The state of a role's prompt, on the role's row. */
    rolePromptState: (mark: UiText): string => `Prompt: ${mark}`,
    appearanceDescription:
      'The app theme colors the frame, the sidebar and the panels. Each window can keep a terminal theme of its own.',
    appearanceThemeHeading: 'App theme',
    appearanceThemeNote: 'Also colors every terminal that has no theme of its own.',
    appearanceSystemNote: 'Follows the light or dark setting of your system.',
    appearanceLightNote: 'Dark text on a light ground.',
    appearanceDarkNote: 'Light text on a dark ground.',
    appearanceUserThemeNote: 'From themes.toml.',
    appearanceThemesFileHeading: 'Themes file',
    appearanceThemesFileNote: 'Your own themes, read when yagura starts.',
    appearanceCopyPath: 'Copy path',
    appearanceNoThemesFile: 'This instance has no config folder, so no themes file is read.',
    appearanceVendorHeading: 'Terminal theme by vendor',
    appearanceVendorRowNote: 'What its terminals are colored with',
    appearanceNoVendorThemes:
      'No vendor has a theme of its own, so every window follows the app theme.',
    appearanceVendorNote:
      'Set per vendor in themes.toml. To change one window, use Theme for this window in its window menu.',
    profilesSection: 'Profiles',
    profilesDescription:
      'A profile says how a CLI is started; neither you nor an agent can open a window from one that is off. Your changes are kept in your own file, and everything else follows the version of yagura you run.',
    profileEnabled: 'Enabled',
    profileDisabled: 'Disabled',
    profileReady: 'Ready',
    profileNotFound: 'Not found',
    profileUnavailable: 'Unavailable',
    /** What the row of a profile does, whatever its state. */
    profileRowNote: (name: DisplayLine): string =>
      `Lets you and your agents open windows with ${name}.`,
    profileCannotStart: (reason: UiText | DisplayLine): string => `Can't start: ${reason}`,
    /** Why a profile cannot be launched, as `profileCannotStart` tells it. */
    profileUnavailableReason: {
      not_found: 'the program this profile runs could not be found',
      metacharacter:
        'the command line contains a character the Windows command interpreter would change',
      no_command: 'no command is set for this operating system',
      no_default_shell: 'no default shell was found when the daemon started',
      needs_native_program:
        "yagura passes messages to this CLI as arguments, which a Windows .cmd / .bat file can't carry unchanged",
      invalid_detection: "the profile names a detection definition by a name that isn't valid",
    },
    /** The visible text is the accessible name, so the two buttons differ for a screen reader too. */
    profileCopyCommand: 'Copy command',
    profileCopyInstallGuide: 'Copy install guide address',
    /** Labels the page a profile's guidance points to; shown as text to copy, not a link. */
    profileInstallGuide: 'Install guide',
    profileSwitchLabel: (name: DisplayLine): string => `Use ${name}`,
    /** A launchable profile that lacks a capability here: the heading, one line per capability, the page. */
    profileLimitsHeading: "On this computer, this profile can't take:",
    /** One line per capability this build knows; any other one is told by the daemon's reason. */
    profileLimitItem: {
      model: 'a model',
      effort: 'an effort level',
      launch_prompt:
        "a request at launch, so it can't be used for task windows or for a handoff that opens a new window",
      launch_context: "the room's introduction and the note naming the window's role, at launch",
    },
    profileLimitGuide: 'More information',
    profileCopyLimitGuide: 'Copy address of the page',

    /** List and plural form policy lives with the resource, not the machinery. */
    profileUsedByRoles: (roles: readonly DisplayLine[]): string => {
      const listed = englishList(roles);
      return roles.length === 1
        ? `Used by the role ${listed}. Its tasks cannot open windows while this profile is disabled.`
        : `Used by the roles ${listed}. Their tasks cannot open windows while this profile is disabled.`;
    },
    profileUpdateFailed: (id: DisplayLine, reason: DisplayLine, isEnabled: boolean): string =>
      isEnabled
        ? `Could not update ${id}: ${reason}. It is still enabled.`
        : `Could not update ${id}: ${reason}. It is still disabled.`,
    profileShowDetails: 'Details',
    profileHideDetails: 'Hide details',
    profileDetailLoading: 'Reading the profile…',
    profileDetailFailed: (reason: DisplayLine): string => `Could not read this profile: ${reason}`,
    profileChanged: 'Changed',
    profileShipped: 'Shipped',
    profileShippedValue: (value: DisplayLine): string => `shipped: ${value}`,
    profileCommandHeading: (os: UiText): string => `Command on ${os}`,
    /** The operating system a command heading names, by keyboard platform. */
    profilePlatformNames: { windows: 'Windows', mac: 'macOS', linux: 'Linux' },
    profileArgumentLabel: (index: number): string => `Argument ${index}`,
    profileRemoveArgument: (index: number): string => `Remove argument ${index}`,
    profileAddArgument: 'Add argument',
    profileSaveCommand: 'Save',
    profileDiscardCommand: 'Discard',
    // Why a Settings control cannot act now. `saving` stands for every wait on a save.
    saving: 'Saving…',
    noChangesToSave: 'No changes to save',
    noChangesToDiscard: 'No changes to discard',
    argumentEmpty: 'Fill in or remove the empty argument',
    /** Marks a section's nav item or a profile's row while it holds an edit not yet saved. */
    unsavedTag: 'Unsaved',
    unsavedRoles: 'Unsaved changes to roles.toml. They stay here until you save or discard them.',
    saveDraft: 'Save',
    discardDraft: 'Discard',
    profileResetCommand: (shipped: DisplayLine): string => `Reset to shipped (${shipped})`,
    alreadyShippedCommand: 'Already the shipped command',
    profileCommandFailed: (reason: DisplayLine): string => `Could not save the command: ${reason}`,
    profileAliasesHeading: 'Model aliases',
    /** The aliases of launch options other than the model, which the Model aliases editor does not edit. */
    profileOtherAliasesHeading: 'Other aliases',
    profileLaunchHeading: 'Launch',
    profileEnvironmentHeading: 'Environment',
    profileShowValues: 'Show',
    profileHideValues: 'Hide',
    /** Stands in for an environment value while the values are hidden. */
    profileHiddenValue: '••••••••',
    profileProvidedHeading: 'Provided by yagura',
    profileProvidedIncluded: 'Included',
    /** The name of each table yagura provides; any other table is shown by its own name. */
    profileProvidedLabels: {
      mcp: 'MCP server',
      hooks: 'Status hooks',
      mcp_registration: 'MCP registration',
      'model.choices': 'Model list',
      'effort.choices': 'Effort list',
    },

    permissionsSection: 'Permissions',
    approvalsDescription:
      'When an agent asks for one of these actions, it waits for you unless its switch is on. What a window does to itself, and what you do in this app, never waits.',

    /** One row per gated tool (protocol `DestructiveTool::ALL`), keyed by its wire name. */
    approvalToolInfo: APPROVAL_TOOL_INFO,
    /** What a tool this build has no row for does once it is on. */
    approvalUnknownToolWhenOn:
      'An agent can use this action. This version does not know it, nor whether it can be undone.',
    planWithoutReviewName: 'Run a new plan without review',
    planWithoutReviewWhenOn: 'An agent can start its tasks before you have read it.',

    approvalRunsByItself: 'Runs by itself',
    approvalAsksYou: 'Asks you',
    /** Beside the switch of what cannot be taken back once it ran, whether it is on or off. */
    approvalCannotBeUndone: 'Cannot be undone',

    approvalPlaybookFailed:
      'The playbook could not be read when the daemon started, so agents cannot use these ' +
      'actions on other windows, chat is off, and new plans wait for review. Fix ' +
      `playbook.toml, then restart the daemon (yagura-daemon --shutdown). ${RESTART_CLOSES_ALL_WINDOWS}`,
    approvalPlaybookNotConfigured:
      'No playbook is in use, so every action below waits for your approval. Restart the ' +
      `daemon to load the default playbook. ${RESTART_CLOSES_ALL_WINDOWS}`,
    approvalPlaybookUnknown:
      'This daemon reported a playbook state this build does not recognize, so approval ' +
      'settings are read-only until you update yagura.',

    // A reply can be lost after the change was made, so neither line says that nothing changed.
    approvalUpdateFailure: (name: UiText | DisplayLine, reason: DisplayLine): string =>
      `Could not confirm the change to “${name}”: ${reason}. The switches show what yagura read again after that.`,
    approvalUpdateFailureUnread: (name: UiText | DisplayLine, reason: DisplayLine): string =>
      `Could not confirm the change to “${name}”: ${reason}. What agents may do without asking could not be read again, so it is not known now. Close Settings and open it again to read it.`,
    approvalReadFailure: (reason: DisplayLine): string =>
      `Could not read what agents may do without asking: ${reason}. It is not known now. Close Settings and open it again to read it.`,

    // The Integrations section: registering yagura's MCP bridge with a CLI the
    // user starts themselves, so that session can open and drive yagura's
    // windows.
    integrationsSection: 'Integrations',
    integrationsDescription:
      'A CLI you start yourself can open and drive windows once it is registered here; the ones ' +
      'yagura opens are already connected. Open a row to read what its button runs and writes.',
    integrationsHostGroup: 'This computer',
    /** What the registration of a CLI does, whatever its state. */
    integrationRowNote: (name: DisplayLine): string =>
      `Lets ${name} open and drive windows when you start it yourself.`,
    integrationRegistered: 'Registered',
    integrationNotRegistered: 'Not registered',
    integrationDiffers: 'Registered to a different bridge',
    integrationNotInstalled: 'Not installed',
    integrationUnknown: 'Unknown',
    integrationChecking: 'Checking…',
    // `args` is a wire key, not an English noun, so it gets a phrase of its own. `null` is a
    // daemon that names no part.
    integrationDiffersIn: (key: DisplayLine | null): string =>
      key === null
        ? 'Registered with different settings'
        : key === 'args'
          ? 'Registered with different arguments'
          : `Registered with a different ${key}`,
    integrationRegisterButton: 'Register',
    integrationUpdateButton: 'Update',
    integrationRemoveButton: 'Remove',
    integrationBusy: 'Wait until the current change finishes',
    /**
     * The line that opens the row of a CLI to register or update: what `button` runs and writes, in
     * short. The row unfolds it word for word.
     */
    integrationDoes: (
      button: UiText,
      commands: number,
      files: readonly { file: DisplayLine; count: number }[]
    ): string =>
      `${button} ${[
        ...(commands === 0 ? [] : [`runs ${commandsInWords(commands)}`]),
        ...(files.length === 0 ? [] : [`writes ${settingsInWords(files)}`]),
      ].join(' and ')}`,
    /** The same line for a registered CLI: what Remove runs, and what registering has written. */
    integrationRegisteredDoes: (
      commands: number,
      files: readonly { file: DisplayLine; count: number }[]
    ): string =>
      [
        ...(commands === 0 ? [] : [`Remove runs ${commandsInWords(commands)}`]),
        ...(files.length === 0 ? [] : [`Register wrote ${settingsInWords(files)}`]),
      ].join('; '),
    /** Above what a registered CLI's row unfolds of the files, which its button does not write. */
    integrationWroteLead: 'What Register wrote:',
    integrationTomlSetNote: (
      file: DisplayLine,
      table: readonly DisplayLine[],
      values: readonly { key: DisplayLine; value: DisplayLine }[]
    ): string => {
      const path = table.join('.');
      const changes = values.map((entry) => `${entry.key} = ${entry.value}`).join(', ');
      return `Also sets ${changes} in [${path}] of ${file}.`;
    },
    integrationFileWritesLead: 'yagura edits these files instead of running a command:',
    /** The entries one file gets, as the row lists them after the file. */
    integrationFileWriteNames: (names: readonly DisplayLine[]): string => names.join(', '),
    integrationRefusedByClaim: (pointer: DisplayLine): string =>
      `Can't register or update: ${pointer} already holds a different value, and yagura does not overwrite it.`,
    integrationHookEntriesNote: (file: DisplayLine, names: readonly DisplayLine[]): string =>
      names.length === 1
        ? `Also adds the "${names[0] ?? ''}" entry to ${file} so the CLI reports its status.`
        : `Also adds ${names.length} entries to ${file} so the CLI reports its status.`,
    /** The entry notes of a row's files, one sentence per file. */
    integrationHookEntriesNotes: (notes: readonly UiText[]): string => notes.join(' '),
    /** One line of a row's entry list: an entry and the value written for it. */
    integrationEntryLine: (name: DisplayLine, content: DisplayLine): string =>
      `${name} = ${content}`,
    /** The line a result shows for a command a step ran. */
    integrationResultCommand: (command: DisplayLine): string => `$ ${command}`,
    integrationsNoBridge:
      'yagura could not find its own MCP bridge, so no CLI can be registered from here.',
    integrationsFooter: (bridge: DisplayLine): string =>
      `Bridge: ${bridge}. Restart a running CLI session to pick up a change.`,
    integrationsListFailure: 'Could not read the CLI registrations',
    integrationRunFailure: (name: DisplayLine): string =>
      `Could not run the registration command for ${name}`,

    // The Keyboard section: the shortcut table, recording a chord, and why a chord
    // or a save is refused.
    keyboardSection: 'Keyboard',
    keyboardDescription:
      'Changes are saved to keymap.toml and apply right away. Keys that reach the programs ' +
      'inside your windows, such as Ctrl+R, are not accepted.',
    /** On the key button of an action without a key. */
    keyboardSetKey: 'Set a key…',
    keyboardReset: 'Reset',
    keyboardRemove: 'Remove',
    keyboardChangedMark: 'Changed',
    keyboardRecording: 'Press the keys…  Esc to cancel',
    keyboardGroupHeading: (group: KebabCase<keyof typeof KEYBOARD_GROUP_HEADINGS>): string =>
      lookup(KEYBOARD_GROUP_HEADINGS, group),
    keyboardActionName: (action: KebabCase<keyof typeof KEYBOARD_ACTION_NAMES>): string =>
      lookup(KEYBOARD_ACTION_NAMES, action),
    keyboardActionNote: (action: KebabCase<keyof typeof KEYBOARD_ACTION_NAMES>): string =>
      lookup(KEYBOARD_ACTION_NOTES, action),
    keyboardRejection: (
      reason: KebabCase<keyof typeof KEYBOARD_REJECTIONS>,
      chordText: UiText
    ): string => lookup<(chord: UiText) => string>(KEYBOARD_REJECTIONS, reason)(chordText),
    keyboardTook: (chordText: UiText, fromName: UiText): string =>
      `${chordText} was used by “${fromName}”. It now belongs here, and “${fromName}” has no key.`,
    keyboardLost: (chordText: UiText): string =>
      `Now unassigned: ${chordText} moved to another action.`,
    keyboardSaveFailure: (kind: keyof typeof KEYBOARD_SAVE_FAILURES): string =>
      KEYBOARD_SAVE_FAILURES[kind],
    keyboardEditBlocked: (
      block: keyof typeof KEYBOARD_EDIT_BLOCKS,
      location: DisplayLine
    ): string => KEYBOARD_EDIT_BLOCKS[block](location),

    // The Notifications section: where each kind of notification may appear, in the app and on the desktop.
    notificationsSection: 'Notifications',
    notificationsIntro:
      "In app is a pop-up in yagura, and Desktop is your system's own notification. Desktop is used only while you are away from yagura.",
    notificationsGroupHeading: (group: NotificationGroupId): string =>
      NOTIFICATION_GROUP_HEADINGS[group],
    notificationsOn: 'On',
    notificationsOff: 'Off',
    /** Heads the folded text below the table. */
    notificationsMore: 'More about notifications',
    notificationsInAppNote:
      'In app shows a pop-up on the notification bar. One you turn off is not read aloud ' +
      'either, and stays in the Notifications list. A window that ends while Focus shows it is ' +
      'still read aloud, since its card says so. Windows that need you have no pop-up and are ' +
      'not listed there; their rows in the sidebar stay marked, and In app only says whether ' +
      'they are read aloud.',
    notificationsDesktopNote:
      "Desktop uses your system's notifications, only while yagura is in the background or the " +
      'screen is locked. Until you come back, each window notifies you at most once that it ' +
      'needs you and once that it asks for permission. Permission requests from external ' +
      'clients share one notification, and so do those from an unidentified source. They show ' +
      "the window's name and what it is waiting for, nothing from the terminal. Whether they " +
      "appear on the lock screen is up to your system's notification settings.",
    // The table's name for assistive technology; the section's name is its visible heading.
    notificationsCaption: 'Notification settings',
    notificationsColumnName: 'Notification',
    notificationsColumnInApp: 'In app',
    notificationsColumnDesktop: 'Desktop',
    notificationsRowName: (row: NotificationTableRow): string => NOTIFICATION_ROWS[row].name,
    notificationsRowDescription: (row: NotificationTableRow): string =>
      NOTIFICATION_ROWS[row].description,
    // The permission requests' In app cell: they are always asked, so there is no switch.
    notificationsInAppAlways: 'Always',
    // Read in place of the dash a row shows when its kind never reaches the desktop.
    notificationsNotSentToDesktop: 'Not sent to the desktop',
    notificationsAlwaysShown:
      'Always shown: alerts that keep yagura from working, permission requests, and the ones ' +
      'that expired before you answered.',
  },

  nav: {
    windows: 'Windows',
    board: 'Board',
    plans: 'Plans',
    chat: 'Chat',
    settings: 'Settings',
    /** The sidebar's Settings while an edit in it is not saved: its name and its tooltip alike. */
    settingsUnsaved: 'Settings, unsaved changes',
    /** The sidebar's Board while a plan holds an assignment edit not applied yet. */
    boardUnapplied: 'Board, unapplied changes',
    windowMenu: 'Window menu',
  },

  /** The sidebar's window list: its header, its room headings and its rows. */
  sidebar: {
    title: 'Windows',
    needsYou: 'Needs you',
    viewMenu: (mode: UiText): string => `View: ${mode}`,
    focusMode: 'Focus',
    canvasMode: 'Arrange freely',
    canvasOnly: 'Only in Arrange freely',
    allMinimized: 'All minimized',
    noneMinimized: 'None minimized',
    newWindow: 'New window',
    goToWindow: 'Go to window…',
    /** The headings of the list, each followed by how many windows are under it. */
    waitingForYou: (count: number): string => `${count} waiting for you`,
    /** The windows that wait too, which the user has looked at and put off. */
    seen: 'Seen',
    working: 'Working',
    statusUnknown: 'Status unknown',
    idle: 'Idle',
    nobodyWaiting: 'No window is waiting for you',
    /** The button to the next waiting window; its whole name is the action's own. */
    next: 'Next',
    nextWaiting: KEYBOARD_ACTION_NAMES.focusNextAttention,
    /** What a button does, with the key that does the same. */
    withKey: (name: UiText, chord: UiText): string => `${name} (${chord})`,
    /** The strip a narrow application has instead of the list. */
    showList: 'Show the window list',
    hideList: 'Hide the window list',
    /** The divider that sets how wide the list is. */
    width: 'Window list width',
    rooms: 'Rooms',
    roomActions: 'Room actions',
    folderActions: 'Folder actions',
    tileRoom: 'Tile room',
    minimizeAll: 'Minimize all',
    showAll: 'Show all',
    openChat: 'Open chat',
    hideRoom: 'Hide from the list',
    showRoom: 'Show in the list',
    /** What hiding a room does, told on its button. */
    roomShownHint: 'Press to hide its working and idle windows from the list',
    roomHiddenHint: 'Its working and idle windows are hidden from the list',
    nothingNeedsYou: 'Nothing needs you right now',
    showAllWindows: 'Show all windows',
    empty: 'Windows you open appear here.',
    minimized: 'Minimized',
    awaitingPermission: 'Waiting for your permission',
    /** The row of a window that is closed, while the list keeps its place. */
    closed: 'Closed',
  },

  /** The work area when it shows no window: none is open, the shown one ended, or no window list was read yet. */
  workArea: {
    /** Names a window's mark; the same sentence is its tooltip, so it says the ID is not the window's choice. */
    windowMark: (id: DisplayLine): string => `Window ID ${id}, assigned by yagura`,
    /** The line under a window's name: its folder's name and its CLI. */
    windowPlace: (folder: DisplayLine, cli: DisplayLine | null): string =>
      cli === null ? folder : `${folder}${PART_SEPARATOR}${cli}`,
    /** The word on the button of a window's header, and the button's whole name. */
    seeAll: 'See all',
    seeAllWindows: 'See all windows',
    showOnlyThisWindow: 'Show only this window',
    /** On top of the first screen: the one sentence of yagura, then what it is for. */
    leadSentence: 'When a light comes on, it is your turn.',
    leadPurpose:
      'yagura runs your AI coding agents side by side, keeps watch while they work, and calls you only when one needs you.',
    newWindow: 'New window',
    /** The first screen's own button, which opens a window without the dialog. */
    openWindow: 'Open window',
    /** Opens the New window dialog on what the first screen has chosen. */
    moreOptions: 'More options…',
    commands: 'Commands',
    settings: 'Settings',
    reopenFromLastSession: (count: number, savedAtEpochS: number | null): string => {
      const subject = count === 1 ? '1 window' : `${count} windows`;
      const base = `Reopen ${subject} from your last session`;
      const saved = recordedTimeOrNull(savedAtEpochS);
      return saved === null ? base : `${base} (saved ${saved})`;
    },
    windowExitedWords: { before: '“', after: '” exited' } satisfies TitleWords,
    windowExitedWithCodeWords: (code: number): TitleWords => ({
      before: '“',
      after: `” exited (exit code ${code})`,
    }),
    exitedBody:
      "yagura didn't switch to another window, so nothing you type goes to a different CLI.",
    goToWindow: (name: DisplayLine): string => `Go to ${name}`,
    connectingTitle: 'Connecting to the daemon…',
    connectingBody: 'Your windows appear here once yagura is connected.',
    daemonStartFailedTitle: "Can't start the daemon",
    /** Why the daemon could not be started, and what to do about it. */
    daemonStartFailures: {
      not_found:
        'yagura-daemon, the program that runs your windows, is missing from the folder yagura runs from. Reinstall yagura, then press Retry.',
      spawn_failed:
        "Your system didn't start yagura-daemon, the program that runs your windows. Check that you are allowed to run it and that no security software blocks it, then press Retry.",
      no_answer:
        "yagura-daemon, the program that runs your windows, was started but didn't answer. Press Retry. If this keeps happening, look in the daemon's log for the reason.",
    },
    windowListFailed: 'Could not read the list of windows from the daemon',
  },

  /** The map: every window at once, by folder. */
  map: {
    title: 'All windows',
    /** How many windows are in each state, beside how many there are. */
    seen: (count: number): string => `${count} seen`,
    working: (count: number): string => `${count} working`,
    statusUnknown: (count: number): string => `${count} with unknown status`,
    idle: (count: number): string => `${count} idle`,
    backToOne: 'Back to one',
    /** The same button where the windows are arranged freely, so that it leads to more than one. */
    backToWindows: 'Back to the windows',
    backKey: 'Esc',
    newWindowIn: (place: DisplayLine): string => `New window in ${place}`,
  },

  /** Why an action does nothing right now, shown beside it in the palette and the menus. */
  actionBlocks: {
    noWindowOnScreen: 'No window on screen',
    mapOpen: 'Leave See all to arrange windows',
    settingsOpen: 'Close Settings to arrange windows',
    boardOpen: 'Close Board to arrange windows',
    nowhereToGo: 'No window to go to',
    noWindows: 'No windows open',
    windowsUnread: 'Not connected to the daemon',
    nothingNeedsYou: 'Nothing needs you',
  },

  /** The go-to-window picker and the command palette: one dialog with two modes. */
  picker: {
    windowsTitle: 'Go to window',
    commandsTitle: 'Commands',
    placeholder: 'Search by name, what it does, room, folder, CLI or status',
    windowsFooter: ['↑↓ Move', 'Enter Open', 'Esc Close', '> Commands'].join(PART_SEPARATOR),
    commandsFooter: ['↑↓ Move', 'Enter Run', 'Esc Close'].join(PART_SEPARATOR),
    needsYouHeading: 'Needs you',
    otherWindowsHeading: 'Other windows',
    current: 'Current',
    noWindows: 'No windows open',
    windowsUnread: 'Not connected to the daemon',
    noWindowMatch: (query: DisplayLine): string => `No windows match “${query}”.`,
    noWindowMatchHint: 'Type > to search commands.',
    noCommandMatch: (query: DisplayLine): string => `No commands match “${query}”.`,
    noCommandMatchHint: 'Delete > to search windows.',
    windowCount: (count: number): string => (count === 1 ? '1 window' : `${count} windows`),
    commandCount: commandsInWords,
    /** A window row's accessible name, after the sidebar row's: where the window is. */
    windowRowPlace: (label: UiText, place: DisplayLine): string => `${label}, in ${place}`,
    windowRowCurrent: (label: UiText): string => `${label}, current`,
    // Before what a window or its CLI wrote, so that it is not heard as yagura's words.
    windowPlan: (title: DisplayLine): string => `Plan: ${title}`,
    windowSays: (said: DisplayLine): string => `Says: ${said}`,
    windowFolder: (folder: DisplayLine): string => `Folder: ${folder}`,
    actionRowKey: (name: UiText, key: UiText): string => `${name}, ${key}`,
    actionKeywords: (action: KebabCase<keyof typeof KEYBOARD_ACTION_NAMES>): string =>
      lookup(PICKER_ACTION_KEYWORDS, action),
  },
};
