/**
 * Input reaches the core in the order it happened, however long a call before it takes. The core
 * stands behind the `invoke` bridge here and has what a call carried once the test lets the call go
 * through, as calls that run side by side do.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

import type { ClipboardRead } from '../ipc/clipboard';
import type { WindowInput } from '../ipc/session-client';
import { createWindowSessionStore } from '../stores/session-store';
import { COPY_HOLD_LIMIT_MS } from './input-queue';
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
/** Tells the user that a paste was given up. */
const onPasteGivenUp = vi.fn<() => void>();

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
  return new SessionController(windowId, createWindowSessionStore(), onPasteGivenUp);
}

/** A read of the clipboard, and the function that answers it. */
function clipboardRead(): {
  reading: Promise<ClipboardRead>;
  answer: (read: ClipboardRead) => void;
} {
  let answer: (read: ClipboardRead) => void = () => undefined;
  const reading = new Promise<ClipboardRead>((resolve) => {
    answer = resolve;
  });
  return { reading, answer };
}

const UNREADABLE: ClipboardRead = { kind: 'unreadable' };
const clipboardText = (text: string): ClipboardRead => ({ kind: 'text', text });
const pasted = (text: string): WindowInput => ({ type: 'paste', text });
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
const WHEEL: WindowInput = { type: 'wheel', delta: 1, cell: { col: 1, row: 1 }, mods: NO_MODS };
const BLUR: WindowInput = { type: 'focus', focused: false };

beforeEach(() => {
  calls = [];
  reached = new Map();
  onPasteGivenUp.mockReset();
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
  vi.useRealTimers();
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
    const { reading, answer } = clipboardRead();

    controller.sendInput(typed('a'));
    controller.sendPaste(reading);
    controller.sendInput(typed('b'));
    await finishAll();
    const beforeRead = arrived('w1');
    answer(clipboardText('pasted'));
    await finishAll();

    expect(beforeRead).toEqual([typed('a')]);
    expect(arrived('w1')).toEqual([typed('a'), pasted('pasted'), typed('b')]);
  });

  it('goes on after a paste that had no text', async () => {
    const controller = controllerOf('w1');

    controller.sendPaste(Promise.resolve(clipboardText('')));
    controller.sendInput(typed('a'));
    await finishAll();

    expect(arrived('w1')).toEqual([typed('a')]);
    expect(onPasteGivenUp).not.toHaveBeenCalled();
  });

  it('gives up what was typed and pasted after a paste that could not be read, but no report of the mouse or the focus', async () => {
    const controller = controllerOf('w1');
    const [first, second] = [clipboardRead(), clipboardRead()];

    controller.sendInput(typed('a'));
    controller.sendPaste(first.reading);
    for (const input of [PRESS, typed('b'), ENTER, WHEEL, pasted('c'), BLUR]) {
      controller.sendInput(input);
    }
    controller.sendPaste(second.reading);
    first.answer(UNREADABLE);
    await settle();
    // Typed after that, it goes on as usual, also when the second read ends the same way.
    controller.sendInput(typed('d'));
    controller.sendInput(ENTER);
    second.answer(UNREADABLE);
    await finishAll();

    expect(arrived('w1')).toEqual([typed('a'), PRESS, WHEEL, BLUR, typed('d'), ENTER]);
    expect(onPasteGivenUp).toHaveBeenCalledTimes(1);
  });

  it('goes on after a paste that was given up, also when its read rejected or telling of it failed', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    onPasteGivenUp.mockImplementation(() => {
      throw new Error('no notice');
    });
    const controller = controllerOf('w1');

    controller.sendPaste(Promise.reject(new Error('unreadable')));
    controller.sendInput(typed('a'));
    await finishAll();
    controller.sendInput(typed('b'));
    await finishAll();

    expect(arrived('w1')).toEqual([typed('b')]);
    expect(onPasteGivenUp).toHaveBeenCalledTimes(1);
    expect(warn).toHaveBeenCalledTimes(2);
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

  it('is kept by a copy, which reads what was selected before it and not after what follows', async () => {
    const controller = controllerOf('w1');

    controller.sendInput(PRESS);
    controller.sendInput(BLUR);
    const copied = controller.copySelection();
    controller.sendInput(typed('a'));
    await finishAll();

    expect(arrived('w1')).toEqual([PRESS, BLUR, 'copy', typed('a')]);
    await expect(copied).resolves.toBe('selected');
  });

  it('goes on after a copy that failed', async () => {
    const controller = controllerOf('w1');

    const copied = controller.copySelection();
    controller.sendInput(typed('a'));
    calls.shift()?.refuse();
    await expect(copied).rejects.toThrow('refused');
    await finishAll();

    expect(arrived('w1')).toEqual([typed('a')]);
  });

  it('goes on after a copy that is not answered, whose text still counts when it comes', async () => {
    vi.useFakeTimers();
    const controller = controllerOf('w1');

    const copied = controller.copySelection();
    controller.sendInput(typed('a'));
    await vi.advanceTimersByTimeAsync(COPY_HOLD_LIMIT_MS - 1);
    expect(calls.map(({ command }) => command)).toEqual(['copy_window_selection']);
    await vi.advanceTimersByTimeAsync(1);

    expect(calls.map(({ command }) => command)).toEqual([
      'copy_window_selection',
      'send_window_input',
    ]);
    calls.shift()?.finish();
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
