/**
 * What the reading pane draws of a text an agent wrote: text, never markup, with
 * hidden characters written out. The instruction the plan carries is drawn at
 * once, so the rendered HTML measures it.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import { formatDocumentBlock, sanitizeForDisplay } from '../display/untrusted-text';
import type { PlanTaskInfo } from '../ipc/plan-boundary';
import type { ReadingSource } from '../plans/reading-pane-model';
import { plans } from '../ui-messages';

import ReadingPane from './ReadingPane.svelte';

const RAW = "<script>alert('x')</script> <b>bold</b> \u202Eend";

const INSTRUCTION = { raw: RAW, shown: formatDocumentBlock(RAW) };

const TASK: PlanTaskInfo = {
  task_id: 't1',
  title: sanitizeForDisplay('<img src=x>'),
  role: null,
  depends_on: [],
  writes: [],
  wave: 0,
  parent: null,
  user: null,
  resolved: { source: 'unassigned', assignment: null },
  window_id: null,
  window_opened: false,
  report: null,
  review_mark: null,
  has_instruction: true,
  instruction: INSTRUCTION,
  instruction_attachment_id: null,
};

function draw(task: PlanTaskInfo, source: ReadingSource): string {
  return render(ReadingPane, {
    props: {
      task,
      kind: 'instruction',
      source,
      headingId: 'pane-heading',
      onRead: () => Promise.reject(new Error('nothing is read on the server')),
      onShown: () => undefined,
      onCopy: () => Promise.resolve(),
      onClose: () => undefined,
    },
  }).body;
}

describe('ReadingPane', () => {
  const body = draw(TASK, { kind: 'inline', text: INSTRUCTION });

  it('draws the text and the title as text, with a hidden character written out', () => {
    expect(body).not.toContain('<script>');
    expect(body).not.toContain('<b>');
    expect(body).not.toContain('<img');
    expect(body).toContain('&lt;script>');
    expect(body).toContain('\\u{202E}');
    expect(body).not.toContain('\u202E');
  });

  it('draws the instruction the plan carries above the attachment, as text', () => {
    const attachmentId = 'a-00000000000000000000000000000001';
    const task = { ...TASK, instruction_attachment_id: attachmentId };
    const both = draw(task, { kind: 'attachment', attachmentId, note: INSTRUCTION });
    expect(both).not.toContain('<script>');
    expect(both).toContain('\\u{202E}');
    const noteAt = both.indexOf('&lt;script>');
    expect(noteAt).toBeGreaterThan(-1);
    expect(both.indexOf('<hr')).toBeGreaterThan(noteAt);
    expect(both.indexOf('aria-busy="true"')).toBeGreaterThan(both.indexOf('<hr'));
    expect(both).not.toContain(plans.newerInstruction);

    // Only the plan's own text was replaced.
    const replaced = { raw: 'Stop.', shown: formatDocumentBlock('Stop.') };
    expect(
      draw(
        { ...task, instruction: replaced },
        { kind: 'attachment', attachmentId, note: INSTRUCTION }
      )
    ).toContain(plans.newerInstruction);
  });
});
