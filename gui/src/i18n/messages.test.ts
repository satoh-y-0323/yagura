/**
 * Locale coverage is compiler-enforced: `Messages` is derived via `typeof`
 * from the English resource, so a locale missing a key is a type error rather
 * than a runtime surprise. The dummy locale is `test-utils/dummy-messages.ts`.
 */
import { describe, it, expect } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import { resolveMessages } from './messages';
import { describeWindowCall } from './render';

describe('unknownReasons', () => {
  it('unknownReasons.short/explanation/chatWord each cover exactly the six UnknownReason wire values', () => {
    const expected = [
      'no_definition',
      'no_rule_matched',
      'screen_lost',
      'detector_stopped',
      'not_yet_judged',
      'declared_unknown',
    ].sort();
    expect(Object.keys(resolveMessages().unknownReasons.short).sort()).toEqual(expected);
    expect(Object.keys(resolveMessages().unknownReasons.explanation).sort()).toEqual(expected);
    expect(Object.keys(resolveMessages().unknownReasons.chatWord).sort()).toEqual(expected);
  });
});

it('says what a window that started waiting needs, quoting its name, and leaves the go-to button’s sentence unquoted', () => {
  const english = resolveMessages();
  const reviewer = sanitizeForDisplay('reviewer');
  expect(describeWindowCall(english, reviewer, 'waiting_approval')).toBe(
    '“reviewer” needs approval'
  );
  expect(describeWindowCall(english, reviewer, 'waiting_answer')).toBe(
    '“reviewer” needs an answer'
  );
  expect(describeWindowCall(english, reviewer, 'waiting_input')).toBe('“reviewer” needs input');
  expect(english.workArea.goToWindow(reviewer)).toBe('Go to reviewer');
});

it('says how long a request still waits in seconds, and in minutes once that is long', () => {
  const { approvalTimeLeft } = resolveMessages().dialogs;
  expect(approvalTimeLeft(60)).toBe('Denied automatically in 60 s');
  expect(approvalTimeLeft(119)).toBe('Denied automatically in 119 s');
  expect(approvalTimeLeft(600)).toBe('Denied automatically in 10 min 0 s');
});
