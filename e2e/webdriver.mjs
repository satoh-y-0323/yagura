// The part of the W3C WebDriver protocol the tests use, spoken directly, so the E2E needs no package
// of its own.
import { randomInt } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";

/** The name under which the protocol passes an element. */
export const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";
const POLL_MS = 100;

export const KEYS = {
  enter: "\uE007",
  control: "\uE009",
  shift: "\uE008",
  meta: "\uE03D",
  tab: "\uE004",
  escape: "\uE00C",
  up: "\uE013",
  down: "\uE015",
  left: "\uE012",
  right: "\uE014",
  f10: "\uE03A",
};

/** A colour nothing else on the screen has. */
export function randomColour() {
  return [randomInt(200, 256), randomInt(0, 40), randomInt(120, 256)];
}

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

/** Sends one command to the WebDriver server at `base`, and returns its answer. */
export async function request(base, method, path, body) {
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

/**
 * The elements that can have a role without saying so in a `role` attribute. This only narrows the
 * search: the driver says which role and name each one really has.
 */
const CANDIDATES = {
  article: "article",
  button: "button",
  checkbox: "input",
  complementary: "aside",
  dialog: "dialog",
  heading: "h1, h2, h3",
  main: "main",
  navigation: "nav",
  radio: "input",
  region: "section",
  textbox: "input, textarea",
};

/**
 * Page script: a function that tells the box of something from the corner of what is laid out. The
 * page itself scrolls on a screen lower than that, which moves nothing on it.
 */
export const PLACE_OF = `const placeOf = ({ left, top, right, bottom }) => {
  const corner = document.querySelector("main").getBoundingClientRect();
  // Scrolling leaves fractions that differ beyond what is drawn.
  const from = (start, at) => Math.round((at - start) * 100) / 100;
  return {
    left: from(corner.left, left),
    top: from(corner.top, top),
    right: from(corner.left, right),
    bottom: from(corner.top, bottom),
  };
};`;

/** Page script: a function that tells what `drawn` does of an element. */
const DRAWN_IN = `${PLACE_OF}
const drawnIn = (element) => {
  const found = [];
  const add = (node, text, { left, top, right, bottom, width }) => {
    const box = { left, top, right, bottom };
    for (let outer = node; outer !== null; outer = outer.parentElement) {
      const { clipPath, overflowX } = getComputedStyle(outer);
      if (clipPath === "inset(50%)") return;
      if (overflowX === "visible") continue;
      const edge = outer.getBoundingClientRect();
      box.left = Math.max(box.left, edge.left);
      box.top = Math.max(box.top, edge.top);
      box.right = Math.min(box.right, edge.right);
      box.bottom = Math.min(box.bottom, edge.bottom);
    }
    if (box.right <= box.left || box.bottom <= box.top) return;
    found.push({ text, box: placeOf(box), width });
  };
  const nodes = document.createTreeWalker(element, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  while (nodes.nextNode()) {
    const node = nodes.currentNode;
    const holder = node.parentElement;
    if (!holder.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    if (node.localName === "svg") add(node, "", node.getBoundingClientRect());
    if (node.nodeType !== Node.TEXT_NODE || node.data.trim() === "") continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    // Chromium lists a line it ends in an ellipsis twice: whole, then as far as it is drawn.
    const starts = new Set();
    for (const line of range.getClientRects()) {
      const start = line.left + " " + line.top;
      if (!starts.has(start)) add(holder, node.data.trim(), line);
      starts.add(start);
    }
  }
  return found;
};`;

/** The roles with two names in ARIA: the one a driver may answer, and the one the tests use. */
const SYNONYMS = { image: "img" };
/** A field that suggests values is a `combobox` to some web views, and a `textbox` to the others. */
const FIELD = "textbox";

/**
 * The part of the screen with that accessible role and name, as assistive technology is told them,
 * inside the part `within`. `name` is the whole name, a pattern, or left out for any.
 */
export function part(role, name, within) {
  return { role, name, within };
}

export function button(name, within) {
  return part("button", name, within);
}

function describe({ role, name, within }) {
  const own = name === undefined ? role : `${role} ${name}`;
  return within === undefined ? own : `${own} in ${describe(within)}`;
}

export class Session {
  /** `connection` is what the platform's `open` answered. */
  constructor(connection) {
    this.connection = connection;
  }

  /** Sends a command of the session. */
  send(method, path, body) {
    return this.connection.send(method, path, body);
  }

  /** Closes the application. */
  end() {
    return this.connection.end();
  }

  run(script, ...args) {
    return this.send("POST", "/execute/sync", { script, args });
  }

  /**
   * A screenshot, as PNG, that shows at least what the page holds now. The driver alone can answer
   * with a frame from before the last change, so a mark goes on top of the page and off again: once
   * a screenshot has shown it, the first one without it is of a later frame.
   */
  async screenshot() {
    const colour = randomColour();
    const mark = await this.run(
      `const [colour] = arguments;
       return (async () => {
         const passing = document.getAnimations().filter(
           ({ effect }) => effect.getComputedTiming().endTime !== Infinity,
         );
         await Promise.allSettled(passing.map(({ finished }) => finished));
         const mark = document.createElement("div");
         // Only a popover is drawn above an open dialog.
         mark.popover = "manual";
         mark.style.cssText =
           "position: fixed; inset: 0 auto auto 0; width: 16px; height: 16px; margin: 0; padding: 0; border: 0;";
         mark.style.backgroundColor = \`rgb(\${colour.join()})\`;
         document.body.append(mark);
         mark.showPopover();
         return mark;
       })();`,
      colour,
    );
    await waitFor(
      "the mark in a screenshot",
      async () => (await this.look(colour)).pixels > 0,
    );
    await this.run("arguments[0].remove()", mark);
    return waitFor("a screenshot without the mark", async () => {
      const png = await this.send("GET", "/screenshot");
      const { pixels } = await this.look(colour, png);
      return pixels === 0 && Buffer.from(png, "base64");
    });
  }

  /** The pixels of an area of the page as the screen shows them, to compare with another time's. */
  async picture({ x, y, width, height }) {
    const spot = await this.onScreen({ x, y });
    return this.run(
      `const [png, x, y, width, height] = arguments;
       return (async () => {
         const image = new Image();
         image.src = "data:image/png;base64," + png;
         await image.decode();
         const canvas = document.createElement("canvas");
         canvas.width = width;
         canvas.height = height;
         canvas.getContext("2d").drawImage(image, -x, -y);
         return canvas.toDataURL();
       })();`,
      await this.send("GET", "/screenshot"),
      ...[spot.x, spot.y, width, height].map(Math.round),
    );
  }

  /**
   * What the screen shows, read from the screenshot `png` or a new one: how many pixels have exactly the colour `rgb`,
   * and how bright all of them are on average, from 0 (black) to 1 (white).
   */
  async look(rgb = [], png = undefined) {
    // The page only decodes the image; none of its own elements is asked.
    return this.run(
      `const [png, rgb] = arguments;
       return (async () => {
         const image = new Image();
         image.src = "data:image/png;base64," + png;
         await image.decode();
         const canvas = document.createElement("canvas");
         canvas.width = image.width;
         canvas.height = image.height;
         const context = canvas.getContext("2d");
         context.drawImage(image, 0, 0);
         const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
         let pixels = 0;
         let sum = 0;
         for (let i = 0; i < data.length; i += 4) {
           const [r, g, b] = data.subarray(i, i + 3);
           if (r === rgb[0] && g === rgb[1] && b === rgb[2]) pixels += 1;
           sum += r + g + b;
         }
         return { pixels, brightness: sum / (data.length / 4) / 3 / 255 };
       })();`,
      png ?? (await this.send("GET", "/screenshot")),
      rgb,
    );
  }

  /**
   * The words the page shows in the part `wanted`, each with its contrast to what the screen shows
   * behind it, from 1 (none) to 21. Words of a control that cannot act now are left out, unless
   * `withUnavailable` asks for them.
   */
  async contrasts(wanted, { withUnavailable = false } = {}) {
    const element = await this.find(wanted);
    const png = (await this.screenshot()).toString("base64");
    return this.run(
      `const [element, png, withUnavailable] = arguments;
       return (async () => {
         const image = new Image();
         image.src = "data:image/png;base64," + png;
         await image.decode();
         const canvas = document.createElement("canvas");
         canvas.width = image.width;
         canvas.height = image.height;
         const context = canvas.getContext("2d", { willReadFrequently: true });
         context.drawImage(image, 0, 0);
         const scale = image.width / innerWidth;

         const luminance = (rgb) => {
           const [r, g, b] = rgb.map((value) => {
             const part = value / 255;
             return part <= 0.03928 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
           });
           return 0.2126 * r + 0.7152 * g + 0.0722 * b;
         };
         // Letters cover less than half of the box around them, so its commonest colour is the ground.
         const groundOf = ({ left, top, right, bottom }) => {
           // Beyond its edge the picture has no colour, which would be read as black.
           const [x, y] = [left, top].map((value) => Math.max(0, value));
           const width = Math.min(right, innerWidth) - x;
           const height = Math.min(bottom, innerHeight) - y;
           const box = [x, y, width, height].map((value) => Math.round(value * scale));
           const { data } = context.getImageData(...box);
           const counts = new Map();
           for (let i = 0; i < data.length; i += 4) {
             const colour = data.subarray(i, i + 3).join();
             counts.set(colour, (counts.get(colour) ?? 0) + 1);
           }
           const [[ground]] = [...counts].sort(([, a], [, b]) => b - a);
           return ground.split(",").map(Number);
         };

         const found = [];
         const texts = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
         while (texts.nextNode()) {
           const { data, parentElement } = texts.currentNode;
           const text = data.trim();
           if (text === "" || !parentElement.checkVisibility({ opacityProperty: true })) continue;
           if (!withUnavailable && parentElement.closest(":disabled, [aria-disabled='true']"))
             continue;
           const range = document.createRange();
           range.selectNodeContents(texts.currentNode);
           const box = range.getClientRects()[0];
           const middle = box && [box.x + box.width / 2, box.y + box.height / 2];
           // Scrolled away, cut off or covered.
           if (!middle || !parentElement.contains(document.elementFromPoint(...middle))) continue;
           const colour = getComputedStyle(parentElement).color.match(/[\\d.]+/g).slice(0, 3).map(Number);
           const [light, dark] = [colour, groundOf(box)].map(luminance).sort((a, b) => b - a);
           found.push({ text, contrast: (light + 0.05) / (dark + 0.05) });
         }
         return found;
       })();`,
      element,
      png,
      withUnavailable,
    );
  }

  /**
   * The marks the button `wanted` shows beside its icon or its word, which it draws first: the
   * `text` of each, whether it `hides` a piece of the icon or of the word, and whether all of it
   * `fits` -- its text inside the mark and the mark inside the page.
   */
  async marks(wanted) {
    return this.run(
      `const [face, ...others] = arguments[0].children;
       const icon = face.localName === "svg" ? face : face.querySelector("svg");
       const pieces = icon === null ? [face] : [...icon.children];
       const strokes = pieces.map((piece) => piece.getBoundingClientRect());
       // The page can be laid out larger than the application's window.
       const laidOut = document.querySelector("main").getBoundingClientRect();
       return others.filter((other) => other.checkVisibility()).map((mark) => {
         const box = mark.getBoundingClientRect();
         const range = document.createRange();
         range.selectNodeContents(mark);
         const inside = (inner, outer) =>
           inner.left >= outer.left && inner.right <= outer.right &&
           inner.top >= outer.top && inner.bottom <= outer.bottom;
         return {
           text: mark.textContent.trim(),
           hides: strokes.some((stroke) =>
             stroke.left < box.right && stroke.right > box.left &&
             stroke.top < box.bottom && stroke.bottom > box.top),
           fits: inside(box, laidOut) &&
             [...range.getClientRects()].every((piece) => inside(piece, box)),
         };
       });`,
      await this.find(wanted),
    );
  }

  /**
   * Lays the page out in `width` by `height`, as on a screen that small. The application asks its
   * window to be larger, so resizing the window could not get there.
   */
  async layOut(width, height) {
    await this.run(
      `const [width, height] = arguments;
       const { style } = document.querySelector("main");
       style.width = \`\${width}px\`;
       style.height = \`\${height}px\`;
       // What follows from a new size is drawn by the second frame.
       return new Promise((resolve) =>
         requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))));`,
      width,
      height,
    );
  }

  /** How many pixels of what the page shows stick out of its right edge. */
  sticksOut() {
    return this.run(
      `const main = document.querySelector("main");
       const { right } = main.getBoundingClientRect();
       // A part that is cut off by one around it does not stick out.
       const reach = (element, limit) => {
         const box = element.getBoundingClientRect();
         const clips = getComputedStyle(element).overflowX !== "visible";
         const own = Math.min(box.right, limit);
         return Math.max(own, ...[...element.children].map((child) => reach(child, clips ? own : limit)));
       };
       return Math.max(0, Math.round(reach(main, Infinity) - right));`,
    );
  }

  /** Where the part `wanted` is, from the corner of what is laid out. */
  async box(wanted) {
    return this.boxOf(await this.find(wanted));
  }

  /** The same for an element that has no role to find it by. */
  boxOf(element) {
    return this.run(
      `${PLACE_OF}
       const box = arguments[0].getBoundingClientRect();
       return { ...placeOf(box), width: box.width };`,
      element,
    );
  }

  /** Where on the screen a spot of what is laid out is, scrolled to if the screen ends before it. */
  onScreen({ x, y }) {
    return this.run(
      `const [x, y] = arguments;
       const spot = () => {
         const corner = document.querySelector("main").getBoundingClientRect();
         return { x: corner.left + x, y: corner.top + y };
       };
       const beyond = (at, size) => Math.min(at, Math.max(0, at - size + 1));
       const { x: left, y: top } = spot();
       scrollBy({
         left: beyond(left, document.documentElement.clientWidth),
         top: beyond(top, document.documentElement.clientHeight),
         behavior: "instant",
       });
       return spot();`,
      x,
      y,
    );
  }

  /**
   * The words and icons in the part `wanted`, each with the `box` that is left of it where a part
   * around it cuts it off, and the `width` it would have whole. An icon's `text` is empty. Words that
   * only a screen reader reads, clipped to nothing, are left out.
   */
  async drawn(wanted) {
    return this.run(
      `${DRAWN_IN}
       return drawnIn(arguments[0]);`,
      await this.find(wanted),
    );
  }

  /**
   * For every element that `selector` finds in the element `within`: its `box` and what is `drawn` in
   * it, by `drawn`, once it is scrolled into view. One step for all, however many there are.
   */
  drawnInEach(within, selector) {
    return this.run(
      `${DRAWN_IN}
       const [within, selector] = arguments;
       const sliding = document.getAnimations().map(({ finished }) => finished);
       return Promise.allSettled(sliding).then(() =>
         [...within.querySelectorAll(selector)].map((element) => {
           element.scrollIntoView({ block: "nearest", behavior: "instant" });
           return { box: placeOf(element.getBoundingClientRect()), drawn: drawnIn(element) };
         }));`,
      within,
      selector,
    );
  }

  /** Presses at one spot of what is laid out, moves by `dx` and `dy` and lets go. */
  async drag(spot, dx, dy = 0) {
    const { x, y } = await this.onScreen(spot);
    const move = (toX, toY) => ({
      type: "pointerMove",
      duration: 0,
      x: Math.round(toX),
      y: Math.round(toY),
    });
    await this.send("POST", "/actions", {
      actions: [
        {
          type: "pointer",
          id: "mouse",
          parameters: { pointerType: "mouse" },
          actions: [
            move(x, y),
            { type: "pointerDown", button: 0 },
            move(x + dx, y + dy),
            { type: "pointerUp", button: 0 },
          ],
        },
      ],
    });
  }

  ask(element, what) {
    return this.send("GET", `/element/${element[ELEMENT]}/${what}`);
  }

  /** The elements on screen that are `wanted`. */
  async shown(wanted) {
    const { role, name, within } = wanted;
    const query = {
      using: "css selector",
      value: [CANDIDATES[role] ?? [], `[role="${role}"]`].flat().join(", "),
    };
    const scopes =
      within === undefined
        ? [""]
        : (await this.shown(within)).map(
            (outer) => `/element/${outer[ELEMENT]}`,
          );
    const shown = [];
    for (const scope of scopes) {
      for (const found of await this.send("POST", `${scope}/elements`, query)) {
        const visible = await this.visiblePart(found);
        if (!(await this.ask(visible, "displayed"))) continue;
        const told = await this.ask(found, "computedrole");
        const isField = role === FIELD && told === "combobox";
        if (!isField && (SYNONYMS[told] ?? told) !== role) continue;
        const label = (await this.ask(found, "computedlabel")).trim();
        const matches =
          name instanceof RegExp
            ? name.test(label)
            : name === undefined || name === label;
        if (matches) shown.push(visible);
      }
    }
    return shown;
  }

  /** What there is to see and press of `element`: a choice may be drawn by its label alone. */
  visiblePart(element) {
    return this.run(
      `const [element] = arguments;
       return ["radio", "checkbox"].includes(element.type) ? element.closest("label") ?? element : element;`,
      element,
    );
  }

  /** Waits for the one element on screen that is `wanted`. */
  find(wanted) {
    return waitFor(describe(wanted), async () => {
      const shown = await this.shown(wanted);
      if (shown.length > 1) throw new Error(`${shown.length} elements match`);
      return shown[0];
    });
  }

  waitGone(wanted) {
    return waitFor(
      `no ${describe(wanted)}`,
      async () => (await this.shown(wanted)).length === 0,
    );
  }

  /** Finds the one element that is `wanted` and scrolls it into view, to act on it. */
  async reach(wanted) {
    const element = await this.find(wanted);
    // The driver scrolls the page only, not a list or a dialog that scrolls inside it. What slides
    // to its place can pass under something else, so that is over first.
    await this.run(
      `const [element] = arguments;
       element.scrollIntoView({ block: "nearest" });
       const sliding = document.getAnimations().map(({ finished }) => finished);
       return Promise.allSettled(sliding).then(() => true);`,
      element,
    );
    return `/element/${element[ELEMENT]}`;
  }

  async click(wanted) {
    await this.send("POST", `${await this.reach(wanted)}/click`, {});
  }

  async fill(wanted, text) {
    const path = await this.reach(wanted);
    await this.send("POST", `${path}/clear`, {});
    await this.send("POST", `${path}/value`, { text });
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

  /** Presses `key` and lets go once what it scrolls has moved: some web views scroll while it is held. */
  async hold(key) {
    await this.keys([down(key)]);
    await this.run(
      `return new Promise((resolve) =>
         requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))));`,
    );
    await this.keys([up(key)]);
  }

  keys(actions) {
    return this.send("POST", "/actions", {
      actions: [{ type: "key", id: "keyboard", actions }],
    });
  }

  /** Clicks `count` times at `x`, `y` of what is laid out. */
  async clickAt(x, y, count = 1) {
    const spot = await this.onScreen({ x, y });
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
              x: Math.round(spot.x),
              y: Math.round(spot.y),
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
