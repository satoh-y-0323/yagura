import { describe, it, expect } from 'vitest';

import { formatApprovalBody, sanitizeForDisplay } from '../display/untrusted-text';
import type { ApprovalRequest, TaskReportMark, WindowStatus } from '../ipc/session-boundary';
import { dialogs, statusLabels } from '../ui-messages';
import { readPreferences, withPreference } from './notification-preferences';

async function load() {
  return await import('./desktop-notices');
}

/** Every row of both columns on, as nothing stored reads. */
function allOn() {
  return readPreferences(null);
}

/** A window as the shell lists it. */
function win(windowId: string, status: WindowStatus, taskReport?: TaskReportMark) {
  return {
    windowId,
    displayName: sanitizeForDisplay(`name of ${windowId}`),
    detected: status === 'unknown' ? { status, reason: null } : { status },
    ...(taskReport === undefined ? {} : { taskReport }),
  };
}

/** What the core is asked to show, without anything else the value carries. */
function shown(notice: { target: unknown; title: unknown; body: unknown }) {
  return { target: notice.target, title: notice.title, body: notice.body };
}

function windowNotice(
  windowId: string,
  status: 'waiting_approval' | 'waiting_answer' | 'waiting_input'
) {
  return {
    target: { kind: 'window', window_id: windowId },
    title: `name of ${windowId}`,
    body: statusLabels[status],
  };
}

describe('desktopNoticesForArrivals', () => {
  it('sends one notice per arrived window waiting for approval or input, in the order they arrived', async () => {
    const { desktopNoticesForArrivals } = await load();
    const windows = [
      win('a', 'waiting_approval'),
      win('b', 'waiting_input'),
      win('c', 'waiting_approval'),
    ];

    const notices = desktopNoticesForArrivals(['b', 'a'], windows, allOn());

    expect(notices.map(shown)).toEqual([
      windowNotice('b', 'waiting_input'),
      windowNotice('a', 'waiting_approval'),
    ]);
  });

  it.each<WindowStatus>(['running', 'idle', 'interrupted', 'exited', 'unknown'])(
    'sends nothing for an arrived window that is now %s',
    async (status) => {
      const { desktopNoticesForArrivals } = await load();
      expect(desktopNoticesForArrivals(['a'], [win('a', status)], allOn())).toEqual([]);
    }
  );

  it('sends nothing for a task window waiting for input while its report still stands', async () => {
    const { desktopNoticesForArrivals } = await load();
    const windows = [win('a', 'waiting_input', { seq: 1, state: 'standing' })];
    expect(desktopNoticesForArrivals(['a'], windows, allOn())).toEqual([]);
  });

  it('sends a notice for a task window waiting for input once its report is left with no reader', async () => {
    const { desktopNoticesForArrivals } = await load();
    const windows = [win('a', 'waiting_input', { seq: 1, state: 'no_reader' })];
    expect(desktopNoticesForArrivals(['a'], windows, allOn()).map(shown)).toEqual([
      windowNotice('a', 'waiting_input'),
    ]);
  });

  it('sends nothing for an arrived window that is no longer listed, nor for a waiting one that did not arrive', async () => {
    const { desktopNoticesForArrivals } = await load();
    const windows = [win('a', 'waiting_approval')];
    expect(desktopNoticesForArrivals(['gone'], windows, allOn())).toEqual([]);
    expect(desktopNoticesForArrivals([], windows, allOn())).toEqual([]);
  });

  it('leaves out each window call whose Desktop row is off, and keeps the other', async () => {
    const { desktopNoticesForArrivals } = await load();
    const windows = [win('a', 'waiting_approval'), win('b', 'waiting_input')];

    const approvalOff = withPreference(allOn(), 'desktop', 'needs-approval', false);
    expect(desktopNoticesForArrivals(['a', 'b'], windows, approvalOff).map(shown)).toEqual([
      windowNotice('b', 'waiting_input'),
    ]);
    const inputOff = withPreference(allOn(), 'desktop', 'needs-input', false);
    expect(desktopNoticesForArrivals(['a', 'b'], windows, inputOff).map(shown)).toEqual([
      windowNotice('a', 'waiting_approval'),
    ]);
  });

  it('words a wait for approval as one for an answer only when the CLI told so, under the same row', async () => {
    const { desktopNoticesForArrivals } = await load();
    const said = { seq: 1, kind: 'asks', text: sanitizeForDisplay('Which one?') } as const;
    const windows = [
      { ...win('a', 'waiting_approval'), statusDetail: { ...said, wants_answer: true as const } },
      { ...win('b', 'waiting_approval'), statusDetail: said },
      { ...win('c', 'waiting_input'), statusDetail: { ...said, wants_answer: true as const } },
    ];
    const arrived = ['a', 'b', 'c'];
    expect(desktopNoticesForArrivals(arrived, windows, allOn()).map(shown)).toEqual([
      windowNotice('a', 'waiting_answer'),
      windowNotice('b', 'waiting_approval'),
      windowNotice('c', 'waiting_input'),
    ]);
    const approvalOff = withPreference(allOn(), 'desktop', 'needs-approval', false);
    expect(desktopNoticesForArrivals(arrived, windows, approvalOff).map(shown)).toEqual([
      windowNotice('c', 'waiting_input'),
    ]);
  });

  it('reads only the Desktop column, not the in-app one nor the permission requests row', async () => {
    const { desktopNoticesForArrivals } = await load();
    const windows = [win('a', 'waiting_approval'), win('b', 'waiting_input')];
    let prefs = withPreference(allOn(), 'inApp', 'needs-approval', false);
    prefs = withPreference(prefs, 'inApp', 'needs-input', false);
    prefs = withPreference(prefs, 'desktop', 'permission-requests', false);

    expect(desktopNoticesForArrivals(['a', 'b'], windows, prefs).map(shown)).toEqual([
      windowNotice('a', 'waiting_approval'),
      windowNotice('b', 'waiting_input'),
    ]);
  });
});

function request(requester: ApprovalRequest['requester']): ApprovalRequest {
  return {
    request_id: 'req-1',
    tool: 'close_window',
    displayTool: sanitizeForDisplay('close_window'),
    requester,
    target: {
      window_id: 'w-target',
      displayWindowId: sanitizeForDisplay('w-target'),
      name: sanitizeForDisplay('target window'),
      status: 'running',
      profile: null,
      mark: { cells: 0b010_111_001_100_011, hue: 4 },
    },
    text: formatApprovalBody('a body that must stay out of the notice'),
  };
}

const FROM_WINDOW = request({
  kind: 'window',
  window_id: 'w-req',
  displayWindowId: sanitizeForDisplay('w-req'),
  name: sanitizeForDisplay('reviewer'),
  profile: null,
  status: 'running',
  mark: { cells: 0b101_000_110_011_100, hue: 9 },
});
const FROM_EXTERNAL = request({ kind: 'external', window_id: null, name: null });
const FROM_UNKNOWN = request({ kind: 'unknown', window_id: null, name: null });

describe('desktopNoticeForPermission', () => {
  async function noticeFor(source: ApprovalRequest) {
    const { desktopNoticeForPermission } = await load();
    const notice = desktopNoticeForPermission(source, allOn());
    if (notice === null) {
      throw new Error('no notice for a permission request with every row on');
    }
    return shown(notice);
  }

  it('titles a request from a window with its name and says what it is in a word of its own', async () => {
    const notice = await noticeFor(FROM_WINDOW);

    expect(notice.target).toEqual({ kind: 'permission', requester: 'w-req' });
    expect(notice.title).toBe('reviewer');
    expect(typeof notice.body).toBe('string');
    expect(notice.body).not.toBe('');
    expect(notice.body).not.toBe(statusLabels.waiting_approval);
    expect(notice.body).not.toBe(statusLabels.waiting_input);
  });

  it('titles a request from an external client the way the approval dialog names one', async () => {
    const fromWindow = await noticeFor(FROM_WINDOW);
    const notice = await noticeFor(FROM_EXTERNAL);

    expect(notice).toEqual({
      target: { kind: 'permission', requester: 'external' },
      title: dialogs.approvalRequesterExternal,
      body: fromWindow.body,
    });
  });

  it('titles a request whose requester kind is unknown with the word alone and no body', async () => {
    const fromWindow = await noticeFor(FROM_WINDOW);
    const notice = await noticeFor(FROM_UNKNOWN);

    expect(notice).toEqual({
      target: { kind: 'permission', requester: 'unknown' },
      title: fromWindow.body,
      body: null,
    });
  });

  it('carries nothing of the operation: no tool, target or message body', async () => {
    for (const source of [FROM_WINDOW, FROM_EXTERNAL, FROM_UNKNOWN]) {
      const text = JSON.stringify(await noticeFor(source));
      expect(text).not.toContain('close_window');
      expect(text).not.toContain('target window');
      expect(text).not.toContain('a body that must stay out');
    }
  });

  it('sends nothing for any requester when the permission requests row is off', async () => {
    const { desktopNoticeForPermission } = await load();
    const off = withPreference(allOn(), 'desktop', 'permission-requests', false);
    for (const source of [FROM_WINDOW, FROM_EXTERNAL, FROM_UNKNOWN]) {
      expect(desktopNoticeForPermission(source, off)).toBeNull();
    }
  });

  it('is not silenced by the window-call rows of the Desktop column', async () => {
    const { desktopNoticeForPermission } = await load();
    let prefs = withPreference(allOn(), 'desktop', 'needs-approval', false);
    prefs = withPreference(prefs, 'desktop', 'needs-input', false);
    expect(desktopNoticeForPermission(FROM_WINDOW, prefs)).not.toBeNull();
  });
});
