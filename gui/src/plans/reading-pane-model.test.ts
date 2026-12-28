/** The reading pane's state: what is read next, how a read ends, and when a newer text is offered. */
import { describe, it, expect } from 'vitest';

import { formatDocumentBlock, sanitizeForDisplay } from '../display/untrusted-text';
import type { AgentText, AttachmentPart, PlanTaskInfo, TaskReport } from '../ipc/plan-boundary';
import { CommandFailureError } from '../ipc/session-boundary';
import {
  newerSource,
  openReading,
  pendingRead,
  readBytes,
  readingSourceOf,
  receiveFailure,
  receivePart,
  requestMore,
  wholeText,
  type Reading,
  type ReadingKind,
} from './reading-pane-model';

const FIRST = 'a-00000000000000000000000000000001';
const SECOND = 'a-00000000000000000000000000000002';

function agentText(raw: string): AgentText {
  return { raw, shown: formatDocumentBlock(raw) };
}

function part(raw: string, nextOffset: number | null, totalBytes: number): AttachmentPart {
  return { offset: 0, next_offset: nextOffset, total_bytes: totalBytes, text: agentText(raw) };
}

const REPORT: TaskReport = {
  outcome: 'succeeded',
  summary: sanitizeForDisplay('done'),
  attachment_id: FIRST,
  reported_at: 1,
};

function task(overrides: Partial<PlanTaskInfo> = {}): PlanTaskInfo {
  return {
    task_id: 't1',
    title: sanitizeForDisplay('Task'),
    role: null,
    depends_on: [],
    writes: [],
    wave: 0,
    parent: null,
    user: null,
    resolved: { source: 'unassigned', assignment: null },
    window_id: null,
    window_opened: false,
    report: REPORT,
    review_mark: null,
    has_instruction: false,
    instruction: null,
    instruction_attachment_id: null,
    ...overrides,
  };
}

function open(of: PlanTaskInfo = task(), kind: ReadingKind = 'report'): Reading {
  const source = readingSourceOf(of, kind);
  if (source === null) {
    throw new Error(`the task holds no ${kind}`);
  }
  return openReading(of, kind, source, 1);
}

function notFound(code: string): CommandFailureError {
  return new CommandFailureError({
    kind: 'rejected',
    code,
    message: code,
    rejectedArgument: null,
    text: code,
  });
}

describe('reading an attachment', () => {
  it('reads from the start, then from each next_offset, until the whole text is held', () => {
    let reading = open();
    expect(reading.phase).toBe('loading');
    expect(pendingRead(reading)).toEqual({ attachmentId: FIRST, offset: 0 });

    reading = receivePart(reading, 1, part('ab', 2, 4));
    expect(reading.phase).toBe('ready');
    expect(pendingRead(reading)).toBeNull();
    expect(readBytes(reading)).toBe(2);
    expect(wholeText(reading)).toBeNull();

    reading = requestMore(reading);
    expect(requestMore(reading)).toBe(reading);
    expect(pendingRead(reading)).toEqual({ attachmentId: FIRST, offset: 2 });

    reading = receivePart(reading, 1, part('cd', null, 4));
    expect(reading.isLoadingMore).toBe(false);
    expect(requestMore(reading)).toBe(reading);
    expect(readBytes(reading)).toBe(4);
    expect(wholeText(reading)).toBe('abcd');
  });

  it('tells a text that is gone from a read that failed', () => {
    expect(receiveFailure(open(), 1, notFound('attachment_not_found')).phase).toBe('gone');
    expect(receiveFailure(open(), 1, notFound('internal')).phase).toBe('failed');
    expect(receiveFailure(open(), 1, new Error('no reply')).phase).toBe('failed');
  });

  it('drops the reply to an earlier reading', () => {
    const reading = open();
    expect(receivePart(reading, 0, part('stale', null, 5))).toBe(reading);
    expect(receiveFailure(reading, 0, notFound('attachment_not_found'))).toBe(reading);
  });
});

describe('the text a task holds', () => {
  it('is the attachment with any instruction beside it, else that instruction, else nothing', () => {
    const inline = task({ report: null, instruction: agentText('Go.'), has_instruction: true });
    expect(readingSourceOf(inline, 'report')).toBeNull();
    expect(readingSourceOf(inline, 'instruction')).toEqual({
      kind: 'inline',
      text: inline.instruction,
    });
    expect(readingSourceOf(task({ instruction_attachment_id: SECOND }), 'instruction')).toEqual({
      kind: 'attachment',
      attachmentId: SECOND,
      note: null,
    });
    const both = task({
      instruction: agentText('Go.'),
      instruction_attachment_id: SECOND,
      has_instruction: true,
    });
    expect(readingSourceOf(both, 'instruction')).toEqual({
      kind: 'attachment',
      attachmentId: SECOND,
      note: both.instruction,
    });
    expect(readingSourceOf(both, 'report')).toEqual({
      kind: 'attachment',
      attachmentId: FIRST,
      note: null,
    });
    let combined = open(both, 'instruction');
    expect(pendingRead(combined)).toEqual({ attachmentId: SECOND, offset: 0 });
    expect(wholeText(combined)).toBeNull();
    combined = receivePart(combined, 1, part('body', null, 4));
    expect(wholeText(combined)).toBe('Go.\n\nbody');

    const reading = open(inline, 'instruction');
    expect(reading.phase).toBe('ready');
    expect(pendingRead(reading)).toBeNull();
    expect(wholeText(reading)).toBe('Go.');
  });

  it('is offered as newer only once it differs from the one being read', () => {
    const reading = open();
    expect(newerSource(reading, task())).toBeNull();
    expect(newerSource(reading, task({ report: null }))).toBeNull();
    const replaced = task({ report: { ...REPORT, attachment_id: SECOND } });
    expect(newerSource(reading, replaced)).toEqual({
      kind: 'attachment',
      attachmentId: SECOND,
      note: null,
    });

    const inline = task({ instruction: agentText('Go.'), has_instruction: true });
    const opened = open(inline, 'instruction');
    expect(newerSource(opened, inline)).toBeNull();
    expect(newerSource(opened, task({ instruction: agentText('Stop.') }))).not.toBeNull();

    // With both, a change to either one counts, as does either one going away.
    const held = { instruction: agentText('Go.'), instruction_attachment_id: FIRST };
    const both = open(task(held), 'instruction');
    expect(newerSource(both, task(held))).toBeNull();
    for (const change of [
      { instruction: agentText('Stop.') },
      { instruction_attachment_id: SECOND },
      { instruction: null },
      { instruction_attachment_id: null },
    ]) {
      expect(newerSource(both, task({ ...held, ...change }))).not.toBeNull();
    }
  });
});
