import { describe, it, expect } from 'vitest';

import appSource from '../shell/AppShell.svelte?raw';
import sessionClientSource from '../ipc/session-client.ts?raw';
import approvalDialogSource from './ApprovalDialog.svelte?raw';
import { findTagEnd, functionBody } from '../test-utils/markup-scan';

/**
 * Every contract below is measured by scanning source text, with no jsdom:
 * where focus actually lands, the real stacking order, and the 500 ms guard
 * as observed by a real click are left to the end-to-end tests.
 */
const source = approvalDialogSource;

/** The opening tag of the `<button>` element whose content or attributes contain `marker`. */
function buttonTagContaining(text: string, marker: string): string {
  const markerIndex = text.indexOf(marker);
  if (markerIndex === -1) {
    return '';
  }
  const start = text.lastIndexOf('<button', markerIndex);
  if (start === -1) {
    return '';
  }
  const end = findTagEnd(text, start);
  return end === -1 ? '' : text.slice(start, end + 1);
}

describe('ApprovalDialog.svelte: Deny and Approve buttons', () => {
  it('each button decides only through the function whose first statement asks isWithinGuard', () => {
    const body = functionBody(source, 'decide');
    // First statement after the opening brace: isWithinGuard gates the decision, so a click
    // inside the 500 ms guard performs nothing.
    const afterBrace = body.slice(1).trimStart();
    expect(afterBrace.startsWith('if (!isWithinGuard(openedAt, ')).toBe(true);
    expect(source.match(/onDecide\(/g)).toHaveLength(1);
    expect(body).toContain('onDecide(');
    for (const [marker, decision] of [
      ['{buttons.deny}', 'decide(false)'],
      ['{buttons.approve}', 'decide(true)'],
    ] as const) {
      expect(buttonTagContaining(source, marker)).toContain(`on:click={() => ${decision}}`);
    }
  });
});

describe('ApprovalDialog.svelte: decide_approval invocation', () => {
  it('somewhere the dialog (or a module it calls into) invokes decide_approval with request_id and approved', () => {
    // The Tauri call site is not pinned to this one file: App.svelte may own
    // it (as it owns close/interrupt today) or a session-client wrapper may.
    // What is pinned is that the two arguments the daemon requires are both
    // supplied wherever the call is made.
    const haystacks = [source, appSource, sessionClientSource];
    const found = haystacks.some((text) => {
      const callIndex = text.indexOf("'decide_approval'");
      if (callIndex === -1) {
        return false;
      }
      const window = text.slice(callIndex, callIndex + 300);
      return window.includes('request_id') && window.includes('approved');
    });
    expect(found).toBe(true);
  });
});
