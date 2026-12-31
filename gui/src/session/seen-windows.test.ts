/** When a window that waits for input is seen, when it is not, and when it is to be seen again. */
import { describe, expect, it } from 'vitest';

import type { StatusBoot, TaskReportMark, WindowStatus } from '../ipc/session-boundary';
import { emptySeenMemory, forgetGlimpse, observeSeenWindows, type SeenInput } from './seen-windows';

const BOOT: StatusBoot = { origin: 7, seq: 1 };

/**
 * A shell with the window `a`, waiting for input, and `b`, at work, and yagura in front on neither.
 * Each step is one observation and answers which windows are seen after it.
 */
function shell() {
  const windows = new Map<string, SeenInput>();
  const state = { currentWindowId: null as string | null, isPage: false, isInFront: true };
  let memory = emptySeenMemory();
  const observe = (): string[] => {
    const { currentWindowId, isPage, isInFront } = state;
    memory = observeSeenWindows(memory, {
      windows: [...windows.values()],
      view: { currentWindowId, isPage },
      isInFront,
    });
    return [...memory.seen];
  };
  const put = (windowId: string, status: WindowStatus, facts: Partial<SeenInput> = {}): void => {
    const statusRev = (windows.get(windowId)?.statusRev ?? 0) + 1;
    const detected = status === 'unknown' ? { status, reason: null } : { status };
    windows.set(windowId, { windowId, detected, statusRev, statusBoot: BOOT, ...facts });
  };
  put('a', 'waiting_input');
  put('b', 'running');
  observe();
  return {
    goTo: (windowId: string | null) => {
      Object.assign(state, { currentWindowId: windowId, isPage: false });
      return observe();
    },
    openPage: () => {
      Object.assign(state, { currentWindowId: null, isPage: true });
      return observe();
    },
    front: (isInFront: boolean) => {
      state.isInFront = isInFront;
      return observe();
    },
    /** The window confirms `status`, one generation after its last one unless `facts` say another. */
    turns: (windowId: string, status: WindowStatus, facts?: Partial<SeenInput>) => {
      put(windowId, status, facts);
      return observe();
    },
    close: (windowId: string) => {
      windows.delete(windowId);
      return observe();
    },
    followNotice: (windowId: string) => {
      memory = forgetGlimpse(memory);
      Object.assign(state, { currentWindowId: windowId, isPage: false });
      return observe();
    },
    observe,
  };
}

describe('a window becomes seen', () => {
  it('once the user goes on to another window, and not while it is looked at', () => {
    const { goTo, observe } = shell();
    expect(goTo('a')).toEqual([]);
    expect(observe()).toEqual([]);
    expect(goTo('b')).toEqual(['a']);
  });

  it('once the user goes on to a page', () => {
    const { goTo, openPage } = shell();
    goTo('a');
    expect(openPage()).toEqual(['a']);
  });

  it('when its wait began while the user looked at it', () => {
    const { goTo, turns } = shell();
    turns('a', 'running');
    goTo('a');
    expect(turns('a', 'waiting_input')).toEqual([]);
    expect(goTo('b')).toEqual(['a']);
  });

  it('when it was still the current one as yagura came back to the front', () => {
    const { front, goTo } = shell();
    front(false);
    goTo('a');
    front(true);
    expect(goTo('b')).toEqual(['a']);
  });

  it('when the user goes on from it while another application is in front', () => {
    const { front, goTo } = shell();
    goTo('a');
    expect(front(false)).toEqual([]);
    expect(goTo('b')).toEqual(['a']);
  });

  it('and stays it when the user comes back to it', () => {
    const { goTo } = shell();
    goTo('a');
    goTo('b');
    expect(goTo('a')).toEqual(['a']);
    expect(goTo('b')).toEqual(['a']);
  });
});

describe('a window does not become seen', () => {
  it('by being the current one only while another application is in front', () => {
    const { front, goTo } = shell();
    front(false);
    goTo('a');
    expect(goTo('b')).toEqual([]);
    expect(front(true)).toEqual([]);
  });

  it('by going out of sight with no other window or page in its place', () => {
    const { goTo } = shell();
    goTo('a');
    expect(goTo(null)).toEqual([]);
    expect(goTo('b')).toEqual(['a']);
  });

  it('while it waits for an approval or an answer', () => {
    const { goTo, turns } = shell();
    turns('a', 'waiting_approval');
    goTo('a');
    expect(goTo('b')).toEqual([]);
  });

  it('while it waits for the window it reports to, and is to be seen when that is gone', () => {
    const { goTo, turns } = shell();
    const reported = (state: TaskReportMark['state']) => ({
      statusRev: 2,
      taskReport: { seq: 1, state },
    });
    turns('a', 'waiting_input', reported('standing'));
    goTo('a');
    goTo('b');
    expect(turns('a', 'waiting_input', reported('no_reader'))).toEqual([]);
    goTo('a');
    expect(goTo('b')).toEqual(['a']);
  });

  it('by yagura coming to the front on it on the way to the window of a clicked notice', () => {
    const { front, goTo, followNotice } = shell();
    goTo('b');
    front(false);
    goTo('a');
    front(true);
    expect(followNotice('b')).toEqual([]);
    // One the user had looked at before is seen, whatever brings yagura forward later.
    goTo('a');
    front(false);
    front(true);
    expect(followNotice('b')).toEqual(['a']);
  });
});

describe('a seen window', () => {
  const seenA = () => {
    const made = shell();
    made.goTo('a');
    made.goTo('b');
    return made;
  };

  it.each(['running', 'waiting_approval', 'interrupted', 'idle'] as const)(
    'is to be seen again when it waits anew after it was %s',
    (between) => {
      const { turns } = seenA();
      expect(turns('a', between)).toEqual([]);
      expect(turns('a', 'waiting_input')).toEqual([]);
    }
  );

  it('is to be seen again when it worked and waits anew before anything was drawn or told', () => {
    const { turns } = seenA();
    expect(turns('a', 'waiting_input', { statusRev: 3 })).toEqual([]);
  });

  it('stays seen when a reconnect tells the same wait again', () => {
    const { turns } = seenA();
    expect(turns('a', 'waiting_input', { statusRev: 1 })).toEqual(['a']);
  });

  it('is to be seen again when another daemon tells of it, which cannot say that it is the same wait', () => {
    const { turns } = seenA();
    const statusBoot = { ...BOOT, seq: 2 };
    expect(turns('a', 'waiting_input', { statusRev: 1, statusBoot })).toEqual([]);
  });

  it('is seen still after its status could not be told for a while, and not in the meantime', () => {
    const { turns } = seenA();
    expect(turns('a', 'unknown')).toEqual([]);
    expect(turns('a', 'waiting_input')).toEqual(['a']);
  });

  it('is forgotten when it closes, and all are with the shell', () => {
    const { close, turns } = seenA();
    expect(close('a')).toEqual([]);
    expect(turns('a', 'waiting_input')).toEqual([]);
    expect(shell().observe()).toEqual([]);
  });
});
