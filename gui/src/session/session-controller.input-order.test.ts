/**
 * Input reaches the core in the order it happened, however long a call before it takes. The core
 * stands behind the `invoke` bridge here and has what a call carried once the test lets the call go
 * through, as calls that run side by side do.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

import type { WindowInput } from '../ipc/session-client';
import { createWindowSessionStore } from '../stores/session-store';
import { SessionController } from './session-controller';

/** One call the page made and the core has not carried out. */
interface Call {
  command: string;
  windowId: string;
  /** Carries the call out and answers it. */
  finish: () => void;
  /** Answers it with a refusal, without carrying it out. */
  refuse: () => void;
}

let calls: Call[] = [];
/** What reached each window, in order; a copy shows as `copy`. */
let reached: Map<string, unknown[]>;

function arrived(windowId: string): unknown[] {
  return reached.get(windowId) ?? [];
}

/** Lets every continuation that is due run. */
async function settle(): Promise<void> {
  await new Promise<void>((resolve) => setTimeout(resolve, 0));
}

/** Finishes the calls under way, the latest first, until no more come. */
async function finishAll(): Promise<void> {
  await settle();
  while (calls.length > 0) {
    for (const call of calls.splice(0).reverse()) {
      call.finish();
    }
    await settle();
  }
}

function controllerOf(windowId: string): SessionController {
  return new SessionController(windowId, createWindowSessionStore());
}

const typed = (text: string): WindowInput => ({ type: 'text', text });

const NO_MODS = { shift: false, alt: false, ctrl: false };
const ENTER: WindowInput = { type: 'key', key: { named: 'enter' }, mods: NO_MODS };
const PRESS: WindowInput = {
  type: 'pointer',
  kind: 'down',
  button: 'left',
  cell: { col: 1, row: 1 },
  mods: NO_MODS,
  clicks: 1,
};
const BLUR: WindowInput = { type: 'focus', focused: false };

beforeEach(() => {
  calls = [];
  reached = new Map();
  invokeMock.mockReset();
  invokeMock.mockImplementation(
    (command: string, args: { window_id: string; inputs?: unknown[] }) =>
      new Promise((resolve, reject) => {
        const windowId = args.window_id;
        calls.push({
          command,
          windowId,
          finish: () => {
            const carried = command === 'copy_window_selection' ? ['copy'] : (args.inputs ?? []);
            reached.set(windowId, [...arrived(windowId), ...carried]);
            resolve(command === 'copy_window_selection' ? 'selected' : undefined);
          },
          refuse: () => {
            reject(new Error('refused'));
          },
        });
      })
  );
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('the order of input', () => {
  it('is the one it happened in, whatever its kind and whichever call ends first', async () => {
    const controller = controllerOf('w1');
    const inputs = [typed('a'), ENTER, PRESS, BLUR, typed('b')];

    for (const input of inputs) {
      controller.sendInput(input);
    }
    await finishAll();

    expect(arrived('w1')).toEqual(inputs);
  });

  it('keeps the place of a paste whose text is still being read', async () => {
    const controller = controllerOf('w1');
    let answerRead: (text: string) => void = () => undefined;

    controller.sendInput(typed('a'));
    controller.sendPaste(
      new Promise((resolve) => {
        answerRead = resolve;
      })
    );
    controller.sendInput(typed('b'));
    await finishAll();
    const beforeRead = arrived('w1');
    answerRead('pasted');
    await finishAll();

    expect(beforeRead).toEqual([typed('a')]);
    expect(arrived('w1')).toEqual([typed('a'), { type: 'paste', text: 'pasted' }, typed('b')]);
  });

  it('goes on after a paste that had no text or could not be read', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const controller = controllerOf('w1');

    controller.sendPaste(Promise.resolve(''));
    controller.sendInput(typed('a'));
    controller.sendPaste(Promise.reject(new Error('unreadable')));
    controller.sendInput(typed('b'));
    await finishAll();

    expect(arrived('w1')).toEqual([typed('a'), typed('b')]);
    expect(warn).toHaveBeenCalledTimes(1);
  });

  it('goes on after a call that was refused, without sending what it carried again', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const controller = controllerOf('w1');

    controller.sendInput(typed('a'));
    controller.sendInput(typed('b'));
    calls.shift()?.refuse();
    await finishAll();
    controller.sendInput(typed('c'));
    await finishAll();

    expect(arrived('w1')).toEqual([typed('b'), typed('c')]);
    expect(warn).toHaveBeenCalledTimes(1);
  });

  it('lets a copy see what was selected before it, and holds nothing back for it', async () => {
    const controller = controllerOf('w1');

    controller.sendInput(PRESS);
    controller.sendInput(BLUR);
    const copied = controller.copySelection();
    controller.sendInput(typed('a'));
    await finishAll();

    expect(arrived('w1').slice(0, 2)).toEqual([PRESS, BLUR]);
    expect(arrived('w1')).toHaveLength(4);
    await expect(copied).resolves.toBe('selected');
  });
});

describe('a call that takes long', () => {
  it('holds no input of another window back', () => {
    controllerOf('w1').sendInput(typed('a'));
    controllerOf('w2').sendInput(typed('b'));

    expect(calls.map(({ windowId }) => windowId)).toEqual(['w1', 'w2']);
  });

  it('is followed by one call with everything that came meanwhile, not by one for each', async () => {
    const controller = controllerOf('w1');
    for (const text of ['a', 'b', 'c', 'd']) {
      controller.sendInput(typed(text));
    }
    expect(calls).toHaveLength(1);

    calls.shift()?.finish();
    await settle();

    expect(calls).toHaveLength(1);
    calls.shift()?.finish();
    expect(arrived('w1')).toEqual(['a', 'b', 'c', 'd'].map(typed));
  });
});
