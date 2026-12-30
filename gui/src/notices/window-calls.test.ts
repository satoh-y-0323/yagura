import { describe, it, expect } from 'vitest';

import type { ShownStatus } from '../shown-status';
import { emptyArrivalMemory, observeNeedsYouArrivals } from '../status-tone';
import {
  emptyWindowCallState,
  stepWindowCalls,
  windowCallSources,
  type WindowCallSource,
  type WindowCallState,
} from './window-calls';

interface StepInput {
  arrived?: readonly string[];
  windows: readonly WindowCallSource[];
  seenWindowId?: string | null;
}

/** A window as a step reads it; `needs` defaults to true for the waiting statuses. */
function win(windowId: string, status: ShownStatus, needs?: boolean): WindowCallSource {
  const waiting = ['waiting_approval', 'waiting_answer', 'waiting_input'].includes(status);
  return { windowId, status, needsYou: needs ?? waiting };
}

function run(steps: readonly StepInput[]): WindowCallState {
  let state = emptyWindowCallState();
  for (const step of steps) {
    state = stepWindowCalls(state, {
      arrived: step.arrived ?? [],
      windows: step.windows,
      seenWindowId: step.seenWindowId ?? null,
    });
  }
  return state;
}

function ids(state: WindowCallState): string[] {
  return state.calls.map((call) => call.windowId);
}

function callOf(state: WindowCallState, windowId: string) {
  const call = state.calls.find((item) => item.windowId === windowId);
  if (call === undefined) {
    throw new Error(`no call for ${windowId}`);
  }
  return call;
}

describe('a window arriving', () => {
  it('makes one call for the window that arrived and none for the rest', () => {
    const state = run([
      {
        arrived: ['a'],
        windows: [win('a', 'waiting_approval'), win('b', 'waiting_input'), win('c', 'running')],
      },
    ]);
    expect(ids(state)).toEqual(['a']);
    expect(callOf(state, 'a').status).toBe('waiting_approval');
  });

  it('is no call before anything has arrived', () => {
    const state = run([{ windows: [win('a', 'waiting_approval')] }]);
    expect(state.calls).toEqual([]);
  });

  it('keeps the call on later steps with no new arrival', () => {
    const windows = [win('a', 'waiting_approval')];
    const state = run([{ arrived: ['a'], windows }, { windows }, { windows }]);
    expect(ids(state)).toEqual(['a']);
  });

  it('keeps a call through an unknown observation, as the arrival rule passes unknown over', () => {
    let memory = emptyArrivalMemory();
    let state = emptyWindowCallState();
    const states: WindowCallState[] = [];
    for (const status of ['waiting_approval', 'unknown', 'waiting_approval'] as const) {
      const entry = {
        windowId: 'w',
        detected: status === 'unknown' ? { status, reason: null } : { status },
        statusBoot: null,
      };
      const observed = observeNeedsYouArrivals(memory, [entry]);
      memory = observed.memory;
      state = stepWindowCalls(state, {
        arrived: observed.arrived,
        windows: windowCallSources([entry]),
        seenWindowId: null,
      });
      states.push(state);
    }
    const [first, ...rest] = states;
    expect(first === undefined ? [] : ids(first)).toEqual(['w']);
    expect(rest).toEqual([first, first]);
  });

  it('makes no call for a window that arrived but does not need the user', () => {
    const state = run([{ arrived: ['a'], windows: [win('a', 'waiting_input', false)] }]);
    expect(state.calls).toEqual([]);
  });

  it('makes no call for a window that is not in the list', () => {
    const state = run([{ arrived: ['ghost'], windows: [win('a', 'running')] }]);
    expect(state.calls).toEqual([]);
  });
});

describe('what a wait is for, told after it began', () => {
  it('is what the call says, as the same call and not read out again', () => {
    const detected = { status: 'waiting_approval' } as const;
    const permission = { windowId: 'a', detected };
    const question = {
      ...permission,
      statusDetail: { seq: 1, kind: 'none', wants_answer: true },
    } as const;
    let state = run([{ arrived: ['a'], windows: windowCallSources([permission]) }]);
    const first = callOf(state, 'a');
    for (const [entry, status] of [
      [question, 'waiting_answer'],
      [permission, 'waiting_approval'],
    ] as const) {
      const windows = windowCallSources([entry]);
      state = stepWindowCalls(state, { arrived: [], windows, seenWindowId: null });
      expect(callOf(state, 'a')).toEqual({ ...first, status });
    }
  });
});

describe('the same window arriving again', () => {
  it('stays one call and takes the new status', () => {
    const state = run([
      { arrived: ['a'], windows: [win('a', 'waiting_input')] },
      { arrived: ['a'], windows: [win('a', 'waiting_approval')] },
    ]);
    expect(ids(state)).toEqual(['a']);
    expect(callOf(state, 'a').status).toBe('waiting_approval');
  });

  it('marks the sentence as changed only when the status changed', () => {
    const input = [win('a', 'waiting_input')];
    const approval = [win('a', 'waiting_approval')];
    const base = run([{ arrived: ['a'], windows: input }]);
    const same = run([
      { arrived: ['a'], windows: input },
      { arrived: ['a'], windows: input },
    ]);
    const changed = run([
      { arrived: ['a'], windows: input },
      { arrived: ['a'], windows: approval },
    ]);
    expect(callOf(same, 'a').sentenceRev).toBe(callOf(base, 'a').sentenceRev);
    expect(callOf(changed, 'a').sentenceRev).not.toBe(callOf(base, 'a').sentenceRev);
  });
});

describe('the window being looked at', () => {
  it('gets no call when it arrives', () => {
    const state = run([
      {
        arrived: ['a', 'b'],
        windows: [win('a', 'waiting_approval'), win('b', 'waiting_approval')],
        seenWindowId: 'a',
      },
    ]);
    expect(ids(state)).toEqual(['b']);
  });

  it('loses its call once it becomes the window being looked at', () => {
    const windows = [win('a', 'waiting_approval'), win('b', 'waiting_input')];
    // `a` is unknown when it becomes the window being looked at: the call kept through unknown still goes.
    const unknownA = [win('a', 'unknown'), win('b', 'waiting_input')];
    const state = run([
      { arrived: ['a', 'b'], windows },
      { windows: unknownA },
      { windows: unknownA, seenWindowId: 'a' },
    ]);
    expect(ids(state)).toEqual(['b']);
  });

  it('leaves the other windows alone while one is looked at', () => {
    const windows = [win('a', 'waiting_approval'), win('b', 'waiting_approval')];
    const state = run([
      { arrived: ['a'], windows },
      { arrived: ['b'], windows, seenWindowId: 'c' },
    ]);
    expect(ids(state)).toEqual(['a', 'b']);
  });
});

describe('a window leaving the needs-you set', () => {
  it('loses its call when it no longer needs the user', () => {
    const state = run([
      { arrived: ['a', 'b'], windows: [win('a', 'waiting_input'), win('b', 'waiting_input')] },
      { windows: [win('a', 'unknown'), win('b', 'waiting_input')] },
      { windows: [win('a', 'running'), win('b', 'waiting_input')] },
    ]);
    expect(ids(state)).toEqual(['b']);
  });

  it('loses its call when the list says it does not need the user although its status is waiting', () => {
    const state = run([
      { arrived: ['a'], windows: [win('a', 'waiting_input')] },
      { windows: [win('a', 'waiting_input', false)] },
    ]);
    expect(state.calls).toEqual([]);
  });

  it('loses its call when the window is gone from the list', () => {
    const state = run([
      {
        arrived: ['a', 'b'],
        windows: [win('a', 'waiting_approval'), win('b', 'waiting_approval')],
      },
      { windows: [win('b', 'waiting_approval')] },
    ]);
    expect(ids(state)).toEqual(['b']);
  });
});

describe('the order of the calls', () => {
  it('lists approval waits before input waits', () => {
    const windows = [
      win('i1', 'waiting_input'),
      win('a1', 'waiting_approval'),
      win('i2', 'waiting_input'),
    ];
    const state = run([{ arrived: ['i1', 'a1', 'i2'], windows }]);
    expect(ids(state)).toEqual(['a1', 'i1', 'i2']);
  });

  it('lists each kind in the order the windows came in, across steps', () => {
    const windows = [
      win('a1', 'waiting_approval'),
      win('i1', 'waiting_input'),
      win('a2', 'waiting_approval'),
      win('i2', 'waiting_input'),
    ];
    const state = run([
      { arrived: ['i1'], windows },
      { arrived: ['a2'], windows },
      { arrived: ['i2', 'a1'], windows },
    ]);
    expect(ids(state)).toEqual(['a2', 'a1', 'i1', 'i2']);
  });

  it('keeps a call in its place when its window arrives again', () => {
    const windows = [win('a1', 'waiting_approval'), win('a2', 'waiting_approval')];
    const state = run([
      { arrived: ['a1'], windows },
      { arrived: ['a2'], windows },
      { arrived: ['a1'], windows },
    ]);
    expect(ids(state)).toEqual(['a1', 'a2']);
  });
});

describe('the state it is given', () => {
  it('is not changed by a step', () => {
    const windows = [win('a', 'waiting_approval')];
    const start = stepWindowCalls(emptyWindowCallState(), {
      arrived: ['a'],
      windows,
      seenWindowId: null,
    });
    const snapshot = JSON.stringify(start);
    stepWindowCalls(start, { arrived: ['a'], windows, seenWindowId: 'a' });
    expect(JSON.stringify(start)).toBe(snapshot);
  });
});
