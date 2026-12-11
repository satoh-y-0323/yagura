/**
 * What the reading pane draws of a text an agent wrote: text, never markup, with
 * hidden characters written out. The instruction the plan carries is drawn at
 * once, so the rendered HTML measures it.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import { formatDocumentBlock, sanitizeForDisplay } from '../display/untrusted-text';
import type { PlanTaskInfo } from '../ipc/plan-boundary';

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
  report: null,
  review_mark: null,
  has_instruction: true,
  instruction: INSTRUCTION,
  instruction_attachment_id: null,
};

describe('ReadingPane', () => {
  const { body } = render(ReadingPane, {
    props: {
      task: TASK,
      kind: 'instruction',
      source: { kind: 'inline', text: INSTRUCTION },
      isOverlaid: false,
      workWidth: null,
      onRead: () => Promise.reject(new Error('an inline text is not read')),
      onCopy: () => Promise.resolve(),
      onClose: () => undefined,
      onGoneChange: () => undefined,
    },
  });

  it('draws the text and the title as text, with a hidden character written out', () => {
    expect(body).not.toContain('<script>');
    expect(body).not.toContain('<b>');
    expect(body).not.toContain('<img');
    expect(body).toContain('&lt;script>');
    expect(body).toContain('\\u{202E}');
    expect(body).not.toContain('\u202E');
  });
});
