// A page reached through WebKit's inspector, which `macos.m` operates inside the application.
import { createInterface } from "node:readline";

import { RemotePage } from "./page.mjs";
import { KEYS } from "./webdriver.mjs";

const TIMEOUT_MS = 60_000;

/** The keys that print nothing: key code and, for a modifier, its flags in an NSEvent. */
const SPECIAL = {
  [KEYS.enter]: { code: 36, characters: "\r" },
  [KEYS.shift]: { code: 56, flags: 0x20002 },
  [KEYS.control]: { code: 59, flags: 0x40001 },
  [KEYS.meta]: { code: 55, flags: 0x100008 },
  [KEYS.alt]: { code: 58, flags: 0x80020 },
  [KEYS.tab]: { code: 48, characters: "\t" },
  [KEYS.escape]: { code: 53, characters: "\u001B" },
  [KEYS.up]: { code: 126, characters: "\uF700" },
  [KEYS.down]: { code: 125, characters: "\uF701" },
  [KEYS.left]: { code: 123, characters: "\uF702" },
  [KEYS.right]: { code: 124, characters: "\uF703" },
  [KEYS.f10]: { code: 109, characters: "\uF70D" },
};
const SHIFT = SPECIAL[KEYS.shift].flags;

/** The keys of the US layout from key code 0, without and with shift; a gap is another key. */
const PLAIN = "asdfhgzxcv\0bqweryt123465=97-80]ou[ip\0lj'k;\\,/nm.\0 `";
const SHIFTED = 'ASDFHGZXCV\0BQWERYT!@#$^%+(&_*)}OU{IP\0LJ"K:|<?NM>\0 ~';

function keyOf(value) {
  if (SPECIAL[value] !== undefined) return SPECIAL[value];
  const shifted = !PLAIN.includes(value);
  const code = (shifted ? SHIFTED : PLAIN).indexOf(value);
  if (code === -1) throw new Error(`no key for ${JSON.stringify(value)}`);
  return { code, characters: value, plain: PLAIN[code], shifted };
}

export class Inspector extends RemotePage {
  #channel;
  #last = 0;
  #waiting = new Map();
  #flags = 0;
  #isPressed = false;
  /** How many keys and buttons were released, as the page should see them. */
  #released = 0;

  /** `channel` is the stream to `macos.m`. */
  constructor(channel) {
    super();
    this.#channel = channel;
    createInterface({ input: channel }).on("line", (line) => {
      const { id, error, value } = JSON.parse(line);
      const waiting = this.#waiting.get(id);
      this.#waiting.delete(id);
      if (error) waiting?.reject(new Error(error));
      else waiting?.resolve(value);
    });
    channel.on("error", () => {});
    channel.on("close", () => {
      for (const { reject } of this.#waiting.values()) {
        reject(new Error("the application is gone"));
      }
      this.#waiting.clear();
    });
  }

  /** Has `macos.m` do `what`. */
  ask(what, params) {
    if (this.#channel.destroyed) {
      return Promise.reject(new Error("the application is gone"));
    }
    const id = ++this.#last;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.#waiting.delete(id);
        reject(new Error(`${what}: no answer`));
      }, TIMEOUT_MS);
      const settle = (how) => (value) => {
        clearTimeout(timer);
        how(value);
      };
      this.#waiting.set(id, {
        resolve: settle(resolve),
        reject: settle(reject),
      });
      this.#channel.write(`${JSON.stringify({ id, do: what, ...params })}\n`);
    });
  }

  /** Whether the page can be operated from now on. */
  async connect() {
    if (!(await this.ask("connect"))) return false;
    // Only a document that was asked for has nodes to ask about.
    await this.call("DOM.getDocument");
    await this.on(
      await this.window(),
      `const seen = { count: 0, waiting: () => {} };
       this[Symbol.for("e2e")] = seen;
       for (const type of ["keyup", "pointerup"]) {
         addEventListener(type, () => { seen.count += 1; seen.waiting(); }, true);
       }`,
    );
    return true;
  }

  async call(method, params = {}) {
    const [domain, name] = method.split(".");
    return JSON.parse(
      await this.ask("call", { domain, name, params: JSON.stringify(params) }),
    );
  }

  async apply(objectId, script, args, byValue) {
    const answer = async (method, params) => {
      const { result, wasThrown } = await this.call(method, params);
      if (wasThrown) throw new Error(result.description ?? result.value);
      return result;
    };
    const result = await answer("Runtime.callFunctionOn", {
      objectId,
      functionDeclaration: `function () { ${script}\n}`,
      arguments: args,
      emulateUserGesture: true,
    });
    if (result.className === "Promise") {
      return answer("Runtime.awaitPromise", {
        promiseObjectId: result.objectId,
        returnByValue: byValue,
      });
    }
    if (!byValue || result.objectId === undefined) return result;
    return answer("Runtime.callFunctionOn", {
      objectId: result.objectId,
      functionDeclaration: "function () { return this; }",
      returnByValue: true,
    });
  }

  async members(objectId) {
    const params = { objectId, ownProperties: true };
    return (await this.call("Runtime.getProperties", params)).properties;
  }

  async accessible(objectId) {
    const { nodeId } = await this.call("DOM.requestNode", { objectId });
    const { properties } = await this.call(
      "DOM.getAccessibilityPropertiesForNode",
      { nodeId },
    );
    return properties;
  }

  screenshot() {
    return this.ask("screenshot");
  }

  async point(type, spot, clicks) {
    if (type === "up") this.#released += 1;
    if (type !== "move") this.#isPressed = type === "down";
    const event = type === "move" && this.#isPressed ? "drag" : type;
    await this.ask("point", { type: event, ...spot, clicks });
  }

  async key(value, isDown) {
    const { code, flags, characters, plain, shifted } = keyOf(value);
    if (flags !== undefined) {
      if (isDown) this.#flags |= flags;
      else this.#flags &= ~flags;
      await this.ask("key", {
        type: "modifier",
        code,
        flags: this.#flags,
        characters: "",
        plain: "",
      });
      return;
    }
    if (!isDown) this.#released += 1;
    await this.ask("key", {
      type: isDown ? "down" : "up",
      code,
      flags: this.#flags | (shifted ? SHIFT : 0),
      characters,
      plain: plain ?? characters,
    });
  }

  /** The page gets its events in a queue, which a script would overtake. */
  async handled() {
    await this.on(
      await this.window(),
      `const seen = this[Symbol.for("e2e")];
       const [count] = arguments;
       return new Promise((resolve) => {
         seen.waiting = () => { if (seen.count >= count) resolve(); };
         seen.waiting();
       });`,
      { value: this.#released },
    );
  }

  /** Closes the application's window. */
  close() {
    return this.ask("close");
  }
}
