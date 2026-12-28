// A page reached through the Chrome DevTools Protocol, which WebView2 speaks itself. Its WebDriver
// server is a separate download that has to match the installed WebView2, and that one updates
// itself.
import { RemotePage } from "./page.mjs";
import { KEYS } from "./webdriver.mjs";

const TIMEOUT_MS = 60_000;
const MOUSE = { move: "mouseMoved", down: "mousePressed", up: "mouseReleased" };

/** What the keys that print nothing are in the page: name, key code and the modifier they are. */
const SPECIAL = {
  [KEYS.enter]: { key: "Enter", code: "Enter", number: 13, text: "\r" },
  [KEYS.control]: {
    key: "Control",
    code: "ControlLeft",
    number: 17,
    modifier: 2,
  },
  [KEYS.shift]: { key: "Shift", code: "ShiftLeft", number: 16, modifier: 8 },
  [KEYS.tab]: { key: "Tab", code: "Tab", number: 9 },
  [KEYS.escape]: { key: "Escape", code: "Escape", number: 27 },
  [KEYS.up]: { key: "ArrowUp", code: "ArrowUp", number: 38 },
  [KEYS.down]: { key: "ArrowDown", code: "ArrowDown", number: 40 },
  [KEYS.left]: { key: "ArrowLeft", code: "ArrowLeft", number: 37 },
  [KEYS.right]: { key: "ArrowRight", code: "ArrowRight", number: 39 },
  [KEYS.f10]: { key: "F10", code: "F10", number: 121 },
};
const SHIFT = SPECIAL[KEYS.shift].modifier;

function keyOf(value) {
  if (SPECIAL[value] !== undefined) return SPECIAL[value];
  const upper = value.toUpperCase();
  const known = { text: value, key: value };
  if (/^[A-Z]$/.test(upper)) {
    return { ...known, code: `Key${upper}`, number: upper.charCodeAt(0) };
  }
  if (/^\d$/.test(value)) {
    return { ...known, code: `Digit${value}`, number: value.charCodeAt(0) };
  }
  if (value === " ") return { ...known, code: "Space", number: 32 };
  // The page gets the character; which key it is on depends on the keyboard.
  return { ...known, code: "", number: 0 };
}

export class DevTools extends RemotePage {
  #socket;
  #last = 0;
  #waiting = new Map();
  #modifiers = 0;
  #isPressed = false;

  constructor(socket) {
    super();
    this.#socket = socket;
    socket.addEventListener("message", ({ data }) => {
      const { id, error, result } = JSON.parse(data);
      const waiting = this.#waiting.get(id);
      this.#waiting.delete(id);
      if (error) waiting?.reject(new Error(error.message));
      else waiting?.resolve(result);
    });
    socket.addEventListener("close", () => {
      for (const { reject } of this.#waiting.values()) {
        reject(new Error("the page is gone"));
      }
      this.#waiting.clear();
    });
  }

  /** Connects to the page of the web view that listens on `port`. */
  static async connect(port) {
    const targets = await fetch(`http://127.0.0.1:${port}/json/list`, {
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    const page = (await targets.json()).find(({ type }) => type === "page");
    if (page === undefined) throw new Error("the web view has no page yet");
    const socket = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
      socket.addEventListener("open", resolve);
      socket.addEventListener("error", () =>
        reject(new Error("the web view refused the connection")),
      );
    });
    return new DevTools(socket);
  }

  close() {
    this.#socket.close();
  }

  call(method, params = {}) {
    if (this.#socket.readyState !== WebSocket.OPEN) {
      return Promise.reject(new Error("the page is gone"));
    }
    const id = ++this.#last;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.#waiting.delete(id);
        reject(new Error(`${method}: no answer`));
      }, TIMEOUT_MS);
      const settle = (how) => (value) => {
        clearTimeout(timer);
        how(value);
      };
      this.#waiting.set(id, {
        resolve: settle(resolve),
        reject: settle(reject),
      });
      this.#socket.send(JSON.stringify({ id, method, params }));
    });
  }

  async apply(objectId, script, args, byValue) {
    const { result, exceptionDetails } = await this.call(
      "Runtime.callFunctionOn",
      {
        objectId,
        functionDeclaration: `function () { ${script}\n}`,
        arguments: args,
        awaitPromise: true,
        returnByValue: byValue,
        userGesture: true,
      },
    );
    if (exceptionDetails) {
      const { exception, text } = exceptionDetails;
      throw new Error(exception?.description ?? text);
    }
    return result;
  }

  async members(objectId) {
    const params = { objectId, ownProperties: true };
    return (await this.call("Runtime.getProperties", params)).result;
  }

  async accessible(objectId) {
    const { nodes } = await this.call("Accessibility.getPartialAXTree", {
      objectId,
      fetchRelatives: false,
    });
    return { role: nodes[0].role?.value, label: nodes[0].name?.value };
  }

  async screenshot() {
    return (await this.call("Page.captureScreenshot")).data;
  }

  async point(type, spot, clicks) {
    if (type !== "move") this.#isPressed = type === "down";
    await this.call("Input.dispatchMouseEvent", {
      type: MOUSE[type],
      ...spot,
      button: type === "move" && !this.#isPressed ? "none" : "left",
      buttons: this.#isPressed ? 1 : 0,
      clickCount: clicks,
      modifiers: this.#modifiers,
    });
  }

  async key(value, isDown) {
    const { key, code, number, text, modifier } = keyOf(value);
    if (modifier !== undefined) {
      if (isDown) this.#modifiers |= modifier;
      else this.#modifiers &= ~modifier;
    }
    // A chord writes nothing.
    const written = isDown && (this.#modifiers & ~SHIFT) === 0 && text;
    await this.call("Input.dispatchKeyEvent", {
      type: isDown ? (written ? "keyDown" : "rawKeyDown") : "keyUp",
      key:
        this.#modifiers & SHIFT && key.length === 1 ? key.toUpperCase() : key,
      code,
      windowsVirtualKeyCode: number,
      modifiers: this.#modifiers,
      ...(written ? { text } : {}),
    });
  }

  /** The answer to an event comes only after the page has handled it. */
  async handled() {}
}
