/**
 * The per-plan request lane: requests on one key run one at a time in call
 * order, a read not yet started takes in the reads that follow it, and
 * different keys never wait on each other. Each read's and write's settlement
 * is held open by hand, so the order is made by settling promises, not by time.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { createRequestLanes } from './plan-request-lane';

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
}

/** A promise whose settlement this test triggers by hand. */
function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

type Settled<T> = { ok: true; value: T } | { ok: false; error: unknown };

interface Recorder {
  log: string[];
  starts: Deferred<string>[];
  settled: Map<string, Settled<string>>;
  read: (key: string) => Promise<string>;
  start: (name: string) => () => Promise<string>;
  apply: (name: string) => (settled: Settled<string>) => void;
  gate: (index: number) => Deferred<string>;
}

/** Reads and writes that never finish on their own, and applies that record what they received. */
function recorder(): Recorder {
  const log: string[] = [];
  const starts: Deferred<string>[] = [];
  const settled = new Map<string, Settled<string>>();
  const open = (entry: string): Promise<string> => {
    log.push(entry);
    const gate = deferred<string>();
    starts.push(gate);
    return gate.promise;
  };
  return {
    log,
    starts,
    settled,
    read: (key) => open(`read ${key}`),
    start: (name) => () => open(`start ${name}`),
    apply: (name) => (result) => {
      log.push(`apply ${name}`);
      settled.set(name, result);
    },
    gate: (index) => {
      const gate = starts[index];
      if (gate === undefined) {
        throw new Error(`start has not been called ${index + 1} time(s) yet`);
      }
      return gate;
    },
  };
}

/** Lets every queued microtask (and continuation of one) run. */
async function flush(): Promise<void> {
  for (let i = 0; i < 32; i++) {
    await Promise.resolve();
  }
}

/**
 * Calls `create` while recording every Map made, so a test can see the keys
 * the lanes hold: a key is held only while a request on it is queued or running.
 */
function recordingMaps<T>(create: () => T): { value: T; maps: Map<unknown, unknown>[] } {
  const maps: Map<unknown, unknown>[] = [];
  const RealMap = Map;
  vi.stubGlobal(
    'Map',
    class extends RealMap<unknown, unknown> {
      constructor(entries?: readonly (readonly [unknown, unknown])[] | null) {
        super(entries);
        maps.push(this);
      }
    }
  );
  try {
    return { value: create(), maps };
  } finally {
    vi.unstubAllGlobals();
  }
}

/** Records, when `promise` resolves, whether `name`'s apply had run by then. */
function noteResolved(promise: Promise<void>, r: Recorder, resolved: string[], name: string): void {
  void promise.then(() => {
    resolved.push(`${name} ${r.settled.has(name) ? 'after' : 'before'} apply`);
  });
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('createRequestLanes', () => {
  it('starts the next request on a key only after the previous one settled and its apply ran, in call order', async () => {
    const r = recorder();
    const { value: lanes, maps } = recordingMaps(() => createRequestLanes(r.read));
    const resolved: string[] = [];

    noteResolved(lanes.write('plan-a', r.start('one'), r.apply('one')), r, resolved, 'one');
    noteResolved(lanes.write('plan-a', r.start('two'), r.apply('two')), r, resolved, 'two');
    await flush();
    expect(r.log).toEqual(['start one']);
    expect(resolved).toEqual([]);
    expect(maps.some((map) => map.has('plan-a'))).toBe(true);

    r.gate(0).resolve('first');
    await flush();
    expect(r.log).toEqual(['start one', 'apply one', 'start two']);
    expect(resolved).toEqual(['one after apply']);

    r.gate(1).resolve('second');
    await flush();
    expect(r.log).toEqual(['start one', 'apply one', 'start two', 'apply two']);
    expect(resolved).toEqual(['one after apply', 'two after apply']);
    expect(maps.filter((map) => map.size > 0)).toEqual([]);
    expect(r.settled.get('one')).toEqual({ ok: true, value: 'first' });
    expect(r.settled.get('two')).toEqual({ ok: true, value: 'second' });
  });

  it('folds reads issued in the same turn into one start, giving each apply the same answer in the order they joined', async () => {
    const r = recorder();
    const lanes = createRequestLanes(r.read);
    const resolved: string[] = [];

    for (const name of ['one', 'two', 'three']) {
      noteResolved(lanes.read('plan-a', r.apply(name)), r, resolved, name);
    }
    await flush();
    expect(r.starts).toHaveLength(1);
    expect(resolved).toEqual([]);

    r.gate(0).resolve('read');
    await flush();
    expect(r.log).toEqual(['read plan-a', 'apply one', 'apply two', 'apply three']);
    expect(resolved).toEqual(['one after apply', 'two after apply', 'three after apply']);
    for (const name of ['one', 'two', 'three']) {
      expect(r.settled.get(name)).toEqual({ ok: true, value: 'read' });
    }
  });

  it('does not fold a read into a read that has already started, and starts it once that read settled', async () => {
    const r = recorder();
    const lanes = createRequestLanes(r.read);

    void lanes.read('plan-a', r.apply('one'));
    await flush();
    expect(r.starts).toHaveLength(1);

    void lanes.read('plan-a', r.apply('two'));
    await flush();
    expect(r.starts).toHaveLength(1);

    r.gate(0).resolve('before');
    await flush();
    expect(r.log).toEqual(['read plan-a', 'apply one', 'read plan-a']);

    r.gate(1).resolve('after');
    await flush();
    expect(r.settled.get('one')).toEqual({ ok: true, value: 'before' });
    expect(r.settled.get('two')).toEqual({ ok: true, value: 'after' });
  });

  it('never folds a write, nor a read into a read queued before a write', async () => {
    const r = recorder();
    const lanes = createRequestLanes(r.read);

    void lanes.write('plan-a', r.start('w1'), r.apply('w1'));
    void lanes.write('plan-a', r.start('w2'), r.apply('w2'));
    void lanes.read('plan-a', r.apply('r1'));
    void lanes.write('plan-a', r.start('w3'), r.apply('w3'));
    void lanes.read('plan-a', r.apply('r2'));
    void lanes.read('plan-a', r.apply('r3'));
    await flush();

    for (let index = 0; index < 5; index++) {
      r.gate(index).resolve(`answer ${index}`);
      await flush();
    }

    expect(r.log).toEqual([
      'start w1',
      'apply w1',
      'start w2',
      'apply w2',
      'read plan-a',
      'apply r1',
      'start w3',
      'apply w3',
      'read plan-a',
      'apply r2',
      'apply r3',
    ]);
    expect(r.settled.get('r1')).toEqual({ ok: true, value: 'answer 2' });
    expect(r.settled.get('r2')).toEqual({ ok: true, value: 'answer 4' });
    expect(r.settled.get('r3')).toEqual({ ok: true, value: 'answer 4' });
  });

  it('lets different keys run without waiting on each other', async () => {
    const r = recorder();
    const lanes = createRequestLanes(r.read);

    void lanes.read('plan-a', r.apply('a'));
    void lanes.read('plan-b', r.apply('b'));
    await flush();
    expect(r.log).toEqual(['read plan-a', 'read plan-b']);

    r.gate(1).resolve('of b');
    await flush();
    expect(r.log).toEqual(['read plan-a', 'read plan-b', 'apply b']);
    expect(r.settled.get('b')).toEqual({ ok: true, value: 'of b' });
    expect(r.settled.has('a')).toBe(false);

    r.gate(0).resolve('of a');
    await flush();
    expect(r.settled.get('a')).toEqual({ ok: true, value: 'of a' });
  });

  it('hands a rejected start to apply as a failure, and a throwing apply stops neither the other applies nor the lane', async () => {
    const r = recorder();
    const lanes = createRequestLanes(r.read);
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const failure = new Error('get_plan failed');
    const thrown = new Error('apply failed');

    void lanes.write('plan-a', r.start('rejected'), r.apply('rejected'));
    void lanes.read('plan-a', () => {
      r.log.push('apply throws');
      throw thrown;
    });
    void lanes.read('plan-a', r.apply('joined'));
    void lanes.write('plan-a', r.start('next'), r.apply('next'));
    await flush();

    r.gate(0).reject(failure);
    await flush();
    expect(r.settled.get('rejected')).toEqual({ ok: false, error: failure });
    expect(r.log).toEqual(['start rejected', 'apply rejected', 'read plan-a']);

    r.gate(1).resolve('read');
    await flush();
    expect(r.log).toEqual([
      'start rejected',
      'apply rejected',
      'read plan-a',
      'apply throws',
      'apply joined',
      'start next',
    ]);
    expect(r.settled.get('joined')).toEqual({ ok: true, value: 'read' });
    expect(consoleError).toHaveBeenCalled();

    r.gate(2).resolve('written');
    await flush();
    expect(r.settled.get('next')).toEqual({ ok: true, value: 'written' });
  });
});
