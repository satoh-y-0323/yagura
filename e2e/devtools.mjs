// Answers the WebDriver commands `Session` sends through the Chrome DevTools Protocol, which
// WebView2 speaks itself. Its WebDriver server is a separate download that has to match the
// installed WebView2, and that one updates itself.
import { ELEMENT, KEYS } from "./webdriver.mjs";

const TIMEOUT_MS = 60_000;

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

export class DevTools {
  #socket;
  #last = 0;
  #waiting = new Map();
  #modifiers = 0;
  #pointer = { x: 0, y: 0 };

  constructor(socket) {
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

  #call(method, params = {}) {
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

  /** Answers one WebDriver command, given by its method and its path within the session. */
  async send(method, path, body) {
    const [, element, rest] = /^\/element\/([^/]+)(\/.*)$/.exec(path) ?? [];
    switch (`${method} ${rest ?? path}`) {
      case "POST /execute/sync":
        return this.#run(body.script, body.args);
      case "GET /screenshot":
        return (await this.#call("Page.captureScreenshot")).data;
      case "POST /elements":
        return this.#search(element, body.value);
      case "GET /displayed":
        return this.#on(
          element,
          `const { width, height } = this.getBoundingClientRect();
           return width > 0 && height > 0 &&
             this.checkVisibility({ opacityProperty: true, visibilityProperty: true });`,
        );
      case "GET /computedrole":
        return (await this.#accessible(element)).role?.value ?? "none";
      case "GET /computedlabel":
        return (await this.#accessible(element)).name?.value ?? "";
      case "POST /click":
        return this.#click(element);
      case "POST /clear":
        return this.#on(
          element,
          "this.focus(); this.select(); document.execCommand('delete');",
        );
      case "POST /value":
        await this.#on(element, "this.focus();");
        for (const value of body.text) {
          await this.#key(value, true);
          await this.#key(value, false);
        }
        return null;
      case "POST /actions":
        return this.#act(body.actions);
      default:
        throw new Error(`${method} ${path}: not answered by devtools.mjs`);
    }
  }

  async #function(objectId, script, args, byValue) {
    const { result, exceptionDetails } = await this.#call(
      "Runtime.callFunctionOn",
      {
        objectId,
        functionDeclaration: `function () { ${script}\n}`,
        arguments: args.map((value) =>
          value?.[ELEMENT] === undefined
            ? { value }
            : { objectId: value[ELEMENT] },
        ),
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

  /** What `script` returns, run with the element as `this`. */
  async #on(element, script, ...args) {
    return (await this.#function(element, script, args, true)).value;
  }

  async #page() {
    return (await this.#call("Runtime.evaluate", { expression: "globalThis" }))
      .result.objectId;
  }

  async #run(script, args) {
    const found = await this.#function(await this.#page(), script, args, false);
    if (found.subtype === "node") return { [ELEMENT]: found.objectId };
    if (found.objectId === undefined) return found.value;
    return this.#on(found.objectId, "return this;");
  }

  async #search(scope, selector) {
    const list = await this.#function(
      scope ?? (await this.#page()),
      "return [...(this.document ?? this).querySelectorAll(arguments[0])];",
      [selector],
      false,
    );
    const { result } = await this.#call("Runtime.getProperties", {
      objectId: list.objectId,
      ownProperties: true,
    });
    return result
      .filter(({ name }) => /^\d+$/.test(name))
      .map(({ value }) => ({ [ELEMENT]: value.objectId }));
  }

  async #accessible(element) {
    const { nodes } = await this.#call("Accessibility.getPartialAXTree", {
      objectId: element,
      fetchRelatives: false,
    });
    return nodes[0];
  }

  async #click(element) {
    const spot = await this.#on(
      element,
      `const { x, y, width, height } = this.getBoundingClientRect();
       const spot = { x: x + width / 2, y: y + height / 2 };
       const top = document.elementFromPoint(spot.x, spot.y);
       return this.contains(top) ? spot : undefined;`,
    );
    if (spot === undefined) {
      throw new Error("something else is where the click would go");
    }
    await this.#point("mouseMoved", spot);
    await this.#point("mousePressed", spot, 1);
    await this.#point("mouseReleased", spot, 1);
  }

  async #point(type, spot, clickCount) {
    const button = clickCount === undefined ? "none" : "left";
    await this.#call("Input.dispatchMouseEvent", {
      type,
      ...spot,
      button,
      clickCount,
      modifiers: this.#modifiers,
    });
  }

  async #key(value, isDown) {
    const { key, code, number, text, modifier } = keyOf(value);
    if (modifier !== undefined) {
      if (isDown) this.#modifiers |= modifier;
      else this.#modifiers &= ~modifier;
    }
    // A chord writes nothing.
    const written = isDown && (this.#modifiers & ~SHIFT) === 0 && text;
    await this.#call("Input.dispatchKeyEvent", {
      type: isDown ? (written ? "keyDown" : "rawKeyDown") : "keyUp",
      key:
        this.#modifiers & SHIFT && key.length === 1 ? key.toUpperCase() : key,
      code,
      windowsVirtualKeyCode: number,
      modifiers: this.#modifiers,
      ...(written ? { text } : {}),
    });
  }

  async #act(sources) {
    for (const { actions } of sources) {
      let clicks = 0;
      for (const { type, value, x, y } of actions) {
        if (type === "keyDown" || type === "keyUp") {
          await this.#key(value, type === "keyDown");
        } else if (type === "pointerMove") {
          this.#pointer = { x, y };
          await this.#point("mouseMoved", this.#pointer);
        } else if (type === "pointerDown") {
          clicks += 1;
          await this.#point("mousePressed", this.#pointer, clicks);
        } else {
          await this.#point("mouseReleased", this.#pointer, clicks);
        }
      }
    }
  }
}
