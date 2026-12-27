// The part of the W3C WebDriver protocol the tests use, spoken directly to WebKitWebDriver, so
// the E2E needs no package of its own.
import { setTimeout as delay } from "node:timers/promises";

const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";
const POLL_MS = 100;

export const KEYS = { enter: "\uE007", control: "\uE009", shift: "\uE008" };

/** Polls `probe` until it answers something truthy, and returns that; `what` names it on timeout. */
export async function waitFor(what, probe, timeoutMs = 30_000) {
  const deadline = Date.now() + timeoutMs;
  let last;
  for (;;) {
    try {
      const value = await probe();
      if (value) return value;
      last = undefined;
    } catch (error) {
      last = error;
    }
    if (Date.now() >= deadline) {
      throw new Error(`timed out waiting for ${what}`, { cause: last });
    }
    await delay(POLL_MS);
  }
}

async function request(base, method, path, body) {
  const response = await fetch(`${base}${path}`, {
    method,
    headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(60_000),
  });
  const { value } = await response.json();
  if (!response.ok) {
    throw new Error(`${method} ${path}: ${value?.error}: ${value?.message}`);
  }
  return value;
}

/** An XPath string literal for `text`, whatever quotes it holds. */
function literal(text) {
  return text.includes('"') ? `'${text}'` : `"${text}"`;
}

/** The buttons a reader would call `name`, by label or by text, below `scope` (an XPath). */
export function button(name, scope = "") {
  const wanted = literal(name);
  return `${scope}//button[@aria-label=${wanted} or normalize-space(.)=${wanted}]`;
}

export class Session {
  constructor(base, id) {
    this.base = base;
    this.path = `/session/${id}`;
  }

  static async start(base, binary) {
    const { sessionId } = await request(base, "POST", "/session", {
      capabilities: {
        alwaysMatch: { "webkitgtk:browserOptions": { binary, args: [] } },
      },
    });
    return new Session(base, sessionId);
  }

  static async isReady(base) {
    return (await request(base, "GET", "/status")).ready;
  }

  send(method, path, body) {
    return request(this.base, method, `${this.path}${path}`, body);
  }

  end() {
    return this.send("DELETE", "");
  }

  run(script, ...args) {
    return this.send("POST", "/execute/sync", { script, args });
  }

  async screenshot() {
    return Buffer.from(await this.send("GET", "/screenshot"), "base64");
  }

  /** The elements `xpath` finds that are on screen. */
  async shown(xpath) {
    const found = await this.send("POST", "/elements", {
      using: "xpath",
      value: xpath,
    });
    const shown = [];
    for (const element of found) {
      if (await this.send("GET", `/element/${element[ELEMENT]}/displayed`))
        shown.push(element);
    }
    return shown;
  }

  /** Waits for the one element on screen `xpath` finds. */
  find(xpath) {
    return waitFor(xpath, async () => {
      const shown = await this.shown(xpath);
      if (shown.length > 1) throw new Error(`${shown.length} elements match`);
      return shown[0];
    });
  }

  waitGone(xpath) {
    return waitFor(
      `no ${xpath}`,
      async () => (await this.shown(xpath)).length === 0,
    );
  }

  async click(xpath) {
    const element = await this.find(xpath);
    // The driver scrolls the page only, not a list that scrolls inside it.
    await this.run(
      "arguments[0].scrollIntoView({ block: 'nearest' })",
      element,
    );
    await this.send("POST", `/element/${element[ELEMENT]}/click`, {});
  }

  async fill(xpath, text) {
    const element = await this.find(xpath);
    await this.send("POST", `/element/${element[ELEMENT]}/clear`, {});
    await this.send("POST", `/element/${element[ELEMENT]}/value`, { text });
  }

  async text(xpath) {
    const element = await this.find(xpath);
    return this.send("GET", `/element/${element[ELEMENT]}/text`);
  }

  /** Types `text` where the focus is, one key at a time. */
  async type(text) {
    await this.keys([...text].flatMap((key) => [down(key), up(key)]));
  }

  /** Presses `key` with `modifiers` held. */
  async chord(modifiers, key) {
    await this.keys([
      ...modifiers.map(down),
      down(key),
      up(key),
      ...modifiers.toReversed().map(up),
    ]);
  }

  keys(actions) {
    return this.send("POST", "/actions", {
      actions: [{ type: "key", id: "keyboard", actions }],
    });
  }

  /** Clicks `count` times at `x`, `y` of the page. */
  async clickAt(x, y, count = 1) {
    const press = [
      { type: "pointerDown", button: 0 },
      { type: "pointerUp", button: 0 },
    ];
    await this.send("POST", "/actions", {
      actions: [
        {
          type: "pointer",
          id: "mouse",
          parameters: { pointerType: "mouse" },
          actions: [
            {
              type: "pointerMove",
              duration: 0,
              x: Math.round(x),
              y: Math.round(y),
            },
            ...Array.from({ length: count }, () => press).flat(),
          ],
        },
      ],
    });
  }
}

function down(value) {
  return { type: "keyDown", value };
}

function up(value) {
  return { type: "keyUp", value };
}
