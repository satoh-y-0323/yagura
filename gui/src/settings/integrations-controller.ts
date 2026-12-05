/**
 * The Integrations section's state: the listed rows, each row's status, the
 * busy mark of the change in flight, the result sentences and the failure line.
 *
 * The busy mark and the rows are decided from what the daemon reports (a
 * listing's `running` and a result push), never from a count of events that
 * must arrive in some order. The daemon's answers and pushes can reach the
 * WebView in any order, so each rule below names the one pair or listing it
 * accepts.
 */
import { writable, type Readable } from 'svelte/store';

import type {
  McpRegistrationAction,
  McpRegistrationRequested,
  McpRegistrationResultPayload,
  McpRegistrationsListed,
  McpRegistrationStatusInfo,
  McpRegistrationStatusPayload,
} from '../ipc/mcp-registration-boundary';
import { nextChoicesRequestId } from '../profile/model-aliases-model';

/** The pair that names one change: what a result push carries back. */
export interface IntegrationRunKey {
  requestId: number;
  profile: string;
  action: McpRegistrationAction;
}

/** A failure to show; `key` is set when it is the refusal of that change, `null` when a listing failed. */
export interface IntegrationsFailure {
  error: unknown;
  key: IntegrationRunKey | null;
}

export interface IntegrationsState {
  listed: McpRegistrationsListed | null;
  statuses: ReadonlyMap<string, McpRegistrationStatusInfo>;
  busy: IntegrationRunKey | null;
  results: ReadonlyMap<string, McpRegistrationResultPayload>;
  failure: IntegrationsFailure | null;
}

export interface IntegrationsDeps {
  invokeList: (requestId: number) => Promise<McpRegistrationsListed>;
  invokeRun: (
    profile: string,
    action: McpRegistrationAction,
    requestId: number
  ) => Promise<McpRegistrationRequested>;
  listenStatus: (handler: (payload: McpRegistrationStatusPayload) => void) => Promise<() => void>;
  listenResult: (handler: (payload: McpRegistrationResultPayload) => void) => Promise<() => void>;
  listenReset: (handler: () => void) => Promise<() => void>;
  /** Whether the Settings page is shown and its Integrations section is the one showing. */
  isShown: () => boolean;
  /** Where the request ids start, so another GUI's pair is not mistaken for this one's. */
  initialRequestId: () => number;
}

export interface IntegrationsController {
  state: Readable<IntegrationsState>;
  /** Reads the listing; does nothing unless the section is shown. */
  readList: () => Promise<void>;
  /** Asks for one change; does nothing while one is busy. */
  run: (profile: string, action: McpRegistrationAction) => Promise<void>;
  /** Drops the result sentences and the failure line; the rows stay. */
  pageClosed: () => void;
  /** Cancels the subscriptions. */
  dispose: () => void;
}

function samePair(a: IntegrationRunKey | null, b: IntegrationRunKey): boolean {
  return (
    a !== null && a.requestId === b.requestId && a.profile === b.profile && a.action === b.action
  );
}

export function createIntegrationsController(deps: IntegrationsDeps): IntegrationsController {
  let current: IntegrationsState = {
    listed: null,
    statuses: new Map(),
    busy: null,
    results: new Map(),
    failure: null,
  };
  const store = writable(current);
  function update(patch: Partial<IntegrationsState>): void {
    current = { ...current, ...patch };
    store.set(current);
  }

  let lastRequestId = deps.initialRequestId();
  let listRequestId: number | null = null;
  // Profiles whose status a live result set during the current listing; that
  // listing's own status push for them was computed before the change and is dropped.
  let settledByResult = new Set<string>();
  let pressCount = 0;
  let isAwaitingAccept = false;
  let lastPair: IntegrationRunKey | null = null;

  function nextRequestId(): number {
    lastRequestId = nextChoicesRequestId(lastRequestId);
    return lastRequestId;
  }

  function isOwnPair(pair: IntegrationRunKey): boolean {
    return samePair(current.busy, pair) || (lastPair !== null && samePair(lastPair, pair));
  }

  function failureWithout(pair: IntegrationRunKey): IntegrationsFailure | null {
    const { failure } = current;
    return failure !== null && failure.key !== null && samePair(failure.key, pair) ? null : failure;
  }

  async function readList(): Promise<void> {
    if (!deps.isShown()) {
      return;
    }
    const requestId = nextRequestId();
    listRequestId = requestId;
    settledByResult = new Set();
    const wasAwaiting = isAwaitingAccept;
    const pressesAtStart = pressCount;
    // A failure naming a change goes only with that change's result or the next press.
    update({
      statuses: new Map(),
      failure: current.failure?.key === null ? null : current.failure,
    });
    try {
      const listed = await deps.invokeList(requestId);
      if (listRequestId !== requestId) {
        return;
      }
      // The listing only knows of a change it was asked after; one pressed since,
      // or still unanswered when it began, is newer than what it reports.
      const takesRunning = !wasAwaiting && pressCount === pressesAtStart;
      update(takesRunning ? { listed, busy: listed.running } : { listed });
    } catch (error) {
      if (listRequestId === requestId) {
        update({ failure: { error, key: null } });
      }
    }
  }

  async function run(profile: string, action: McpRegistrationAction): Promise<void> {
    if (current.busy !== null) {
      return;
    }
    const key: IntegrationRunKey = { requestId: nextRequestId(), profile, action };
    pressCount += 1;
    isAwaitingAccept = true;
    lastPair = key;
    update({ busy: key, failure: null });
    try {
      await deps.invokeRun(profile, action, key.requestId);
      if (lastPair === key) {
        isAwaitingAccept = false;
      }
    } catch (error) {
      if (lastPair === key) {
        isAwaitingAccept = false;
      }
      if (samePair(current.busy, key)) {
        update({ busy: null, failure: { error, key } });
      }
    }
  }

  function applyStatus(payload: McpRegistrationStatusPayload): void {
    if (payload.requestId !== listRequestId || settledByResult.has(payload.status.profile)) {
      return;
    }
    update({ statuses: new Map(current.statuses).set(payload.status.profile, payload.status) });
  }

  function applyResult(payload: McpRegistrationResultPayload): void {
    const pair: IntegrationRunKey = {
      requestId: payload.requestId,
      profile: payload.profile,
      action: payload.action,
    };
    if (!isOwnPair(pair)) {
      return;
    }
    const results = new Map(current.results).set(payload.profile, payload);
    const failure = failureWithout(pair);
    if (payload.replay) {
      // A copy never settles the busy mark nor a row: only a live result does.
      update({ results, failure });
      return;
    }
    settledByResult.add(payload.profile);
    update({
      statuses: new Map(current.statuses).set(payload.profile, payload.status),
      results,
      busy: samePair(current.busy, pair) ? null : current.busy,
      failure,
    });
  }

  function pageClosed(): void {
    update({ results: new Map(), failure: null });
  }

  const unlisteners: (() => void)[] = [];
  let isDisposed = false;
  function keep(subscription: Promise<() => void>, name: string): void {
    subscription.then(
      (unlisten) => {
        if (isDisposed) {
          unlisten();
        } else {
          unlisteners.push(unlisten);
        }
      },
      (error: unknown) => {
        console.error(`${name} subscription failed:`, error);
      }
    );
  }
  keep(deps.listenStatus(applyStatus), 'mcpRegistrationStatus');
  keep(deps.listenResult(applyResult), 'mcpRegistrationResult');
  keep(
    deps.listenReset(() => {
      void readList();
    }),
    'mcpRegistrationReset'
  );

  return {
    state: { subscribe: store.subscribe },
    readList,
    run,
    pageClosed,
    dispose(): void {
      isDisposed = true;
      for (const unlisten of unlisteners.splice(0)) {
        unlisten();
      }
    },
  };
}
