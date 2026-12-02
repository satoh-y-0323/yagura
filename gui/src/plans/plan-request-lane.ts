/**
 * One lane of requests per key (a plan id): requests on a key run one at a
 * time in call order, so an older answer is never applied over a newer one,
 * and a read not yet started takes in the reads that follow it. No IPC, no DOM.
 */

/** How a request settled, as its `apply` receives it. */
export type RequestSettled<T> = { ok: true; value: T } | { ok: false; error: unknown };

/**
 * The per-key request lanes {@link createRequestLanes} returns.
 *
 * Each request starts once every earlier request on its key settled and its
 * applies ran; then its `apply` runs synchronously with how it settled. An
 * `apply` must not wait on its lane: a request it queues on the key runs only
 * after it returns. The returned promise resolves once `apply` ran. It never
 * rejects: a rejected request reaches `apply` as `{ ok: false }`, and a
 * throwing `apply` is reported with `console.error` and stops neither the
 * other applies nor the lane.
 */
export interface RequestLanes<T> {
  /**
   * Queues the lanes' read of `key`. Queued right behind a read of `key` that
   * has not started yet, it joins that read: `apply` receives its answer.
   */
  read: (key: string, apply: (settled: RequestSettled<T>) => void) => Promise<void>;
  /** Queues `start` on `key`. A write never joins nor is joined. */
  write: <U>(
    key: string,
    start: () => Promise<U>,
    apply: (settled: RequestSettled<U>) => void
  ) => Promise<void>;
}

interface Waiter<V> {
  apply: (settled: RequestSettled<V>) => void;
  done: () => void;
}

interface QueuedRead<T> {
  kind: 'read';
  waiters: Waiter<T>[];
  started: boolean;
}

interface QueuedWrite {
  kind: 'write';
  // Starts the write and runs its apply; never rejects.
  run: () => Promise<void>;
}

type Queued<T> = QueuedRead<T> | QueuedWrite;

async function settle<V>(start: () => Promise<V>): Promise<RequestSettled<V>> {
  try {
    return { ok: true, value: await start() };
  } catch (error) {
    return { ok: false, error };
  }
}

function deliver<V>(waiters: Waiter<V>[], settled: RequestSettled<V>): void {
  for (const waiter of waiters) {
    try {
      waiter.apply(settled);
    } catch (error) {
      console.error('a request lane apply failed:', error);
    }
    waiter.done();
  }
}

/**
 * Creates an empty set of request lanes whose reads all call `read`, so the
 * reads joined into one share its answer's type by construction.
 */
export function createRequestLanes<T>(read: (key: string) => Promise<T>): RequestLanes<T> {
  // A key is present only while it has a request queued or running.
  const lanes = new Map<string, Queued<T>[]>();

  function begin(key: string, lane: Queued<T>[]): void {
    const head = lane[0];
    if (head === undefined) {
      return;
    }
    let running: Promise<void>;
    if (head.kind === 'read') {
      head.started = true;
      running = settle(() => read(key)).then((settled) => deliver(head.waiters, settled));
    } else {
      running = head.run();
    }
    void running.then(() => {
      lane.shift();
      if (lane.length > 0) {
        queueMicrotask(() => begin(key, lane));
      } else {
        lanes.delete(key);
      }
    });
  }

  function enqueue(key: string, queued: Queued<T>): void {
    let lane = lanes.get(key);
    if (lane === undefined) {
      lane = [];
      lanes.set(key, lane);
    }
    lane.push(queued);
    if (lane.length === 1) {
      // Started on a later turn, so the reads issued in this one can still join it.
      const fresh = lane;
      queueMicrotask(() => begin(key, fresh));
    }
  }

  return {
    read(key, apply) {
      return new Promise<void>((done) => {
        const waiter: Waiter<T> = { apply, done };
        const lane = lanes.get(key);
        const last = lane === undefined ? undefined : lane[lane.length - 1];
        if (last !== undefined && last.kind === 'read' && !last.started) {
          last.waiters.push(waiter);
          return;
        }
        enqueue(key, { kind: 'read', waiters: [waiter], started: false });
      });
    },
    write<U>(
      key: string,
      start: () => Promise<U>,
      apply: (settled: RequestSettled<U>) => void
    ): Promise<void> {
      return new Promise<void>((done) => {
        const waiter: Waiter<U> = { apply, done };
        enqueue(key, {
          kind: 'write',
          run: () => settle(start).then((settled) => deliver([waiter], settled)),
        });
      });
    },
  };
}
