/**
 * Hands one window's input over in the order it happened.
 *
 * The core serves the calls the page makes side by side, so a call made later
 * can overtake one made before it. Only one call of a window is therefore
 * under way at a time, and the next one takes everything that came meanwhile:
 * a slow call delays what follows it once, not once for each input.
 */
import type { WindowInput } from '../ipc/session-client';

/**
 * How long what follows a call of [`InputQueue.pushCall`] waits for its answer.
 * The daemon reads a window's messages in turn, so a request that reached it is
 * ahead of the input whether or not it was answered.
 */
export const COPY_HOLD_LIMIT_MS = 2000;

/** A reading that did not succeed, which is not one that found nothing. */
export const UNREADABLE = 'unreadable';

/** The place of one input, or of one call, in the order. */
type Slot =
  | { kind: 'input'; input: WindowInput }
  /** An input that is still being read; `ended` resolves once its place is settled. */
  | { kind: 'reading'; ended: Promise<void> }
  /** Makes the call, and resolves once what follows may go on. Never rejects. */
  | { kind: 'call'; run: () => Promise<void> };

export class InputQueue {
  private slots: Slot[] = [];
  private isDraining = false;

  constructor(
    /** Hands inputs over; the ones that could not be are given up, not sent again. */
    private readonly send: (inputs: WindowInput[]) => Promise<void>,
    /** Receives a rejection of `send` or of a reading, and what `onGivenUp` threw. */
    private readonly onFailure: (error: unknown) => void,
    /** Told when an unreadable reading was given up, with what was typed after it so far. */
    private readonly onGivenUp: () => void
  ) {}

  /** Sends `input` after everything pushed before it: at once when nothing is under way. */
  push(input: WindowInput): void {
    this.add({ kind: 'input', input });
  }

  /**
   * Takes the place of an input that is still being read, `null` when it turns
   * out to be none. What is pushed later waits for it. When it is
   * [`UNREADABLE`] or rejects, what was typed and pasted after it so far is
   * given up too: without the text it was meant to follow, it could mean
   * something else.
   */
  pushReading(reading: Promise<WindowInput | null | typeof UNREADABLE>): void {
    const slot: Slot = {
      kind: 'reading',
      ended: reading.then(
        (read) => {
          this.settle(slot, read);
        },
        (error: unknown) => {
          this.onFailure(error);
          this.settle(slot, UNREADABLE);
        }
      ),
    };
    this.add(slot);
  }

  /**
   * Makes `call` once everything pushed before it was handed over, and holds
   * what is pushed later until it ended, for [`COPY_HOLD_LIMIT_MS`] at most.
   *
   * @returns what `call` returned, however late.
   */
  pushCall<T>(call: () => Promise<T>): Promise<T> {
    return new Promise((resolve, reject) => {
      this.add({
        kind: 'call',
        run: async () => {
          const answer = call();
          answer.then(resolve, reject);
          await endedWithin(answer, COPY_HOLD_LIMIT_MS);
        },
      });
    });
  }

  private add(slot: Slot): void {
    this.slots.push(slot);
    if (!this.isDraining) {
      void this.drain();
    }
  }

  /** Puts what was read in the place of its reading, unless that was given up. */
  private settle(slot: Slot, read: WindowInput | null | typeof UNREADABLE): void {
    const at = this.slots.indexOf(slot);
    if (at === -1) {
      return;
    }
    if (read === UNREADABLE) {
      const after = this.slots.slice(at + 1).filter((later) => !isTyped(later));
      this.slots.splice(at, this.slots.length - at, ...after);
      try {
        this.onGivenUp();
      } catch (error) {
        this.onFailure(error);
      }
      return;
    }
    this.slots.splice(at, 1, ...(read === null ? [] : [{ kind: 'input' as const, input: read }]));
  }

  private async drain(): Promise<void> {
    this.isDraining = true;
    for (let head = this.slots[0]; head !== undefined; head = this.slots[0]) {
      switch (head.kind) {
        case 'input':
          await this.sendKnown();
          break;
        case 'reading':
          await head.ended;
          break;
        case 'call':
          this.slots.shift();
          await head.run();
          break;
      }
    }
    this.isDraining = false;
  }

  /** Sends the inputs that wait, up to the first place that is none yet. */
  private async sendKnown(): Promise<void> {
    const inputs: WindowInput[] = [];
    for (let head = this.slots[0]; head?.kind === 'input'; head = this.slots[0]) {
      inputs.push(head.input);
      this.slots.shift();
    }
    try {
      await this.send(inputs);
    } catch (error) {
      this.onFailure(error);
    }
  }
}

/**
 * Whether `slot` is something typed or pasted. The mouse and the focus are
 * reports of a state, in which a press without its release would go wrong.
 */
function isTyped(slot: Slot): boolean {
  switch (slot.kind) {
    case 'reading':
      return true;
    case 'call':
      return false;
    case 'input':
      return ['text', 'key', 'paste'].includes(slot.input.type);
  }
}

/** Resolves once `answer` settled, or after `limitMs`. */
async function endedWithin(answer: Promise<unknown>, limitMs: number): Promise<void> {
  let limit: ReturnType<typeof setTimeout> | undefined;
  const overdue = new Promise<void>((resolve) => {
    limit = setTimeout(resolve, limitMs);
  });
  const ended = answer.then(
    () => undefined,
    () => undefined
  );
  await Promise.race([ended, overdue]);
  clearTimeout(limit);
}
