/**
 * Where the browser puts focus when a dialog opens, what names the dialog, what a request for
 * permission says and that it takes no focus, and which look the Allow and confirm buttons take.
 * The rendered HTML is read with the HTML focus delegate steps: a focusable
 * descendant carrying `autofocus` wins over the first focusable element in
 * tree order.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import { formatApprovalBody, sanitizeForDisplay } from '../display/untrusted-text';
import type { ApprovalRequest, RestoreEntry } from '../ipc/session-boundary';
import { defaultKeysFor } from '../keymap/default-keymap';
import type { EndReason } from '../session/approval-ended';
import { headlineOf } from '../session/approval-target';
import type { ConfirmOperation } from '../session/confirm-target';
import { buttons, chat, dialogs, forms, picker } from '../ui-messages';

import AddWindowDialog from './AddWindowDialog.svelte';
import ApprovalDialog from './ApprovalDialog.svelte';
import ApprovalEnded from './ApprovalEnded.svelte';
import CommandPicker from './CommandPicker.svelte';
import ConfirmDialog from './ConfirmDialog.svelte';
import RenameDialog from './RenameDialog.svelte';
import RestoreDialog from './RestoreDialog.svelte';

interface RenderedElement {
  tag: string;
  attributes: string;
  text: string;
}

const START_TAG = /<([a-zA-Z][\w-]*)((?:\s+[^\s=>/]+(?:="[^"]*")?)*)\s*\/?>/g;

function hasAttribute(attributes: string, name: string): boolean {
  return new RegExp(`(?:^|\\s)${name}(?=[\\s=]|$)`).test(attributes);
}

function isFocusable({ tag, attributes }: RenderedElement): boolean {
  if (hasAttribute(attributes, 'disabled') || hasAttribute(attributes, 'inert')) {
    return false;
  }
  if (hasAttribute(attributes, 'tabindex') || hasAttribute(attributes, 'contenteditable')) {
    return true;
  }
  if (tag === 'a') {
    return hasAttribute(attributes, 'href');
  }
  return ['button', 'input', 'select', 'textarea'].includes(tag);
}

/** Every start tag of `html` in tree order, with the text that follows it up to the next tag. */
function elementsOf(html: string): RenderedElement[] {
  return [...html.matchAll(START_TAG)].map((match) => {
    const after = html.slice((match.index ?? 0) + match[0].length);
    const next = after.indexOf('<');
    return {
      tag: (match[1] ?? '').toLowerCase(),
      attributes: match[2] ?? '',
      text: (next === -1 ? after : after.slice(0, next)).trim(),
    };
  });
}

function attributeOf(attributes: string, name: string): string | null {
  const match = new RegExp(`(?:^|\\s)${name}="([^"]*)"`).exec(attributes);
  return match?.[1] ?? null;
}

function autofocusOf(elements: RenderedElement[]): RenderedElement[] {
  return elements.filter((element) => hasAttribute(element.attributes, 'autofocus'));
}

function closeButtonsOf(elements: RenderedElement[]): RenderedElement[] {
  return elements.filter(
    (element) =>
      element.tag === 'button' &&
      attributeOf(element.attributes, 'aria-label') === forms.closeDialog
  );
}

/** The text inside the heading element `id` names in `html`, or `null` when no heading has it. */
function headingTextOf(html: string, id: string): string | null {
  const escaped = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const match = new RegExp(`<(h[1-6])\\b[^>]*\\sid="${escaped}"[^>]*>([\\s\\S]*?)</\\1>`).exec(
    html
  );
  if (match === null) {
    return null;
  }
  return (match[2] ?? '').replace(/<[^>]*>/g, '').trim();
}

/** The words of `html` as they read, one space between them. */
function wordsOf(html: string): string {
  return html
    .replace(/<!--.*?-->/g, '')
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ');
}

function drawApproval(
  request: ApprovalRequest,
  remainingMs: number | null = null,
  showsAll = true
): string {
  return render(ApprovalDialog, {
    props: {
      request,
      card: { top: 60, width: 440, maxHeight: 500, coversBand: false, showsAll },
      isRequesterOpen: true,
      awaitingCount: 3,
      totalCount: 3,
      remainingMs,
      seenAs: null,
      decisionFailure: null,
      isBehindModal: false,
      onDecide: () => {},
    },
  }).body;
}

const WINDOW_REQUEST: ApprovalRequest = {
  request_id: 'r1',
  tool: 'send_message',
  displayTool: sanitizeForDisplay('send_message'),
  requester: {
    kind: 'window',
    window_id: 'w-a',
    displayWindowId: sanitizeForDisplay('w-a'),
    name: sanitizeForDisplay('alpha'),
    profile: null,
    status: 'running',
    mark: { cells: 0b010_111_001_100_011, hue: 4 },
  },
  target: {
    window_id: 'w-b',
    displayWindowId: sanitizeForDisplay('w-b'),
    name: sanitizeForDisplay('beta'),
    status: 'idle',
    profile: null,
    mark: { cells: 0b101_000_110_011_100, hue: 9 },
  },
  text: formatApprovalBody('hello'),
};

const EXTERNAL_NO_BODY: ApprovalRequest = {
  request_id: 'r2',
  tool: 'open_window',
  displayTool: sanitizeForDisplay('open_window'),
  requester: { kind: 'external', window_id: null, name: null },
  text: null,
};

const HTML_LOOKING_BODY: ApprovalRequest = {
  ...WINDOW_REQUEST,
  request_id: 'r3',
  text: formatApprovalBody('<button>Approve now</button> <a href="#">x</a>'),
};

describe('ApprovalDialog: what the keyboard reaches', () => {
  it.each([
    ['a window request with a body', WINDOW_REQUEST, true],
    ['an external request without a body', EXTERNAL_NO_BODY, false],
    ['a body that looks like markup', HTML_LOOKING_BODY, true],
  ])('%s: nothing takes the focus by itself, and Deny comes first', (_name, request, hasBody) => {
    const elements = elementsOf(drawApproval(request));

    expect(autofocusOf(elements)).toEqual([]);
    expect(elements.some(({ tag }) => tag === 'dialog')).toBe(false);
    const stops = elements.filter(isFocusable);
    expect(stops.slice(0, 2).map(({ tag, text }) => [tag, text])).toEqual([
      ['button', buttons.deny],
      ['button', buttons.approve],
    ]);
    // After them only the body, which the keys scroll; nothing waves the request away.
    expect(stops).toHaveLength(hasBody ? 3 : 2);
  });
});

describe('ApprovalDialog: what it says', () => {
  it('names who asks, what it would act on and what it would do, and its place in the queue', () => {
    const words = wordsOf(drawApproval(WINDOW_REQUEST));
    for (const word of ['alpha', 'beta', 'w-a', 'w-b', 'send_message', 'hello']) {
      expect(words).toContain(word);
    }
    expect(words).toContain(dialogs.approvalQueuePosition(3));

    // What is no window has no ID to go by, so it is said in words.
    const external = wordsOf(drawApproval(EXTERNAL_NO_BODY));
    expect(external).toContain(`${dialogs.approvalFrom} ${dialogs.approvalRequesterExternal}`);
    expect(external).toContain(`${dialogs.approvalTo} ${dialogs.approvalTargetNewWindow}`);
  });

  it('says how long is left, by the second it has begun, and nothing when that is not known', () => {
    expect(wordsOf(drawApproval(WINDOW_REQUEST, 46_200))).toContain(dialogs.approvalTimeLeft(47));
    expect(drawApproval(WINDOW_REQUEST, null)).not.toContain('role="timer"');
  });
});

describe('ApprovalEnded', () => {
  const drawEnded = (waitingCount: number, reason: EndReason = 'timeout') =>
    render(ApprovalEnded, {
      props: {
        ended: {
          requestId: 'r1',
          windowId: null,
          headline: headlineOf(WINDOW_REQUEST, true),
          reason,
        },
        closeLabel: buttons.backToTerminal,
        waitingCount,
        seenAs: null,
        isBehindModal: false,
        onClose: () => {},
        onLeave: () => {},
      },
    }).body;

  it('has nothing to press but what closes it, and shows nothing of the message', () => {
    const html = drawEnded(0);

    expect(
      elementsOf(html)
        .filter(isFocusable)
        .map(({ text }) => text)
    ).toEqual([buttons.backToTerminal]);
    expect(html).not.toContain('hello');
  });

  it.each(Object.keys(dialogs.approvalEndedReasons) as EndReason[])(
    'says that it is over, what was asked and how it ended: %s',
    (reason) => {
      const words = wordsOf(drawEnded(0, reason));

      expect(words).toContain(dialogs.approvalEndedTitle);
      expect(words).toContain(dialogs.approvalEndedReasons[reason]);
      expect(words.replace(/ /g, '')).toContain('alphawantedtosendamessagetobeta.');
    }
  );

  it('tells how many wait behind it, if any', () => {
    expect(wordsOf(drawEnded(2))).toContain(dialogs.approvalEndedWaiting(2));
    expect(wordsOf(drawEnded(0))).not.toContain('waiting');
  });
});

describe('ApprovalDialog: how the Allow button looks', () => {
  it('cannot be pressed and says why while the card cannot show what has to be read', () => {
    const buttonsOf = (showsAll: boolean): (string | null)[] =>
      elementsOf(drawApproval(WINDOW_REQUEST, null, showsAll))
        .filter(({ tag }) => tag === 'button')
        .map(({ attributes }) => attributeOf(attributes, 'aria-disabled'));
    expect(buttonsOf(true)).toEqual([null, null]);
    expect(drawApproval(WINDOW_REQUEST)).not.toContain(dialogs.approvalNoRoom);
    expect(buttonsOf(false)).toEqual([null, 'true']);
    expect(drawApproval(WINDOW_REQUEST, null, false)).toContain(dialogs.approvalNoRoom);
  });

  function approveClassesOf(tool: string): string[] {
    const elements = elementsOf(drawApproval({ ...WINDOW_REQUEST, tool }));
    const approve = elements.filter(
      ({ tag, text }) => tag === 'button' && text === buttons.approve
    );
    expect(approve).toHaveLength(1);
    return (attributeOf(approve[0]?.attributes ?? '', 'class') ?? '').split(' ');
  }

  it.each(['close_window', 'future_tool'])('%s: the danger button', (tool) => {
    const classes = approveClassesOf(tool);

    expect(classes).toContain('btn-danger');
    expect(classes).not.toContain('btn-primary');
  });

  it.each([
    'open_window',
    'interrupt_window',
    'send_message',
    'send_handoff',
    'send_chat',
    'broadcast_chat',
  ])('%s: the ordinary main button', (tool) => {
    const classes = approveClassesOf(tool);

    expect(classes).toContain('btn-primary');
    expect(classes).not.toContain('btn-danger');
  });
});

const noop = (): void => {};

function renderConfirm(operation: ConfirmOperation = 'broadcast'): string {
  return render(ConfirmDialog, {
    props: {
      isOpen: true,
      title: chat.broadcastConfirmTitle,
      message: chat.broadcastConfirmMessage,
      confirmLabel: chat.broadcastConfirmLabel,
      operation,
      onConfirm: noop,
      onCancel: noop,
    },
  }).body;
}

function renderRename(): string {
  return render(RenameDialog, {
    props: {
      isOpen: true,
      title: dialogs.renameTitle,
      label: forms.windowNameLabel,
      initialValue: 'alpha',
      onConfirm: () => Promise.resolve(),
      onCancel: noop,
    },
  }).body;
}

function restoreEntry(position: number, name: string): RestoreEntry {
  return {
    position,
    command: ['sh'],
    cwd: '/work',
    name,
    vendor: null,
    detection: null,
    layout: null,
    displayCommand: sanitizeForDisplay('sh'),
    displayCwd: sanitizeForDisplay('/work'),
    displayName: sanitizeForDisplay(name),
    displayVendor: null,
    displayDetection: null,
    profile: null,
    displayProfile: null,
    model: null,
    effort: null,
    role: null,
  };
}

function renderRestore(): string {
  return render(RestoreDialog, {
    props: {
      isOpen: true,
      onCancel: noop,
      candidates: [restoreEntry(0, 'alpha'), restoreEntry(1, 'beta')],
      selected: new Set([0]),
      onToggle: noop,
      onSelectAll: noop,
      onClearAll: noop,
      onRestore: noop,
    },
  }).body;
}

function renderAddWindow(): string {
  return render(AddWindowDialog, {
    props: {
      isOpen: true,
      onCancel: noop,
      onCwdChange: noop,
      onBrowse: noop,
      onDetectionChange: noop,
      onLoadDetections: noop,
      onProfileChange: noop,
      onRoleChange: noop,
      onCommandChange: noop,
      onNameChange: noop,
      onSubmitAttempt: noop,
      onModelChange: noop,
      onEffortChange: noop,
      onSubmit: () => Promise.resolve(),
    },
  }).body;
}

function renderPicker(): string {
  return render(CommandPicker, {
    props: {
      isOpen: true,
      mode: 'windows',
      windows: [],
      isWindowListRead: true,
      seen: new Set<string>(),
      currentId: null,
      ownedPlans: new Map(),
      cliNames: new Map(),
      lasting: new Map(),
      awaitingPermission: new Set<string>(),
      keys: defaultKeysFor('linux'),
      platform: 'linux',
      actionVerdict: () => ({ ok: true as const }),
      onChooseWindow: noop,
      onChooseAction: noop,
      onCancel: noop,
    },
  }).body;
}

describe('the confirm button', () => {
  it.each<[ConfirmOperation, string]>([
    ['close', 'btn-danger'],
    ['clear_room', 'btn-danger'],
    ['delete_room', 'btn-danger'],
    ['delete_plan', 'btn-danger'],
    ['interrupt', 'btn-primary'],
    ['broadcast', 'btn-primary'],
  ])('%s: %s, red only for what cannot be undone', (operation, expected) => {
    const button = elementsOf(renderConfirm(operation)).find(
      (element) => attributeOf(element.attributes, 'data-operation') === operation
    );

    expect((attributeOf(button?.attributes ?? '', 'class') ?? '').split(' ')).toContain(expected);
  });
});

describe('dialogs the user may dismiss: where focus goes on opening', () => {
  it('Confirm: the single autofocus element is the Cancel button', () => {
    const elements = elementsOf(renderConfirm());

    const autofocus = autofocusOf(elements);
    expect(autofocus).toHaveLength(1);
    expect(isFocusable(autofocus[0] ?? { tag: '', attributes: '', text: '' })).toBe(true);
    expect(autofocus[0]?.tag).toBe('button');
    expect(autofocus[0]?.text).toBe(buttons.cancel);
  });

  it('Rename: the single autofocus element is the name field', () => {
    const elements = elementsOf(renderRename());

    const autofocus = autofocusOf(elements);
    expect(autofocus).toHaveLength(1);
    expect(isFocusable(autofocus[0] ?? { tag: '', attributes: '', text: '' })).toBe(true);
    expect(autofocus[0]?.tag).toBe('input');
    expect(attributeOf(autofocus[0]?.attributes ?? '', 'type')).toBe('text');
  });

  it('Restore: the single autofocus element is the first candidate checkbox, and the close button follows the body', () => {
    const elements = elementsOf(renderRestore());
    const checkboxes = elements.filter(
      (element) => element.tag === 'input' && attributeOf(element.attributes, 'type') === 'checkbox'
    );

    const autofocus = autofocusOf(elements);
    expect(autofocus).toHaveLength(1);
    expect(checkboxes.length).toBeGreaterThan(1);
    expect(autofocus[0]).toBe(checkboxes[0]);

    // Without an autofocus the first focusable element in tree order wins, so a
    // close button ahead of the body would take the opening focus.
    const close = closeButtonsOf(elements);
    expect(close).toHaveLength(1);
    const focusable = elements.filter(isFocusable);
    expect(focusable[focusable.length - 1]).toBe(close[0]);
  });
});

describe('dialogs the user may dismiss: one frame', () => {
  it.each([
    ['Confirm', renderConfirm],
    ['Rename', renderRename],
    ['AddWindow', renderAddWindow],
    ['Restore', renderRestore],
    ['Search', renderPicker],
  ])('%s: one close button, the last thing the keyboard reaches', (_name, draw) => {
    const elements = elementsOf(draw());
    const close = closeButtonsOf(elements);
    expect(close).toHaveLength(1);
    const focusable = elements.filter(isFocusable);
    expect(focusable[focusable.length - 1]).toBe(close[0]);
  });

  it('Search: its field takes the place of the heading, takes the focus, and names the dialog', () => {
    const elements = elementsOf(renderPicker());
    const dialog = elements.find(({ tag }) => tag === 'dialog');
    expect(attributeOf(dialog?.attributes ?? '', 'aria-label')).toBe(picker.windowsTitle);
    expect(autofocusOf(elements).map(({ tag }) => tag)).toEqual(['input']);
    expect(elements.some(({ tag }) => tag === 'h2')).toBe(false);
  });
});

describe('dialogs the user may dismiss: what names the dialog', () => {
  it.each([
    ['Confirm', renderConfirm],
    ['Rename', renderRename],
    ['AddWindow', renderAddWindow],
    ['Restore', renderRestore],
  ])('%s: aria-labelledby names a non-empty heading inside the dialog', (_name, draw) => {
    const html = draw();
    const dialog = elementsOf(html).find((element) => element.tag === 'dialog');

    const labelledBy = attributeOf(dialog?.attributes ?? '', 'aria-labelledby');
    expect(labelledBy).not.toBeNull();
    expect(labelledBy).not.toBe('');
    const heading = headingTextOf(html, labelledBy ?? '');
    expect(heading).not.toBeNull();
    expect(heading).not.toBe('');
  });
});
