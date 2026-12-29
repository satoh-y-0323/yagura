/**
 * Hands one window's input over in the order it happened.
 *
 * The core serves the calls the page makes side by side, so a call made later
 * can overtake one made before it. Only one call of a window is therefore
 * under way at a time, and the next one takes everything that came meanwhile:
 * a slow call delays what follows it once, not once for each input.
 */
import type { WindowInput } from '../ipc/session-client';

/** The place of one input in the order. */
interface Slot {
  /** What to send; `null` sends nothing. */
  input: WindowInput | null;
  /** Resolves once `input` is known; `null` when it is. */
  reading: Promise<void> | null;
  /** Called once everything up to this place was handed over. */
  onPassed: (() => void) | null;
}

export class InputQueue {
  private readonly slots: Slot[] = [];
  private isDraining = false;

  constructor(
    /** Hands inputs over; the ones that could not be are given up, not sent again. */
    private readonly send: (inputs: WindowInput[]) => Promise<void>,
    /** Receives a rejection of `send` or of a reading. What follows is sent all the same. */
    private readonly onFailure: (error: unknown) => void
  ) {}

  /** Sends `input` after everything pushed before it: at once when nothing is under way. */
  push(input: WindowInput): void {
    this.add({ input, reading: null, onPassed: null });
  }

  /**
   * Takes the place of an input that is still being read, `null` when it turns
   * out to be none. What is pushed later waits for it.
   */
  pushReading(reading: Promise<WindowInput | null>): void {
    const slot: Slot = { input: null, reading: null, onPassed: null };
    slot.reading = reading
      .then((input) => {
        slot.input = input;
      }, this.onFailure)
      .then(() => {
        slot.reading = null;
      });
    this.add(slot);
  }

  /** Resolves once everything pushed so far was handed over or given up. */
  passed(): Promise<void> {
    if (!this.isDraining) {
      return Promise.resolve();
    }
    return new Promise((resolve) => {
      this.add({ input: null, reading: null, onPassed: resolve });
    });
  }

  private add(slot: Slot): void {
    this.slots.push(slot);
    if (!this.isDraining) {
      void this.drain();
    }
  }

  private async drain(): Promise<void> {
    this.isDraining = true;
    for (let head = this.slots[0]; head !== undefined; head = this.slots[0]) {
      if (head.reading === null) {
        await this.sendKnown();
      } else {
        await head.reading;
      }
    }
    this.isDraining = false;
  }

  /** Sends what waits, up to the first input that is still being read. */
  private async sendKnown(): Promise<void> {
    const unknown = this.slots.findIndex((slot) => slot.reading !== null);
    const known = this.slots.splice(0, unknown === -1 ? this.slots.length : unknown);
    const inputs = known.flatMap(({ input }) => (input === null ? [] : [input]));
    if (inputs.length > 0) {
      try {
        await this.send(inputs);
      } catch (error) {
        this.onFailure(error);
      }
    }
    for (const { onPassed } of known) {
      onPassed?.();
    }
  }
}
