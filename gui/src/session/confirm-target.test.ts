/**
 * `Unknown` and `Exited` are asymmetric on purpose: the daemon's state gate
 * (`control.rs`) applies only to `interrupt`, so `close` stays the only way to
 * clean up a window that detection cannot classify.
 */
import { describe, it, expect, vi } from 'vitest';

import { formatPathForDisplay, sanitizeForDisplay } from '../display/untrusted-text';
import {
  confirmCopy,
  resolveConfirmTarget,
  type ConfirmSubject,
  type WindowOperation,
} from './confirm-target';
import { chat } from '../ui-messages';
import { dummyMessages } from '../test-utils/dummy-messages';
import type { WindowStatus } from '../ipc/session-boundary';

const OPERATIONS: WindowOperation[] = ['close', 'interrupt'];

const ALWAYS_ALLOWED_STATUSES: WindowStatus[] = [
  'running',
  'waiting_input',
  'waiting_approval',
  'interrupted',
  'idle',
];

describe('resolveConfirmTarget: normal states', () => {
  describe.each(ALWAYS_ALLOWED_STATUSES)('status %s', (status) => {
    it.each(OPERATIONS)('allows %s with a confirmation dialog', (operation) => {
      expect(resolveConfirmTarget(status, operation)).toEqual({
        allowed: true,
        requiresConfirmation: true,
      });
    });
  });
});

describe('resolveConfirmTarget: status unknown', () => {
  it('allows close with a confirmation dialog (the only cleanup path for undetectable windows)', () => {
    expect(resolveConfirmTarget('unknown', 'close')).toEqual({
      allowed: true,
      requiresConfirmation: true,
    });
  });

  it('suppresses interrupt (the daemon state gate would reject it anyway), naming unknown as the reason', () => {
    expect(resolveConfirmTarget('unknown', 'interrupt')).toEqual({
      allowed: false,
      requiresConfirmation: false,
      reason: 'unknown',
    });
  });
});

describe('resolveConfirmTarget: status exited', () => {
  it('allows close with a confirmation dialog (lets a human clean up a stray job)', () => {
    expect(resolveConfirmTarget('exited', 'close')).toEqual({
      allowed: true,
      requiresConfirmation: true,
    });
  });

  it('suppresses interrupt (there is no child left to interrupt), naming exited as the reason', () => {
    expect(resolveConfirmTarget('exited', 'interrupt')).toEqual({
      allowed: false,
      requiresConfirmation: false,
      reason: 'exited',
    });
  });
});

/**
 * The blocked arm must carry a reason a caller
 * can branch on, distinct between `unknown` and `exited`, and the allowed
 * arm must not carry one at all -- a caller cannot read a reason for an
 * operation that was never refused.
 */
describe('resolveConfirmTarget: the blocked reason is distinguishable', () => {
  it('gives unknown and exited distinct reasons for a suppressed interrupt', () => {
    const unknownTarget = resolveConfirmTarget('unknown', 'interrupt');
    const exitedTarget = resolveConfirmTarget('exited', 'interrupt');
    if (unknownTarget.allowed || exitedTarget.allowed) {
      throw new Error('expected interrupt to be blocked for both unknown and exited');
    }
    expect(unknownTarget.reason).not.toBe(exitedTarget.reason);
  });

  it('does not carry a reason when close is allowed', () => {
    const target = resolveConfirmTarget('running', 'close');
    expect(target.allowed).toBe(true);
    expect('reason' in target).toBe(false);
  });

  it('does not carry a reason when interrupt is allowed for an actionable status', () => {
    const target = resolveConfirmTarget('running', 'interrupt');
    expect(target.allowed).toBe(true);
    expect('reason' in target).toBe(false);
  });
});

const ROOM_NAME = formatPathForDisplay('yagura');
const WINDOW_NAME = sanitizeForDisplay('builder');
const PLAN_TITLE = sanitizeForDisplay('release prep');

const CONFIRM_SUBJECTS: ConfirmSubject[] = [
  { operation: 'close', windowName: WINDOW_NAME },
  { operation: 'interrupt', windowName: WINDOW_NAME },
  { operation: 'broadcast' },
  { operation: 'clear_room', roomName: ROOM_NAME },
  { operation: 'delete_room', roomName: ROOM_NAME },
  { operation: 'delete_plan', planTitle: PLAN_TITLE },
];

describe('confirmCopy: one wording source for the confirmation dialog', () => {
  it.each(CONFIRM_SUBJECTS.map((subject) => [subject.operation, subject] as const))(
    'returns a non-empty title, message and label for %s',
    (_operation, subject) => {
      const copy = confirmCopy(subject);
      expect(copy.title.length).toBeGreaterThan(0);
      expect(copy.message.length).toBeGreaterThan(0);
      expect(copy.confirmLabel.length).toBeGreaterThan(0);
    }
  );

  it('gives each operation its own title', () => {
    const titles = CONFIRM_SUBJECTS.map((subject) => confirmCopy(subject).title);
    expect(new Set(titles).size).toBe(CONFIRM_SUBJECTS.length);
  });

  it('gives each operation its own message', () => {
    const bodies = CONFIRM_SUBJECTS.map((subject) => confirmCopy(subject).message);
    expect(new Set(bodies).size).toBe(CONFIRM_SUBJECTS.length);
  });

  it('gives each operation its own action label', () => {
    const labels = CONFIRM_SUBJECTS.map((subject) => confirmCopy(subject).confirmLabel);
    expect(new Set(labels).size).toBe(CONFIRM_SUBJECTS.length);
  });

  it('takes the broadcast wording from the chat resources, not from buttons or dialogs', () => {
    expect(confirmCopy({ operation: 'broadcast' })).toEqual({
      title: chat.broadcastConfirmTitle,
      message: chat.broadcastConfirmMessage,
      confirmLabel: chat.broadcastConfirmLabel,
    });
  });
});

describe('confirmCopy: the room operations name the room', () => {
  it('asks before clearing a room, in the wording the room menu was agreed with', () => {
    expect(confirmCopy({ operation: 'clear_room', roomName: ROOM_NAME })).toEqual({
      title: 'Clear the history of “yagura”?',
      message:
        "Every message in this room is deleted, and messages a window has not received yet are taken back. This can't be undone.",
      confirmLabel: 'Clear history',
    });
  });

  it('asks before deleting a room, in the wording the room menu was agreed with', () => {
    expect(
      confirmCopy({ operation: 'delete_room', roomName: formatPathForDisplay('yagura_test') })
    ).toEqual({
      title: 'Delete the room “yagura_test”?',
      message:
        "The room and all its messages are deleted. If a window in this folder uses chat later, the room comes back empty. This can't be undone.",
      confirmLabel: 'Delete room',
    });
  });
});

/**
 * Reloads `confirm-target` with the facade bound to the dummy locale, so a
 * wording that bypasses the locale keys shows up as a mismatch.
 */
async function confirmCopyInDummyLocale(): Promise<typeof confirmCopy> {
  vi.resetModules();
  vi.doMock('../i18n/messages', async (importOriginal) => {
    const actual = await importOriginal<typeof import('../i18n/messages')>();
    const dummy = await import('../test-utils/dummy-messages');
    return { ...actual, resolveMessages: () => dummy.dummyMessages };
  });
  try {
    return (await import('./confirm-target')).confirmCopy;
  } finally {
    vi.doUnmock('../i18n/messages');
    vi.resetModules();
  }
}

describe('confirmCopy: which message each operation picks', () => {
  it('names the window it closes, and confirms with the close-window label', async () => {
    const copy = await confirmCopyInDummyLocale();
    expect(copy({ operation: 'close', windowName: WINDOW_NAME })).toEqual({
      title: dummyMessages.dialogs.closeWindowConfirmTitle(WINDOW_NAME),
      message: dummyMessages.dialogs.closeWindowConfirmMessage,
      confirmLabel: dummyMessages.dialogs.closeWindowConfirmLabel,
    });
  });

  it('names the window it interrupts, and confirms with the interrupt label', async () => {
    const copy = await confirmCopyInDummyLocale();
    expect(copy({ operation: 'interrupt', windowName: WINDOW_NAME })).toEqual({
      title: dummyMessages.dialogs.interruptWindowConfirmTitle(WINDOW_NAME),
      message: dummyMessages.dialogs.interruptWindowConfirmMessage,
      confirmLabel: dummyMessages.buttons.interrupt,
    });
  });

  it('names the plan it deletes, in the plan wording', async () => {
    const copy = await confirmCopyInDummyLocale();
    expect(copy({ operation: 'delete_plan', planTitle: PLAN_TITLE })).toEqual({
      title: dummyMessages.plans.deletePlanConfirmTitle(PLAN_TITLE),
      message: dummyMessages.plans.deletePlanConfirmMessage,
      confirmLabel: dummyMessages.plans.deletePlanButton,
    });
  });

  it('puts the name it was given into the title of every named operation', () => {
    const other = sanitizeForDisplay('reviewer');
    const named: Array<[ConfirmSubject, ConfirmSubject, string]> = [
      [
        { operation: 'close', windowName: WINDOW_NAME },
        { operation: 'close', windowName: other },
        'builder',
      ],
      [
        { operation: 'interrupt', windowName: WINDOW_NAME },
        { operation: 'interrupt', windowName: other },
        'builder',
      ],
      [
        { operation: 'delete_plan', planTitle: PLAN_TITLE },
        { operation: 'delete_plan', planTitle: other },
        'release prep',
      ],
    ];
    for (const [subject, renamed, name] of named) {
      expect(confirmCopy(subject).title).toContain(name);
      expect(confirmCopy(renamed).title).toContain('reviewer');
    }
  });
});
