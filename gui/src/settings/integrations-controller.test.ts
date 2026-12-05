/**
 * Contract of the Integrations controller: what the section's busy mark, rows,
 * result sentences and failure line become for each order the daemon's
 * answers and pushes can reach the WebView in. The daemon's answers and
 * pushes are driven by hand (a fake invoke settled manually, fake
 * subscriptions fired manually), so no order depends on timing.
 */
import { get } from 'svelte/store';
import { describe, expect, it } from 'vitest';

import {
  formatCommandLine,
  formatOutputBlock,
  sanitizeForDisplay,
} from '../display/untrusted-text';
import type {
  McpRegistrationAction,
  McpRegistrationRequested,
  McpRegistrationResultPayload,
  McpRegistrationRow,
  McpRegistrationsListed,
  McpRegistrationState,
  McpRegistrationStatusInfo,
  McpRegistrationStatusPayload,
} from '../ipc/mcp-registration-boundary';
import { nextChoicesRequestId } from '../profile/model-aliases-model';
import { integrationGroups } from './integration-settings-model';
import { createIntegrationsController } from './integrations-controller';

interface Pair {
  requestId: number;
  profile: string;
  action: McpRegistrationAction;
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: unknown) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** Lets every promise continuation already queued run; no timer is involved. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 20; turn += 1) {
    await Promise.resolve();
  }
}

function row(profile: string): McpRegistrationRow {
  const command = {
    displayCommand: formatCommandLine([profile, 'mcp', 'add']),
    displayArgv: formatCommandLine([profile, 'mcp', 'add']),
  };
  return {
    profile,
    displayName: sanitizeForDisplay(profile),
    group: null,
    add: command,
    remove: command,
    tomlSet: null,
    entries: [],
  };
}

const ROWS = [row('alpha'), row('beta')];

function statusInfo(profile: string, state: McpRegistrationState): McpRegistrationStatusInfo {
  return {
    profile,
    state,
    differsIn: state === 'differs' ? ['command'] : [],
    displayDiffersIn: [],
    reason: null,
    add: null,
    remove: null,
    refusedByClaim: null,
  };
}

function resultPayload(
  pair: Pair,
  options: { state: McpRegistrationState; mark: string; replay: boolean }
): McpRegistrationResultPayload {
  return {
    requestId: pair.requestId,
    profile: pair.profile,
    action: pair.action,
    steps: [],
    error: formatOutputBlock(options.mark),
    status: statusInfo(pair.profile, options.state),
    replay: options.replay,
  };
}

const LIVE = (state: McpRegistrationState = 'registered') => ({
  state,
  mark: 'live',
  replay: false,
});
const COPY = { state: 'unknown' as McpRegistrationState, mark: 'copy', replay: true };

async function open(options: { shown?: boolean; initialRequestId?: number } = {}) {
  let shown = options.shown ?? true;
  const lists: { requestId: number; reply: Deferred<McpRegistrationsListed> }[] = [];
  const runs: {
    profile: string;
    action: McpRegistrationAction;
    requestId: number;
    reply: Deferred<McpRegistrationRequested>;
  }[] = [];
  let onStatus: ((payload: McpRegistrationStatusPayload) => void) | null = null;
  let onResult: ((payload: McpRegistrationResultPayload) => void) | null = null;
  let onReset: (() => void) | null = null;

  const controller = createIntegrationsController({
    invokeList: (requestId) => {
      const reply = deferred<McpRegistrationsListed>();
      lists.push({ requestId, reply });
      return reply.promise;
    },
    invokeRun: (profile, action, requestId) => {
      const reply = deferred<McpRegistrationRequested>();
      runs.push({ profile, action, requestId, reply });
      return reply.promise;
    },
    listenStatus: (handler) => {
      onStatus = handler;
      return Promise.resolve(() => undefined);
    },
    listenResult: (handler) => {
      onResult = handler;
      return Promise.resolve(() => undefined);
    },
    listenReset: (handler) => {
      onReset = handler;
      return Promise.resolve(() => undefined);
    },
    isShown: () => shown,
    initialRequestId: () => options.initialRequestId ?? 1000,
  });
  await settle();

  function listHandle(index: number) {
    const call = lists[index];
    if (call === undefined) {
      throw new Error('the list was not invoked');
    }
    return {
      requestId: call.requestId,
      async answer(running: Pair | null = null): Promise<void> {
        call.reply.resolve({ requestId: call.requestId, bridge: null, rows: ROWS, running });
        await settle();
      },
      async fail(error: unknown): Promise<void> {
        call.reply.reject(error);
        await settle();
      },
    };
  }

  const h = {
    lists,
    runs,
    state: () => get(controller.state),
    setShown(value: boolean): void {
      shown = value;
    },
    async list() {
      void controller.readList();
      await settle();
      return listHandle(lists.length - 1);
    },
    lastList: () => listHandle(lists.length - 1),
    async press(profile: string, action: McpRegistrationAction) {
      const before = runs.length;
      void controller.run(profile, action);
      await settle();
      const call = runs[before];
      if (call === undefined) {
        throw new Error('the run was not invoked');
      }
      const key: Pair = { requestId: call.requestId, profile, action };
      return {
        key,
        async accept(): Promise<void> {
          call.reply.resolve({ requestId: call.requestId, profile, action });
          await settle();
        },
        async fail(error: unknown): Promise<void> {
          call.reply.reject(error);
          await settle();
        },
      };
    },
    status(requestId: number, profile: string, state: McpRegistrationState): void {
      if (onStatus === null) {
        throw new Error('the status push was not subscribed');
      }
      onStatus({ requestId, status: statusInfo(profile, state) });
    },
    result(pair: Pair, options: { state: McpRegistrationState; mark: string; replay: boolean }) {
      if (onResult === null) {
        throw new Error('the result push was not subscribed');
      }
      onResult(resultPayload(pair, options));
    },
    async reset(): Promise<void> {
      if (onReset === null) {
        throw new Error('the reset was not subscribed');
      }
      onReset();
      await settle();
    },
    statusOf: (profile: string) => get(controller.state).statuses.get(profile)?.state,
    markOf: (profile: string) => get(controller.state).results.get(profile)?.error,
    /** The profiles whose row offers a button that can be pressed right now. */
    enabledProfiles(): string[] {
      const { listed, statuses, busy } = get(controller.state);
      if (listed === null) {
        return [];
      }
      return integrationGroups(listed, statuses, busy?.profile ?? null)
        .flatMap((group) => group.rows)
        .filter(
          (view) =>
            (view.primaryAction !== null && !view.isPrimaryDisabled) ||
            (view.canRemove && !view.isRemoveDisabled)
        )
        .map((view) => view.profile);
    },
    controller,
  };
  return h;
}

/** A controller that has read a first listing whose rows carry a status. */
async function withRows(options: { initialRequestId?: number } = {}) {
  const h = await open(options);
  const first = await h.list();
  h.status(first.requestId, 'alpha', 'not_registered');
  h.status(first.requestId, 'beta', 'registered');
  await first.answer(null);
  return h;
}

describe('a live result against a listing begun during the change (M5)', () => {
  it('keeps the result over an older status push of the same listing and leaves other rows to their own status', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.accept();
    const second = await h.list();

    h.result(press.key, LIVE());
    h.status(second.requestId, 'alpha', 'not_registered');
    h.status(second.requestId, 'beta', 'differs');
    await second.answer(null);

    expect(h.statusOf('alpha')).toBe('registered');
    expect(h.statusOf('beta')).toBe('differs');
    expect(h.state().busy).toBeNull();
  });

  it('shows the result when the status push came first', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.accept();
    const second = await h.list();

    h.status(second.requestId, 'alpha', 'not_registered');
    h.result(press.key, LIVE());

    expect(h.statusOf('alpha')).toBe('registered');
  });

  it('takes the next listing’s status for the same row and drops a push of the one it replaced', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.accept();
    const second = await h.list();
    h.result(press.key, LIVE());

    const third = await h.list();
    expect(h.state().statuses.size).toBe(0);
    h.status(second.requestId, 'alpha', 'differs');
    expect(h.statusOf('alpha')).toBeUndefined();
    h.status(third.requestId, 'alpha', 'not_registered');

    expect(h.statusOf('alpha')).toBe('not_registered');
  });
});

describe('the busy mark follows what the daemon reports', () => {
  it('takes a running change from a listing answer, blocks every row, and lets the same pair’s live result settle it (R, G)', async () => {
    const h = await open();
    const list = await h.list();
    const running: Pair = { requestId: 5000, profile: 'alpha', action: 'update' };
    h.status(list.requestId, 'alpha', 'registered');
    h.status(list.requestId, 'beta', 'registered');
    await list.answer(running);

    expect(h.state().busy).toEqual(running);
    expect(h.enabledProfiles()).toEqual([]);

    h.result(running, LIVE());

    expect(h.state().busy).toBeNull();
    expect(h.statusOf('alpha')).toBe('registered');
    expect(h.markOf('alpha')).toBe('live');
    expect(h.enabledProfiles()).toEqual(['alpha', 'beta']);
  });

  it.each(['reset', 'read'] as const)(
    'drops the busy mark when a listing begun after Requested answers with no running change (%s)',
    async (via) => {
      const h = await withRows();
      const press = await h.press('alpha', 'register');
      await press.accept();
      expect(h.state().busy).toEqual(press.key);
      const before = h.lists.length;

      let list;
      if (via === 'reset') {
        await h.reset();
        expect(h.lists.length).toBe(before + 1);
        list = h.lastList();
      } else {
        list = await h.list();
      }
      await list.answer(null);

      expect(h.state().busy).toBeNull();
    }
  );

  it('keeps the mark of a change pressed after the listing began when that listing answers with none', async () => {
    const h = await withRows();
    const list = await h.list();
    const press = await h.press('alpha', 'register');
    await press.accept();

    await list.answer(null);

    expect(h.state().busy).toEqual(press.key);
  });

  it('keeps the mark of a change whose request is still unanswered when a listing begins and answers with none', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    const list = await h.list();

    await list.answer(null);
    expect(h.state().busy).toEqual(press.key);

    await press.accept();
    h.result(press.key, LIVE());

    expect(h.state().busy).toBeNull();
    expect(h.statusOf('alpha')).toBe('registered');
    expect(h.markOf('alpha')).toBe('live');
  });

  it('starts its request ids from the initial value, shared by listings and changes, so another GUI’s pair is not mistaken for its own', async () => {
    const start = 4000;
    const h = await open({ initialRequestId: start });
    const list = await h.list();
    expect(list.requestId).toBe(nextChoicesRequestId(start));
    await list.answer(null);

    const press = await h.press('alpha', 'register');
    expect(press.key.requestId).toBe(nextChoicesRequestId(list.requestId));

    h.result({ requestId: 7, profile: 'alpha', action: 'register' }, COPY);

    expect(h.state().busy).toEqual(press.key);
    expect(h.markOf('alpha')).toBeUndefined();
  });

  it('reads the listing again on a reset only while the Integrations section is shown', async () => {
    const h = await withRows();
    const before = h.lists.length;

    await h.reset();
    expect(h.lists.length).toBe(before + 1);

    h.setShown(false);
    await h.reset();
    void h.controller.readList();
    await settle();
    expect(h.lists.length).toBe(before + 1);
  });
});

describe('a copy of the last result', () => {
  it.each([
    ['reset, copy, listing answer', ['reset', 'copy']],
    ['copy, reset, listing answer', ['copy', 'reset']],
    ['reset, listing answer, copy', ['reset', 'answer', 'copy']],
  ] as const)(
    'never opens a moment a row can be pressed and ends in the same state (%s)',
    async (_name, order) => {
      const h = await withRows();
      const press = await h.press('alpha', 'register');
      await press.accept();
      let answered = false;
      let list: ReturnType<typeof h.lastList> | null = null;

      for (const step of order) {
        if (step === 'reset') {
          await h.reset();
          list = h.lastList();
        } else if (step === 'copy') {
          h.result(press.key, COPY);
        } else if (list !== null) {
          h.status(list.requestId, 'alpha', 'differs');
          await list.answer(null);
          answered = true;
        }
        if (!answered) {
          expect(h.state().busy).toEqual(press.key);
          expect(h.enabledProfiles()).toEqual([]);
          expect(h.statusOf('alpha')).not.toBe('unknown');
        }
      }
      if (list === null) {
        throw new Error('no listing was started');
      }
      if (!answered) {
        h.status(list.requestId, 'alpha', 'differs');
        await list.answer(null);
      }

      expect(h.state().busy).toBeNull();
      expect(h.statusOf('alpha')).toBe('differs');
      expect(h.markOf('alpha')).toBe('copy');
      expect(h.enabledProfiles()).toEqual(['alpha']);
    }
  );

  it('puts its sentence on a busy mark taken from a listing and leaves the mark and the row as they were', async () => {
    const h = await open();
    const list = await h.list();
    const running: Pair = { requestId: 5000, profile: 'alpha', action: 'update' };
    h.status(list.requestId, 'alpha', 'not_registered');
    await list.answer(running);

    h.result(running, COPY);

    expect(h.markOf('alpha')).toBe('copy');
    expect(h.state().busy).toEqual(running);
    expect(h.statusOf('alpha')).toBe('not_registered');
  });

  it('is dropped, with any live result, by a controller that holds no pair of that change (G2)', async () => {
    const h = await withRows();
    const stranger: Pair = { requestId: 9000, profile: 'alpha', action: 'register' };
    const before = h.state();

    h.result(stranger, COPY);
    h.result(stranger, LIVE());

    expect(h.state()).toEqual(before);
  });
});

describe('a result whose pair is neither the busy pair nor the last pressed', () => {
  it('is dropped, copy or live, whichever part of the pair differs', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.accept();
    const before = h.state();
    const other: Pair[] = [
      { ...press.key, requestId: press.key.requestId + 50 },
      { ...press.key, profile: 'beta' },
      { ...press.key, action: 'remove' },
    ];

    for (const pair of other) {
      h.result(pair, LIVE());
      h.result(pair, COPY);
      expect(h.state()).toEqual(before);
    }
  });

  it('is applied when it is the last pressed pair though the busy mark is already gone', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.accept();
    await h.reset();
    await h.lastList().answer(null);
    expect(h.state().busy).toBeNull();

    h.result(press.key, LIVE());

    expect(h.statusOf('alpha')).toBe('registered');
    expect(h.markOf('alpha')).toBe('live');
    expect(h.state().busy).toBeNull();
  });
});

describe('the failure line', () => {
  const refused = new Error('the request was refused');
  const unread = new Error('the list was not read');

  it('stays through a read of the list while it names a pair, and goes with the live result of that pair (16)', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.fail(refused);
    expect(h.state().busy).toBeNull();
    expect(h.state().failure).toEqual({ error: refused, key: press.key });

    await h.reset();
    const list = h.lastList();
    expect(h.state().failure?.key).toEqual(press.key);

    await list.answer({ ...press.key });
    expect(h.state().busy).toEqual(press.key);
    expect(h.state().failure?.key).toEqual(press.key);

    h.result(press.key, LIVE());

    expect(h.state().busy).toBeNull();
    expect(h.state().failure).toBeNull();
    expect(h.markOf('alpha')).toBe('live');
  });

  it('stays through a read of the list, and goes with the copy of that pair, which leaves no busy mark (17)', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.fail(refused);

    await h.reset();
    const list = h.lastList();
    h.status(list.requestId, 'alpha', 'differs');
    await list.answer(null);
    expect(h.state().failure?.key).toEqual(press.key);
    expect(h.state().busy).toBeNull();

    h.result(press.key, COPY);

    expect(h.markOf('alpha')).toBe('copy');
    expect(h.state().failure).toBeNull();
    expect(h.state().busy).toBeNull();
    expect(h.statusOf('alpha')).toBe('differs');
  });

  it('goes at the next press, whether it names a pair or came from reading the list (19)', async () => {
    const h = await withRows();
    const first = await h.press('alpha', 'register');
    await first.fail(refused);
    expect(h.state().failure?.key).toEqual(first.key);

    const second = await h.press('beta', 'remove');
    expect(h.state().failure).toBeNull();
    await second.accept();
    h.result(second.key, LIVE('not_registered'));

    const list = await h.list();
    await list.fail(unread);
    expect(h.state().failure).toEqual({ error: unread, key: null });

    await h.press('alpha', 'register');
    expect(h.state().failure).toBeNull();
  });

  it('that came from reading the list goes when the list is read again (20)', async () => {
    const h = await withRows();
    const list = await h.list();
    await list.fail(unread);
    expect(h.state().failure).toEqual({ error: unread, key: null });

    const again = await h.list();
    expect(h.state().failure).toBeNull();
    await again.answer(null);

    expect(h.state().failure).toBeNull();
  });

  it('is replaced by a failure to read the list, which then stands for the state', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.fail(refused);

    const list = await h.list();
    expect(h.state().failure?.key).toEqual(press.key);
    await list.fail(unread);

    expect(h.state().failure).toEqual({ error: unread, key: null });
  });
});

describe('the page closing', () => {
  it('drops the result sentences and the failure line and keeps the rows', async () => {
    const h = await withRows();
    const press = await h.press('alpha', 'register');
    await press.accept();
    h.result(press.key, LIVE());
    const second = await h.press('beta', 'remove');
    await second.fail(new Error('refused'));
    expect(h.markOf('alpha')).toBe('live');
    expect(h.state().failure).not.toBeNull();

    h.controller.pageClosed();

    expect(h.state().results.size).toBe(0);
    expect(h.state().failure).toBeNull();
    expect(h.state().listed).not.toBeNull();
    expect(h.statusOf('alpha')).toBe('registered');
  });
});
