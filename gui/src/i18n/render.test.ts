/**
 * Message assembly is resource-driven: passing the dummy locale must replace
 * the English wording in every output. `describeOperationFailure` takes its
 * summary from the caller, so it is measured here through
 * `describeDetectionWarning`, whose summary is the locale's. Plural forms and
 * unknown-key fallback are checked against the English locale instead, being
 * properties of `render.ts` rather than of a locale.
 */
import { describe, it, expect } from 'vitest';

import { resolveMessages } from './messages';
import { dummyMessages } from '../test-utils/dummy-messages';
import { formatPathForDisplay, sanitizeForDisplay } from '../display/untrusted-text';
import type {
  ChatDeliveryOutcome,
  DetectedStatusView,
  UnknownReason,
} from '../ipc/session-boundary';
import type { ConfirmTarget } from '../session/confirm-target';
import {
  describeDeliveryState,
  describeStatus,
  describeExitedWindow,
  describeExitedWindowParts,
  describeWindowHeader,
  describeWindowLocation,
  describeWait,
  describeWaited,
  describeWindowRow,
  describePaneNotice,
  describeDetectionWarning,
  describeDiscardedKeymapEntries,
  describeThemeIssues,
  describeThemeName,
  describeAttentionBadge,
  describeRecordedTime,
  describeReopenNotice,
  describeRestoreSelectionCount,
  describeRestoreConfirm,
  describeRoomTitle,
  describeJoinedParts,
  describeUnknownReasonSuffix,
  describeStatusLabel,
  describeUnknownExplanation,
  describeUndeliveredUnknownReason,
  describeInterruptHint,
  describeActionBlock,
  describePickerWindowRow,
  describePickerActionRow,
  describePickerEmpty,
  describePickerResults,
  type PickerWindowRowFacts,
  type WindowHeaderFacts,
} from './render';

const english = resolveMessages();

/** A moment a session was saved at, in Unix epoch seconds. */
const SAVED_AT_EPOCH_S = 1_735_000_000;

/** The expected local "YYYY-MM-DD HH:mm" of `epochS`, read through Date getters (TZ-independent). */
function localMinute(epochS: number): string {
  const date = new Date(epochS * 1000);
  const pad = (n: number): string => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

describe('render.ts: output is driven by the given locale (dummy-locale swap)', () => {
  it('describeStatus: renders the dummy status label instead of the English one', () => {
    const result = describeStatus(dummyMessages, 'running');
    expect(result).toBe(dummyMessages.statusLabels.running);
    expect(result).not.toBe(english.statusLabels.running);
  });

  it('describePaneNotice: renders the dummy banner text for a failed phase', () => {
    const result = describePaneNotice(dummyMessages, 'failed');
    expect(result).toBe(dummyMessages.banners.connectionFailed);
    expect(result).not.toBe(english.banners.connectionFailed);
  });

  it('describePaneNotice: renders the dummy banner text for a superseded phase', () => {
    const result = describePaneNotice(dummyMessages, 'superseded');
    expect(result).toBe(dummyMessages.banners.windowSuperseded);
    expect(result).not.toBe(english.banners.windowSuperseded);
  });

  it('describeDetectionWarning: joins the dummy errors.detectionLoadFailed summary with the detail', () => {
    const result = describeDetectionWarning(dummyMessages, 'daemon detail text');
    expect(result).toBe(`${dummyMessages.errors.detectionLoadFailed}: daemon detail text`);
    expect(result).not.toContain(english.errors.detectionLoadFailed);
  });

  it('describeDiscardedKeymapEntries: renders from the dummy banners.discardedKeymapEntries template', () => {
    const result = describeDiscardedKeymapEntries(dummyMessages, 3);
    expect(result).toBe(dummyMessages.banners.discardedKeymapEntries(3));
    expect(result).not.toBe(english.banners.discardedKeymapEntries(3));
  });

  it('describeThemeIssues: renders from the dummy banners.themeIssues template', () => {
    const result = describeThemeIssues(dummyMessages, 3);
    expect(result).toBe(dummyMessages.banners.themeIssues(3));
    expect(result).not.toBe(english.banners.themeIssues(3));
  });

  it('describeThemeName: renders the dummy built-in theme label for a known theme', () => {
    const result = describeThemeName(dummyMessages, 'dark');
    expect(result).toBe(dummyMessages.builtInThemeLabels.dark);
    expect(result).not.toBe(english.builtInThemeLabels.dark);
  });

  it('describeAttentionBadge: renders from the dummy formats.attentionBadge template', () => {
    const result = describeAttentionBadge(dummyMessages, 4);
    expect(result).toBe(dummyMessages.formats.attentionBadge(4));
    expect(result).not.toBe(english.formats.attentionBadge(4));
  });

  it('describeReopenNotice: renders from the dummy banners.restoreAvailable template', () => {
    const result = describeReopenNotice(dummyMessages, 2, null);
    expect(result).toBe(dummyMessages.banners.restoreAvailable(2, null));
    expect(result).not.toBe(english.banners.restoreAvailable(2, null));
  });

  it('describeRestoreSelectionCount: renders from the dummy formats.restoreSelectionCount template', () => {
    const result = describeRestoreSelectionCount(dummyMessages, 2, 5);
    expect(result).toBe(dummyMessages.formats.restoreSelectionCount(2, 5));
    expect(result).not.toBe(english.formats.restoreSelectionCount(2, 5));
  });

  it('describeRestoreConfirm: renders from the dummy formats.restoreConfirm template', () => {
    const result = describeRestoreConfirm(dummyMessages, 2);
    expect(result).toBe(dummyMessages.formats.restoreConfirm(2));
    expect(result).not.toBe(english.formats.restoreConfirm(2));
  });

  it('describeRoomTitle: renders through the dummy formats.windowListTitle(name, count) template', () => {
    const name = formatPathForDisplay('yagura');
    const result = describeRoomTitle(dummyMessages, name, 2);
    expect(result).toBe(dummyMessages.formats.windowListTitle(name, 2));
    expect(result).not.toBe(english.formats.windowListTitle(name, 2));
  });
});

describe('render.ts: plural forms (contract (3), English locale)', () => {
  it.each([
    [0, 'entries'],
    [2, 'entries'],
  ])('describeDiscardedKeymapEntries: uses the plural form for count %i', (count) => {
    const result = describeDiscardedKeymapEntries(english, count);
    expect(result).toBe(
      `Discarded ${count} invalid keymap entries. Those keys fall back to their default bindings.`
    );
  });

  it('describeDiscardedKeymapEntries: uses the singular form for count 1', () => {
    const result = describeDiscardedKeymapEntries(english, 1);
    expect(result).toBe(
      'Discarded 1 invalid keymap entry. That key falls back to its default binding.'
    );
  });

  it.each([
    [0, 'entries'],
    [2, 'entries'],
  ])('describeThemeIssues: uses the plural form for count %i', (count) => {
    const result = describeThemeIssues(english, count);
    expect(result).toBe(
      `Excluded ${count} invalid theme entries. Those themes cannot be selected.`
    );
  });

  it('describeThemeIssues: uses the singular form for count 1', () => {
    const result = describeThemeIssues(english, 1);
    expect(result).toBe('Excluded 1 invalid theme entry. That theme cannot be selected.');
  });

  it('describeReopenNotice: uses the singular form ("1 window") for a count of 1', () => {
    const result = describeReopenNotice(english, 1, null);
    expect(result).toContain('1 window');
    expect(result).not.toContain('1 windows');
  });

  it.each([2, 5])('describeReopenNotice: uses the plural form for count %i', (count) => {
    const result = describeReopenNotice(english, count, null);
    expect(result).toContain(`${count} windows`);
  });

  it('describeRestoreConfirm: uses the singular form for 1 and the plural form otherwise', () => {
    expect(describeRestoreConfirm(english, 1)).toBe('Reopen 1 window');
    expect(describeRestoreConfirm(english, 5)).toBe('Reopen 5 windows');
  });

  it('describeReopenNotice: includes the given timestamp text when provided', () => {
    const result = describeReopenNotice(english, 2, SAVED_AT_EPOCH_S);
    expect(result).toContain(localMinute(SAVED_AT_EPOCH_S));
  });

  it('describeReopenNotice: omits timestamp text when the timestamp is null', () => {
    const withTimestamp = describeReopenNotice(english, 2, SAVED_AT_EPOCH_S);
    const withoutTimestamp = describeReopenNotice(english, 2, null);
    expect(withoutTimestamp).not.toContain(localMinute(SAVED_AT_EPOCH_S));
    expect(withoutTimestamp).not.toBe(withTimestamp);
  });

  it('describeRecordedTime: formats a positive epoch as local YYYY-MM-DD HH:mm, and gives null for no plausible time', () => {
    expect(describeRecordedTime(english, SAVED_AT_EPOCH_S)).toBe(localMinute(SAVED_AT_EPOCH_S));
    for (const epochS of [0, -1, NaN, Infinity]) {
      expect(describeRecordedTime(english, epochS)).toBeNull();
    }
  });
});

describe('render.ts: unknown external keys fall back safely (contract (10), English locale)', () => {
  it('describeStatus: falls back to the unknown label for an unrecognized status', () => {
    expect(describeStatus(english, 'bogus-status')).toBe(english.statusLabels.unknown);
  });

  it('describePaneNotice: returns null for a session phase with no notice', () => {
    expect(describePaneNotice(english, 'bogus-phase')).toBeNull();
    expect(describePaneNotice(english, 'attached')).toBeNull();
  });

  it('describeThemeName: returns the name of an unrecognized (user-defined) theme, prepared for display', () => {
    expect(describeThemeName(english, 'my-custom-theme')).toBe('my-custom-theme');
    const hidden = String.fromCodePoint(0x202e);
    expect(describeThemeName(english, `my-${hidden}theme`)).toBe('my-\\u{202E}theme');
  });
});

// ---------------------------------------------------------------------------
// The reason a window's status is Unknown, and the reason a message was not
// delivered, both reach these renderers as one value rather than as a loose
// reason: there is no call these functions can be given that names a reason
// for a status that is not Unknown. `describeUnknownReasonSuffix` is named
// without `describeStatus` as a substring on purpose: the sidebar's verbatim
// scan rejects any occurrence of that literal substring.
// ---------------------------------------------------------------------------

/** The six wire values `UnknownReason` narrows. */
const UNKNOWN_REASONS = [
  'no_definition',
  'no_rule_matched',
  'screen_lost',
  'detector_stopped',
  'not_yet_judged',
  'declared_unknown',
] as const;

/** The unknown arm of a status pair, with the reason it carries. */
function unknownPair(reason: UnknownReason | null): DetectedStatusView {
  return { status: 'unknown', reason };
}

/** The outcome arm that can carry a reason, with the reason it carries. */
function undeliveredUnknown(reason: UnknownReason | null): ChatDeliveryOutcome {
  return { state: 'undelivered_unknown', reason };
}

/** A detection-load warning as the registry carries it. */
const NO_REASON_WARNING = sanitizeForDisplay('a warning with no reason');

describe('describeJoinedParts', () => {
  it('joins the parts that are there with " · ", skipping the missing and empty ones, and is null when none is there', () => {
    const empty = sanitizeForDisplay('');
    expect(
      describeJoinedParts(english, [
        null,
        sanitizeForDisplay('reviewer'),
        empty,
        sanitizeForDisplay('claude-code'),
        null,
      ])
    ).toBe('reviewer · claude-code');
    expect(describeJoinedParts(english, [null, empty])).toBeNull();
  });
});

describe('describeUnknownReasonSuffix', () => {
  it('returns null for an unknown status carrying no reason (no reason to show)', () => {
    expect(describeUnknownReasonSuffix(english, unknownPair(null))).toBeNull();
  });

  it('returns null for every arm that is not the unknown one', () => {
    expect(describeUnknownReasonSuffix(english, { status: 'running' })).toBeNull();
    expect(describeUnknownReasonSuffix(english, { status: 'waiting_approval' })).toBeNull();
    expect(describeUnknownReasonSuffix(english, { status: 'exited' })).toBeNull();
  });

  it('renders the six reasons as six distinct, non-empty suffixes', () => {
    const rendered = UNKNOWN_REASONS.map((reason) =>
      describeUnknownReasonSuffix(english, unknownPair(reason))
    );
    expect(rendered.every((suffix) => suffix !== null && suffix.length > 0)).toBe(true);
    expect(new Set(rendered).size).toBe(UNKNOWN_REASONS.length);
  });

  it('is followed by the status word with " · " (the connector the pill uses)', () => {
    const reason = describeUnknownReasonSuffix(english, unknownPair('no_definition'));
    expect(reason).toBe(english.unknownReasons.short.no_definition);
    expect(describeStatusLabel(english, 'unknown', reason)).toBe(
      `${english.statusLabels.unknown} · ${english.unknownReasons.short.no_definition}`
    );
    expect(describeStatusLabel(english, 'running', null)).toBe(english.statusLabels.running);
  });

  it('renders through the dummy locale, not the English one (locale-driven, not hardcoded)', () => {
    const result = describeUnknownReasonSuffix(dummyMessages, unknownPair('screen_lost'));
    expect(result).toBe(dummyMessages.unknownReasons.short.screen_lost);
    expect(result).not.toContain(english.unknownReasons.short.screen_lost);
  });
});

describe('describeUnknownExplanation', () => {
  it('returns null for an unknown status carrying no reason, the same fail-safe shape describeUnknownReasonSuffix takes', () => {
    expect(describeUnknownExplanation(english, unknownPair(null), null)).toBeNull();
    expect(describeUnknownExplanation(english, unknownPair(null), NO_REASON_WARNING)).toBeNull();
  });

  it('returns null for every arm that is not the unknown one (nothing to explain)', () => {
    expect(describeUnknownExplanation(english, { status: 'running' }, null)).toBeNull();
    expect(describeUnknownExplanation(english, { status: 'idle' }, NO_REASON_WARNING)).toBeNull();
  });

  it('renders the explanation alone when there is no warning (null, empty, or whitespace only)', () => {
    for (const warning of [null, sanitizeForDisplay(''), sanitizeForDisplay('   ')]) {
      expect(describeUnknownExplanation(english, unknownPair('no_definition'), warning)).toBe(
        english.unknownReasons.explanation.no_definition
      );
    }
  });

  it('appends the warning in parentheses when it is non-blank', () => {
    expect(
      describeUnknownExplanation(
        english,
        unknownPair('no_definition'),
        sanitizeForDisplay('profile.toml has no [detection]')
      )
    ).toBe(`${english.unknownReasons.explanation.no_definition} (profile.toml has no [detection])`);
  });

  it('renders through the dummy locale, not the English one (locale-driven, not hardcoded)', () => {
    const result = describeUnknownExplanation(dummyMessages, unknownPair('declared_unknown'), null);
    expect(result).toBe(dummyMessages.unknownReasons.explanation.declared_unknown);
    expect(result).not.toBe(english.unknownReasons.explanation.declared_unknown);
  });
});

describe('describeUndeliveredUnknownReason', () => {
  it('falls back to the existing reason-less wording when the outcome carries no reason (the reason-less facade stays untouched)', () => {
    expect(describeUndeliveredUnknownReason(english, undeliveredUnknown(null))).toBe(
      english.chat.deliveryUndeliveredUnknown
    );
  });

  it('renders every other outcome exactly as the reason-less facade does, reason or not', () => {
    expect(describeUndeliveredUnknownReason(english, { state: 'delivered' })).toBe(
      describeDeliveryState(english, 'delivered')
    );
    expect(describeUndeliveredUnknownReason(english, { state: 'undelivered_halted' })).toBe(
      describeDeliveryState(english, 'undelivered_halted')
    );
    expect(describeUndeliveredUnknownReason(english, { state: 'undelivered_restart' })).toBe(
      describeDeliveryState(english, 'undelivered_restart')
    );
  });

  it('renders "Not sent (status unknown: <word>)" for a given reason', () => {
    expect(describeUndeliveredUnknownReason(english, undeliveredUnknown('screen_lost'))).toBe(
      'Not sent (status unknown: screen lost)'
    );
  });

  it('renders the six reasons as six distinct, non-empty strings, all distinct from the reason-less fallback', () => {
    const rendered = UNKNOWN_REASONS.map((reason) =>
      describeUndeliveredUnknownReason(english, undeliveredUnknown(reason))
    );
    expect(rendered.every((text) => text.length > 0)).toBe(true);
    expect(new Set(rendered).size).toBe(UNKNOWN_REASONS.length);
    expect(rendered).not.toContain(english.chat.deliveryUndeliveredUnknown);
  });

  it('renders through the dummy locale, not the English one (locale-driven, not hardcoded)', () => {
    const result = describeUndeliveredUnknownReason(
      dummyMessages,
      undeliveredUnknown('detector_stopped')
    );
    expect(result).toBe(
      dummyMessages.chat.deliveryUndeliveredUnknownReason(
        dummyMessages.unknownReasons.chatWord.detector_stopped
      )
    );
    expect(result).not.toBe(english.chat.deliveryUndeliveredUnknown);
  });
});

// ---------------------------------------------------------------------------
// Why the ⏹ button is disabled. `describeInterruptHint` takes the
// gate's own verdict (a `ConfirmTarget`), not the raw status, so the reason
// is never derived a second time by the caller. The two blocked reasons must
// read as different sentences.
// ---------------------------------------------------------------------------

/** The blocked arm of `ConfirmTarget`, naming `reason`. */
const blockedTarget = (reason: 'unknown' | 'exited'): ConfirmTarget => ({
  allowed: false,
  requiresConfirmation: false,
  reason,
});

/** The allowed arm of `ConfirmTarget`, carrying no reason. */
const permittedTarget: ConfirmTarget = { allowed: true, requiresConfirmation: true };

describe('describeInterruptHint', () => {
  it('returns a different sentence for the unknown reason than for the exited reason', () => {
    const unknownText = describeInterruptHint(english, blockedTarget('unknown'));
    const exitedText = describeInterruptHint(english, blockedTarget('exited'));
    expect(unknownText).not.toBe(exitedText);
  });

  it('returns the enabled hint (hints.interruptWindow) when the target is allowed', () => {
    expect(describeInterruptHint(english, permittedTarget)).toBe(english.hints.interruptWindow);
  });

  it('renders through the given locale rather than always the English one', () => {
    const result = describeInterruptHint(dummyMessages, blockedTarget('unknown'));
    expect(result).not.toBe(describeInterruptHint(english, blockedTarget('unknown')));
  });
});

describe('describeInterruptHint: which message each reason picks', () => {
  it('picks the exited message for an exited process and the unknown message for an unknown status', () => {
    expect(describeInterruptHint(english, blockedTarget('exited'))).toBe(
      english.hints.interruptUnavailableExited
    );
    expect(describeInterruptHint(english, blockedTarget('unknown'))).toBe(
      english.hints.interruptUnavailableUnknown
    );
  });
});

describe('describeActionBlock: which message each reason picks', () => {
  it('picks one message per reason, and the interrupt reasons read as the interrupt hint does', () => {
    expect(describeActionBlock(dummyMessages, 'no-window-on-screen')).toBe(
      dummyMessages.actionBlocks.noWindowOnScreen
    );
    expect(describeActionBlock(dummyMessages, 'settings-open')).toBe(
      dummyMessages.actionBlocks.settingsOpen
    );
    expect(describeActionBlock(dummyMessages, 'no-windows')).toBe(
      dummyMessages.actionBlocks.noWindows
    );
    expect(describeActionBlock(dummyMessages, 'windows-unread')).toBe(
      dummyMessages.actionBlocks.windowsUnread
    );
    expect(describeActionBlock(dummyMessages, 'board-open')).toBe(
      dummyMessages.actionBlocks.boardOpen
    );
    expect(describeActionBlock(dummyMessages, 'nowhere-to-go')).toBe(
      dummyMessages.actionBlocks.nowhereToGo
    );
    expect(describeActionBlock(dummyMessages, 'nothing-needs-you')).toBe(
      dummyMessages.actionBlocks.nothingNeedsYou
    );
    expect(describeActionBlock(dummyMessages, 'canvas-only')).toBe(
      dummyMessages.sidebar.canvasOnly
    );
    expect(describeActionBlock(dummyMessages, 'exited')).toBe(
      describeInterruptHint(dummyMessages, blockedTarget('exited'))
    );
    expect(describeActionBlock(dummyMessages, 'unknown')).toBe(
      describeInterruptHint(dummyMessages, blockedTarget('unknown'))
    );
  });
});

/** What was typed into the picker, as its model quotes it back. */
const REV = sanitizeForDisplay('rev');
const ZZZ = sanitizeForDisplay('zzz');

describe('describePickerEmpty and describePickerResults', () => {
  it('names each kind of empty result, quoting what was typed and pointing to the other mode', () => {
    expect(describePickerEmpty(dummyMessages, { kind: 'no-windows' })).toEqual({
      title: dummyMessages.picker.noWindows,
      hint: null,
    });
    expect(describePickerEmpty(dummyMessages, { kind: 'windows-unread' })).toEqual({
      title: dummyMessages.picker.windowsUnread,
      hint: null,
    });
    expect(describePickerEmpty(dummyMessages, { kind: 'no-window-match', query: REV })).toEqual({
      title: dummyMessages.picker.noWindowMatch(REV),
      hint: dummyMessages.picker.noWindowMatchHint,
    });
    expect(describePickerEmpty(dummyMessages, { kind: 'no-command-match', query: ZZZ })).toEqual({
      title: dummyMessages.picker.noCommandMatch(ZZZ),
      hint: dummyMessages.picker.noCommandMatchHint,
    });
  });

  it('counts the actions in the commands mode and the windows in the windows mode, or reads the empty title', () => {
    expect(describePickerResults(dummyMessages, 'commands', 3, null)).toBe(
      dummyMessages.picker.commandCount(3)
    );
    expect(describePickerResults(dummyMessages, 'windows', 3, null)).toBe(
      dummyMessages.picker.windowCount(3)
    );
    expect(
      describePickerResults(dummyMessages, 'windows', 0, { kind: 'no-window-match', query: REV })
    ).toBe(dummyMessages.picker.noWindowMatch(REV));
    expect(
      describePickerResults(dummyMessages, 'commands', 0, {
        kind: 'no-command-match',
        query: ZZZ,
      })
    ).toBe(dummyMessages.picker.noCommandMatch(ZZZ));
    // With no window open, the New window offer is a row while the empty title is read.
    expect(describePickerResults(dummyMessages, 'windows', 1, { kind: 'no-windows' })).toBe(
      dummyMessages.picker.noWindows
    );
  });
});

/** A window's display name, room name, vendor and folder, as the registry prepares them. */
const REVIEWER = sanitizeForDisplay('reviewer');
const YAGURA_ROOM = formatPathForDisplay('yagura');
const VENDOR = sanitizeForDisplay('claude-code');
const CWD = formatPathForDisplay('/work/yagura');

describe('describePickerWindowRow and describePickerActionRow', () => {
  const facts: PickerWindowRowFacts = {
    name: REVIEWER,
    status: 'waiting_input',
    isAwaitingPermission: true,
    place: YAGURA_ROOM,
    isCurrent: false,
  };

  it('reads a window row as its sidebar row, then its place, then Current only for the current window', () => {
    const placed = dummyMessages.picker.windowRowPlace(
      describeWindowRow(dummyMessages, REVIEWER, 'waiting_input', true),
      YAGURA_ROOM
    );
    expect(describePickerWindowRow(dummyMessages, facts)).toBe(placed);
    expect(describePickerWindowRow(dummyMessages, { ...facts, isCurrent: true })).toBe(
      dummyMessages.picker.windowRowCurrent(placed)
    );
  });

  it('reads an action row as its name, with its key only when it has one', () => {
    const name = dummyMessages.settings.keyboardActionName('tile-windows');
    const key = dummyMessages.keyNames.chord([
      dummyMessages.keyNames.ctrl,
      sanitizeForDisplay('T'),
    ]);
    expect(describePickerActionRow(dummyMessages, name, null)).toBe(name);
    expect(describePickerActionRow(dummyMessages, name, key)).toBe(
      dummyMessages.picker.actionRowKey(name, key)
    );
  });
});

describe('describeWait and describeWaited', () => {
  const asked = sanitizeForDisplay('Bash: npm test');

  it('says how long and what for, leaving out what nothing told', () => {
    const { formats } = dummyMessages;
    const waited = formats.waiting(formats.waitedFor(4));
    expect(describeWait(dummyMessages, 4, asked)).toBe(formats.sentences([waited, asked]));
    expect(describeWait(dummyMessages, 4, null)).toBe(formats.sentences([waited]));
    expect(describeWait(dummyMessages, null, asked)).toBe(formats.sentences([asked]));
    expect(describeWait(dummyMessages, null, null)).toBeNull();
  });

  it.each([
    [0, 'Just now'],
    [1, '1 min'],
    [59, '59 min'],
    [60, '1 h 0 min'],
    [1565, '26 h 5 min'],
  ])('writes %i minutes in English as %j', (minutes, expected) => {
    expect(describeWaited(english, minutes)).toBe(expected);
  });
});

describe('describeWindowRow', () => {
  it('names the window and its status word', () => {
    expect(describeWindowRow(dummyMessages, REVIEWER, 'waiting_input', false)).toBe(
      dummyMessages.formats.windowRow(REVIEWER, dummyMessages.statusLabels.waiting_input)
    );
  });

  it('adds the permission wait only while the window waits for the user', () => {
    expect(describeWindowRow(dummyMessages, REVIEWER, 'waiting_input', true)).toBe(
      dummyMessages.formats.windowRowAwaitingPermission(
        dummyMessages.formats.windowRow(REVIEWER, dummyMessages.statusLabels.waiting_input)
      )
    );
  });
});

describe('describeWindowLocation', () => {
  it('is the header description without any mark', () => {
    const facts: WindowHeaderFacts = {
      vendor: VENDOR,
      cwd: CWD,
      showsMcpMark: false,
      showsStatusReportMark: false,
      queuedCount: undefined,
    };
    expect(describeWindowLocation(dummyMessages, facts)).toBe(
      describeWindowHeader(dummyMessages, facts)
    );
    expect(describeWindowLocation(dummyMessages, { ...facts, vendor: null })).toBe(
      describeWindowHeader(dummyMessages, { ...facts, vendor: null })
    );
  });
});

describe('describeWindowHeader', () => {
  const NO_MARKS: WindowHeaderFacts = {
    vendor: VENDOR,
    cwd: CWD,
    showsMcpMark: false,
    showsStatusReportMark: false,
    queuedCount: undefined,
  };

  it('says only where the window runs while no mark shows', () => {
    expect(describeWindowHeader(dummyMessages, NO_MARKS)).toBe(
      dummyMessages.formats.sentences([dummyMessages.formats.windowHeaderVendorCwd(VENDOR, CWD)])
    );
  });

  it('names only the working directory for a window without a vendor', () => {
    expect(describeWindowHeader(dummyMessages, { ...NO_MARKS, vendor: null })).toBe(
      dummyMessages.formats.sentences([dummyMessages.formats.windowHeaderCwd(CWD)])
    );
  });

  it('adds the meaning of each mark the header shows, in the order they show', () => {
    const facts = {
      ...NO_MARKS,
      showsMcpMark: true,
      showsStatusReportMark: true,
      queuedCount: 3,
    };
    expect(describeWindowHeader(dummyMessages, facts)).toBe(
      dummyMessages.formats.sentences([
        dummyMessages.formats.windowHeaderVendorCwd(VENDOR, CWD),
        dummyMessages.hints.mcpConnected,
        dummyMessages.hints.statusReportsMissing,
        dummyMessages.formats.queuedMessages(3),
      ])
    );
  });

  it('ends every English sentence with one full stop, whether or not its text has one', () => {
    const text = describeWindowHeader(english, {
      ...NO_MARKS,
      showsMcpMark: true,
      showsStatusReportMark: true,
      queuedCount: 1,
    });
    expect(text).toBe(
      [
        `${english.formats.windowHeaderVendorCwd(VENDOR, CWD)}.`,
        `${english.hints.mcpConnected}.`,
        english.hints.statusReportsMissing,
        `${english.formats.queuedMessages(1)}.`,
      ].join(' ')
    );
  });
});

describe('describeExitedWindow', () => {
  it('names the window without an exit code until one is known, and with it after', () => {
    const reviewer = sanitizeForDisplay('reviewer');
    expect(describeExitedWindow(dummyMessages, reviewer, null)).toBe(
      'DUMMY_workArea_windowExited(reviewer)'
    );
    expect(describeExitedWindow(dummyMessages, reviewer, 0)).toBe(
      'DUMMY_workArea_windowExitedWithCode(reviewer,0)'
    );

    // The card draws the title from its parts, so the parts make up the English sentence.
    for (const [exitCode, sentence] of [
      [null, '“reviewer” exited'],
      [3, '“reviewer” exited (exit code 3)'],
    ] as const) {
      const parts = describeExitedWindowParts(english, reviewer, exitCode);
      expect(parts.name).toBe('reviewer');
      expect(`${parts.before}${parts.name}${parts.after}`).toBe(sentence);
      expect(parts.sentence).toBe(`${parts.before}${parts.name}${parts.after}`);
      expect(parts.sentence).toBe(describeExitedWindow(english, reviewer, exitCode));
      expect(describeExitedWindow(english, reviewer, exitCode)).toBe(sentence);
    }
  });
});
