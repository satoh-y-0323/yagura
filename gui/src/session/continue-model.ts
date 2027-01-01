/**
 * What the user is shown before a window's work goes on in another CLI, and
 * whether the new window then received it, as pure functions.
 */
import { formatWholePathForDisplay, sanitizeForDisplay } from '../display/untrusted-text';
import type { DisplayLine } from '../display/untrusted-text';
import type { UiText } from '../display/ui-text';
import type { TranscriptPlace, WindowInfo } from '../ipc/session-boundary';
import { continuing } from '../ui-messages';

/** The daemon's `error.code` for a place that is no longer the one shown. */
export const TRANSCRIPT_CHANGED_CODE = 'transcript_changed';

/** The most bytes of UTF-8 a next request may be; the daemon owns the rule (`CONTINUE_REQUEST_MAX_BYTES`). */
export const REQUEST_MAX_BYTES = 4096;

/** One line of a place: what it is, and the text in full. */
export interface PlaceLine {
  key: 'path' | 'real' | 'handed' | 'environment';
  label: UiText;
  value: DisplayLine;
}

/** A place as the lines the user judges it by, none of them cut short. */
export function placeLines(place: TranscriptPlace): PlaceLine[] {
  const { path, real_path: real, handed_path: handed, environment } = place;
  const lines: PlaceLine[] = [
    { key: 'path', label: continuing.placeLabel, value: formatWholePathForDisplay(path) },
  ];
  if (real !== undefined) {
    lines.push({
      key: 'real',
      label: continuing.realPlaceLabel,
      value: formatWholePathForDisplay(real),
    });
  }
  if (environment !== undefined) {
    lines.push({
      key: 'environment',
      label: continuing.environmentLabel,
      value: formatWholePathForDisplay(environment),
    });
  }
  if (handed !== undefined) {
    lines.push({
      key: 'handed',
      label: continuing.handedPlaceLabel,
      value: formatWholePathForDisplay(handed),
    });
  }
  return lines;
}

/** Why `request` cannot be sent, `null` when it can. The daemon owns the rest of its rules. */
export function requestRefusal(request: string): UiText | null {
  if (request.trim() === '') {
    return continuing.writeRequest;
  }
  const bytes = new TextEncoder().encode(request.replace(/\r\n?/g, '\n')).length;
  return bytes > REQUEST_MAX_BYTES ? continuing.requestTooLong : null;
}

/** What has become of a window opened to go on with another's work. */
export interface Receipt {
  windowId: string;
  /** Its name, `null` until a window list has held it. */
  name: DisplayLine | null;
  outcome: ReceiptOutcome;
}

/**
 * `'unconfirmed'` until the window's CLI reports that it started on the
 * request (`'received'`), or the window ends or goes without that.
 */
export type ReceiptOutcome =
  | { kind: 'unconfirmed' }
  | { kind: 'received' }
  | { kind: 'ended'; exitCode: number | null }
  | { kind: 'gone' };

/** The receipt of a window that has just been opened. */
export function newReceipt(windowId: string): Receipt {
  return { windowId, name: null, outcome: { kind: 'unconfirmed' } };
}

/**
 * `receipt` after a window list. An outcome other than `'unconfirmed'` is
 * final. A window no list has held yet is not taken for gone: the list may
 * have been read before it opened.
 */
export function withWindowList(receipt: Receipt, windows: readonly WindowInfo[]): Receipt {
  if (receipt.outcome.kind !== 'unconfirmed') {
    return receipt;
  }
  const info = windows.find((window) => window.window_id === receipt.windowId);
  if (info === undefined) {
    return receipt.name === null ? receipt : { ...receipt, outcome: { kind: 'gone' } };
  }
  const name = sanitizeForDisplay(info.name);
  if (info.continues?.started === true) {
    return { ...receipt, name, outcome: { kind: 'received' } };
  }
  return info.detected.status === 'exited'
    ? { ...receipt, name, outcome: { kind: 'ended', exitCode: info.exit_code } }
    : { ...receipt, name };
}

/** A window opened from one opening of the dialog, and what has become of it. */
export interface Continued<Opening> {
  opening: Opening;
  receipt: Receipt;
}

/** The dialog that continues a window's work: its last opening, and whether it is still there. */
export interface ContinueDialogState<Opening> {
  opening: Opening;
  isOpen: boolean;
}

/**
 * Every window in `continued` after a window list. Those that are settled are
 * left out, except the one the dialog is of; `ended` are the ones that have
 * just ended without having received their request and that no dialog tells of.
 */
export function followContinued<Opening>(
  continued: readonly Continued<Opening>[],
  windows: readonly WindowInfo[],
  dialog: ContinueDialogState<Opening>
): { continued: Continued<Opening>[]; ended: Receipt[] } {
  const followed = continued.map(({ opening, receipt }) => ({
    opening,
    before: receipt,
    receipt: withWindowList(receipt, windows),
  }));
  return {
    continued: followed
      .filter(
        ({ opening, receipt }) =>
          receipt.outcome.kind === 'unconfirmed' || opening === dialog.opening
      )
      .map(({ opening, receipt }) => ({ opening, receipt })),
    ended: followed
      .filter(
        ({ opening, before, receipt }) =>
          receipt !== before &&
          receipt.outcome.kind === 'ended' &&
          !(dialog.isOpen && opening === dialog.opening)
      )
      .map(({ receipt }) => receipt),
  };
}

/** The receipt the dialog of `opening` tells, `null` while it has opened nothing. */
export function receiptOf<Opening>(
  continued: readonly Continued<Opening>[],
  opening: Opening
): Receipt | null {
  return continued.find((one) => one.opening === opening)?.receipt ?? null;
}

/** The heading and the sentence a receipt is told by. */
export function receiptText({ name, outcome }: Receipt): { heading: UiText; text: UiText } {
  switch (outcome.kind) {
    case 'unconfirmed':
      return { heading: continuing.unconfirmedHeading, text: continuing.unconfirmed(name) };
    case 'received':
      return { heading: continuing.receivedHeading, text: continuing.received(name) };
    case 'ended':
      return { heading: continuing.failedHeading, text: continuing.ended(outcome.exitCode) };
    case 'gone':
      return { heading: continuing.failedHeading, text: continuing.gone };
  }
}
