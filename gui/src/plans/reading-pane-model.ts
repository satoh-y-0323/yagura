/**
 * The state of what is read in the Board's pane: one task's report or instruction, read
 * part by part. Pure: the pane makes the reads and hands their outcomes back.
 */
import { commandRejectionCode } from '../command-failure-model';
import type { AgentText, AttachmentPart, PlanTaskInfo, ReportOutcome } from '../ipc/plan-boundary';
import type { StoredWidthSpec } from '../layout/stored-width';

/** Below this width of the columns and the pane together, the pane lies over the columns. */
export const PANE_OVERLAY_BELOW = 800;

/** How the pane keeps its width beside the columns. */
export const BOARD_PANE_WIDTH: StoredWidthSpec = {
  key: 'yagura.reading-pane-width',
  min: 300,
  defaultWidth: 420,
  max: { fraction: 0.7 },
};

export type ReadingKind = 'report' | 'instruction';

/**
 * Where a text is: an attachment to read, or text the plan itself carries. A task
 * may hold both for its instruction; the plan's own is then the attachment's `note`.
 */
export type ReadingSource =
  | { kind: 'attachment'; attachmentId: string; note: AgentText | null }
  | { kind: 'inline'; text: AgentText };

export interface Reading {
  kind: ReadingKind;
  source: ReadingSource;
  /** The report the text belongs to, as it was when opened; `null` for an instruction. */
  report: { outcome: ReportOutcome; reported_at: number } | null;
  /** Tells the replies to this reading from those to an earlier one. */
  serial: number;
  /** `loading` until the first part; `gone` when no such text can be read any more. */
  phase: 'loading' | 'ready' | 'gone' | 'failed';
  parts: readonly AgentText[];
  /** The offset to read next, `null` once the whole text is read. */
  nextOffset: number | null;
  totalBytes: number;
  isLoadingMore: boolean;
}

/** The text of `task` of the given kind, `null` when it has none to open. */
export function readingSourceOf(task: PlanTaskInfo, kind: ReadingKind): ReadingSource | null {
  const attachmentId =
    kind === 'report' ? (task.report?.attachment_id ?? null) : task.instruction_attachment_id;
  const inline = kind === 'instruction' ? task.instruction : null;
  if (attachmentId !== null) {
    return { kind: 'attachment', attachmentId, note: inline };
  }
  return inline !== null ? { kind: 'inline', text: inline } : null;
}

/** Starts reading `source`; a text the plan carries is read whole at once. */
export function openReading(
  task: PlanTaskInfo,
  kind: ReadingKind,
  source: ReadingSource,
  serial: number
): Reading {
  const report =
    kind === 'report' && task.report !== null
      ? { outcome: task.report.outcome, reported_at: task.report.reported_at }
      : null;
  const base = { kind, source, report, serial, isLoadingMore: false, nextOffset: null };
  return source.kind === 'inline'
    ? {
        ...base,
        phase: 'ready',
        parts: [source.text],
        totalBytes: new TextEncoder().encode(source.text.raw).length,
      }
    : { ...base, phase: 'loading', parts: [], totalBytes: 0 };
}

/** The read the pane is waiting to make for this reading, `null` when there is none. */
export function pendingRead(reading: Reading): { attachmentId: string; offset: number } | null {
  if (reading.source.kind !== 'attachment') {
    return null;
  }
  const { attachmentId } = reading.source;
  if (reading.phase === 'loading') {
    return { attachmentId, offset: 0 };
  }
  return reading.isLoadingMore && reading.nextOffset !== null
    ? { attachmentId, offset: reading.nextOffset }
    : null;
}

/** Asks for the next part; unchanged when there is none or one is already asked for. */
export function requestMore(reading: Reading): Reading {
  return reading.phase === 'ready' && reading.nextOffset !== null && !reading.isLoadingMore
    ? { ...reading, isLoadingMore: true }
    : reading;
}

/** Adds the part read for the reading numbered `serial`. */
export function receivePart(reading: Reading, serial: number, part: AttachmentPart): Reading {
  if (reading.serial !== serial) {
    return reading;
  }
  return {
    ...reading,
    phase: 'ready',
    parts: [...reading.parts, part.text],
    nextOffset: part.next_offset,
    totalBytes: part.total_bytes,
    isLoadingMore: false,
  };
}

/** Records that the read for the reading numbered `serial` failed. */
export function receiveFailure(reading: Reading, serial: number, error: unknown): Reading {
  if (reading.serial !== serial) {
    return reading;
  }
  const phase = commandRejectionCode(error) === 'attachment_not_found' ? 'gone' : 'failed';
  return { ...reading, phase, isLoadingMore: false };
}

/**
 * The text `task` now holds in place of the one being read, `null` when it is
 * the same or the task holds none.
 */
export function newerSource(reading: Reading, task: PlanTaskInfo): ReadingSource | null {
  const current = readingSourceOf(task, reading.kind);
  if (current === null) {
    return null;
  }
  return isSameSource(reading.source, current) ? null : current;
}

function isSameSource(a: ReadingSource, b: ReadingSource): boolean {
  if (a.kind === 'inline' || b.kind === 'inline') {
    return a.kind === 'inline' && b.kind === 'inline' && a.text.raw === b.text.raw;
  }
  return a.attachmentId === b.attachmentId && a.note?.raw === b.note?.raw;
}

/** Bytes of the text read so far. */
export function readBytes(reading: Reading): number {
  return reading.nextOffset ?? reading.totalBytes;
}

/**
 * The whole text as sent, `null` until every part of it is read. A note comes
 * first, a blank line before the attachment.
 */
export function wholeText(reading: Reading): string | null {
  if (reading.phase !== 'ready' || reading.nextOffset !== null) {
    return null;
  }
  const body = reading.parts.map((part) => part.raw).join('');
  const note = reading.source.kind === 'attachment' ? reading.source.note : null;
  return note === null ? body : `${note.raw}\n\n${body}`;
}
