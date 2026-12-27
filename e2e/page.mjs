// Answers the WebDriver commands `Session` sends, for a web view without a WebDriver server but with
// developer tools. The protocols of Chromium's and WebKit's have a common origin: what they share is
// here, and `devtools.mjs` and `inspector.mjs` add what differs.
import { ELEMENT } from "./webdriver.mjs";

/**
 * A page behind such a protocol. A subclass has:
 * - `call(method, params)`: sends one of its commands;
 * - `apply(objectId, script, args, byValue)`: what `script` answers, run with the object as `this`;
 * - `members(objectId)`: the properties of an object;
 * - `accessible(objectId)`: the `role` and `label` of an element;
 * - `screenshot()`: the page as PNG, in base64;
 * - `point(type, spot, clicks)` and `key(value, isDown)`: one event of the mouse (`move`, `down` or
 *   `up`) or the keyboard;
 * - `handled()`: waits until the page has seen those events.
 */
export class RemotePage {
  #pointer = { x: 0, y: 0 };

  /** Answers one WebDriver command, given by its method and its path within the session. */
  async send(method, path, body) {
    const [, element, rest] = /^\/element\/([^/]+)(\/.*)$/.exec(path) ?? [];
    switch (`${method} ${rest ?? path}`) {
      case "POST /execute/sync":
        return this.#run(body.script, body.args);
      case "GET /screenshot":
        return this.screenshot();
      case "POST /elements":
        return this.#search(element, body.value);
      case "GET /displayed":
        return this.on(
          element,
          `const { width, height } = this.getBoundingClientRect();
           return width > 0 && height > 0 &&
             this.checkVisibility({ opacityProperty: true, visibilityProperty: true });`,
        );
      case "GET /computedrole":
        return (await this.accessible(element)).role ?? "none";
      case "GET /computedlabel":
        return (await this.accessible(element)).label ?? "";
      case "POST /click":
        return this.#click(element);
      case "POST /clear":
        return this.on(
          element,
          "this.focus(); this.select(); document.execCommand('delete');",
        );
      case "POST /value":
        await this.on(element, "this.focus();");
        for (const value of body.text) {
          await this.key(value, true);
          await this.key(value, false);
        }
        return this.handled();
      case "POST /actions":
        return this.#act(body.actions);
      default:
        throw new Error(`${method} ${path}: not answered by page.mjs`);
    }
  }

  /** What `script` returns, run with the element as `this`. */
  async on(element, script, ...args) {
    return (await this.apply(element, script, args, true)).value;
  }

  async window() {
    return (await this.call("Runtime.evaluate", { expression: "globalThis" }))
      .result.objectId;
  }

  async #run(script, args) {
    const found = await this.apply(
      await this.window(),
      script,
      args.map((value) =>
        value?.[ELEMENT] === undefined
          ? { value }
          : { objectId: value[ELEMENT] },
      ),
      false,
    );
    if (found.subtype === "node") return { [ELEMENT]: found.objectId };
    if (found.objectId === undefined) return found.value;
    return this.on(found.objectId, "return this;");
  }

  async #search(scope, selector) {
    const list = await this.apply(
      scope ?? (await this.window()),
      "return [...(this.document ?? this).querySelectorAll(arguments[0])];",
      [{ value: selector }],
      false,
    );
    return (await this.members(list.objectId))
      .filter(({ name }) => /^\d+$/.test(name))
      .map(({ value }) => ({ [ELEMENT]: value.objectId }));
  }

  async #click(element) {
    const spot = await this.on(
      element,
      `const { x, y, width, height } = this.getBoundingClientRect();
       const spot = { x: x + width / 2, y: y + height / 2 };
       const top = document.elementFromPoint(spot.x, spot.y);
       return this.contains(top) ? spot : undefined;`,
    );
    if (spot === undefined) {
      throw new Error("something else is where the click would go");
    }
    await this.point("move", spot, 0);
    await this.point("down", spot, 1);
    await this.point("up", spot, 1);
    await this.handled();
  }

  async #act(sources) {
    for (const { actions } of sources) {
      let clicks = 0;
      for (const { type, value, x, y } of actions) {
        if (type === "keyDown" || type === "keyUp") {
          await this.key(value, type === "keyDown");
        } else if (type === "pointerMove") {
          this.#pointer = { x, y };
          await this.point("move", this.#pointer, 0);
        } else if (type === "pointerDown") {
          clicks += 1;
          await this.point("down", this.#pointer, clicks);
        } else {
          await this.point("up", this.#pointer, clicks);
        }
      }
    }
    await this.handled();
  }
}
