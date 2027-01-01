// Drives the built yagura through its screen. Each test has an application and data of its own.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join } from "node:path";
import { test } from "node:test";

import { frame, row, withApp } from "./app.mjs";
import { platform } from "./platform.mjs";
import {
  KEYS,
  PLACE_OF,
  button,
  part,
  randomColour,
  waitFor,
} from "./webdriver.mjs";

const { CLIPBOARD_KEYS, isRunning } = platform;

const SIDEBAR = part("complementary", "");

const token = () => `t${randomBytes(6).toString("hex")}`;

function contents(path) {
  return existsSync(path) ? readFileSync(path, "utf8") : "";
}

/** The complete lines of a file. */
function lines(path) {
  return contents(path).split("\n").slice(0, -1);
}

/**
 * The command of a window that runs `recorder.mjs` showing `text`, the files it writes, and the
 * colour of the bar it shows below each line it was sent.
 */
function recorder(app, text) {
  const id = token();
  const starts = join(app.home, `${id}-starts`);
  const received = join(app.home, `${id}-received`);
  const answer = randomColour();
  const command = app.program(
    "recorder.mjs",
    starts,
    received,
    paint(answer),
    text,
  );
  return { command, starts, received, answer };
}

/** Whether two boxes share more than an edge. */
function overlap(one, other) {
  return (
    Math.min(one.right, other.right) - Math.max(one.left, other.left) > 1 &&
    Math.min(one.bottom, other.bottom) - Math.max(one.top, other.top) > 1
  );
}

function middleOf({ left, top, right, bottom }) {
  return [(left + right) / 2, (top + bottom) / 2];
}

/** Whether nothing around what `drawn` found cuts it off sideways. */
function isWhole({ box, width }) {
  return box.right - box.left > width - 1;
}

/** Chooses `item` in the menu that the header of the window called `name` opens. */
async function chooseInMenu(page, name, item) {
  await page.click(button("Window menu", frame(name)));
  await page.click(part("menuitem", item));
}

/**
 * Shows the window called `name` by its row in the list. The row moves when the state of a window
 * changes, and a click can miss it then, so it is clicked until the list has it as the current one.
 */
async function showWindow(page, name) {
  await waitFor(`the window ${name} to be the current one`, async () => {
    await page.click(row(name));
    const said = await page.run(
      "return arguments[0].ariaCurrent",
      await page.find(row(name)),
    );
    return said === "true";
  });
  await page.find(frame(name));
}

/** Has the windows float side by side, where the user moves them. */
async function arrangeFreely(page) {
  await page.click(button("View: Focus", SIDEBAR));
  await page.click(part("menuitemradio", "Arrange freely"));
}

/** Presses the shortcut that goes to what is asked, else to the header, and back. */
const toHeader = (page) =>
  page.chord([...new Set([...CLIPBOARD_KEYS, KEYS.shift])], "h");

/** Whether the focus is on `wanted` or in it. */
async function holdsFocus(page, wanted) {
  return page.run(
    "return arguments[0].contains(document.activeElement);",
    await page.find(wanted),
  );
}

/** Opens a window that runs until the function returned is called, and then ends as if it failed. */
async function openEnding(app, name) {
  const ends = join(app.home, `${token()}-ends`);
  const watch =
    "setInterval(() => { if (require('fs').existsSync(process.argv[1])) process.exit(3); }, 50)";
  const command = [process.execPath, "-e", watch, ends];
  await app.openWindow({ command, folder: app.project, name });
  return () => appendFileSync(ends, "");
}

/** Every window at once. */
const MAP = part("region", "All windows");

const paint = (colour) => `paint ${colour.join(";")}`;

test("the application starts and shows its main window", () =>
  withApp("startup", async ({ page }) => {
    assert.equal(await page.run("return document.readyState"), "complete");
    await page.find(button("Windows", part("navigation")));
  }));

/** What yagura says first, where it can say it. */
const LEAD = part("heading", "When a light comes on, it is your turn.");
/** The form for the first window, which is there while none is open, and what opens it. */
const START = part("region", "New window");
const OPEN_FIRST = button("Open window", START);
const CANNOT_START = part("heading", "Can't start the daemon");

test("without its daemon the application says why and what to do, and works as usual once a retry reaches one", () =>
  withApp(
    "no-daemon",
    async (app) => {
      const { page } = app;
      const reason = part("alert");
      const retry = button("Retry");
      const saysWhy = async () => {
        await page.find(CANNOT_START);
        await page.find(retry);
        const words = [
          ...(await page.contrasts(reason)),
          ...(await page.contrasts(retry)),
        ];
        assert.ok(
          words.some(({ text }) =>
            /^yagura-daemon, .* is missing .* Reinstall yagura/.test(text),
          ),
          "the reason is not on screen",
        );
        assert.deepEqual(await page.shown(OPEN_FIRST), []);
        assert.deepEqual(await page.shown(LEAD), []);
        return words;
      };
      await saysWhy();
      for (const theme of ["Light", "Dark"]) {
        await app.chooseTheme(theme);
        const words = await saysWhy();
        await app.capture(theme.toLowerCase());
        assert.deepEqual(
          words.filter(({ contrast }) => contrast < 4.5),
          [],
          `too faint in the ${theme} theme`,
        );
      }

      await page.click(retry);
      await saysWhy();

      app.installDaemon();
      await page.click(retry);
      await page.find(OPEN_FIRST);
      await app.connected();
      assert.deepEqual(await page.shown(CANNOT_START), []);
      assert.deepEqual(await page.shown(reason), []);
      assert.deepEqual(await page.shown(retry), []);
      await app.capture("reached");
      const { command, starts } = recorder(app, "ready");
      await app.openWindow({ command, folder: app.project, name: "late" });
      await waitFor("the program", () => lines(starts).length === 1);
    },
    { ownPrograms: true },
  ));

test("while its daemon does not answer the application says it is connecting, not that no window is open", () =>
  withApp(
    "silent-daemon",
    async (app) => {
      for (const theme of ["Light", "Dark"]) {
        await app.chooseTheme(theme);
        await app.quitGui();
        await app.start();
        await app.page.find(part("heading", "Connecting to the daemon…"));
        await app.page.find(LEAD);
        assert.deepEqual(await app.page.shown(OPEN_FIRST), []);
        await app.capture(theme.toLowerCase());
      }

      await app.page.find(CANNOT_START);
      const words = await app.page.contrasts(part("alert"));
      assert.ok(words.some(({ text }) => /didn't answer/.test(text)));
      await app.page.find(button("Retry"));
      await app.capture("gave-up");
    },
    {
      ownPrograms: true,
      // A program that starts and ends without ever serving the application.
      beforeStart: (app) =>
        app.installDaemon(platform.DAEMON.replace("daemon", "mcp")),
    },
  ));

test("a new window runs its command in the chosen folder and draws what it prints", () =>
  withApp("open", async (app) => {
    const { page } = app;
    await app.connected();
    const colour = randomColour();
    const { command, starts } = recorder(app, paint(colour));

    await app.openWindow({ command, folder: app.project, name: "painter" });

    await page.find(frame("painter"));
    await waitFor(
      "the folder the command ran in",
      () => lines(starts).length === 1,
    );
    assert.equal(lines(starts)[0].split(" ")[1], app.project);
    await app.painted(colour);
    await app.capture("drawn");
  }));

test("a CLI and a folder alone open a window, and the form for it is in view on the smallest screen", () => {
  const colour = randomColour();
  const files = {};
  return withApp(
    "new-window",
    async (app) => {
      const { page } = app;
      await app.connected();
      const form = part("dialog", "New window");
      const press = (key, modifiers = []) => page.chord(modifiers, key);
      const folders = ["docs", "web", "ios", "infra"].map((name) =>
        join(app.project, name),
      );
      const [ours, theirs] = ["ours", "theirs"].map((name) =>
        join(app.project, name, "api"),
      );
      for (const [index, folder] of [...folders, ours, theirs].entries()) {
        mkdirSync(folder, { recursive: true });
        const { command } = recorder(app, "ready");
        await app.openWindow({ command, folder, name: `window ${index}` });
      }

      const valueOf = async (field) =>
        page.run("return arguments[0].value", await page.find(field));
      const folder = part("textbox", "Folder", form);
      const isChecked = async (name) =>
        page.run(
          'return arguments[0].querySelector("input")?.checked ?? arguments[0].checked',
          await page.find(part("radio", name, form)),
        );
      /**
       * Gives the open form the room it has on a screen 800 by 568, which laying out the page does
       * not. Returns whether what is between its title and its buttons has to be scrolled.
       */
      const onSmallScreen = async () =>
        page.run(
          `const [dialog] = arguments;
           const { maxHeight } = getComputedStyle(dialog);
           dialog.style.maxHeight ||= 568 - (innerHeight - parseFloat(maxHeight)) + "px";
           const { width, height } = dialog.getBoundingClientRect();
           if (width > 800 || height > 568) throw new Error(width + " by " + height);
           return [...dialog.querySelectorAll("*")].some((part) =>
             getComputedStyle(part).overflowY === "auto" && part.scrollHeight > part.clientHeight);`,
          await page.find(form),
        );
      const NAMES = ["docs", "web", "ios", "infra", "ours", "theirs"];

      for (const theme of ["Light", "Dark"]) {
        await app.chooseTheme(theme);
        await page.click(button("New window", SIDEBAR));
        await page.click(part("radio", "Painter", form));
        assert.equal(await onSmallScreen(), false, "the form scrolls");
        const drawn = await page.drawn(form);
        for (const said of drawn) assert.ok(isWhole(said), `${said.text}: cut`);
        const words = wordsOf(drawn);
        for (const word of ["New window", "CLI", "Shell", "Painter", "Folder"])
          assert.ok(words.includes(word), `no ${word} in ${words}`);
        for (const word of ["More options", "Cancel", "Open"])
          assert.ok(words.includes(word), `no ${word} in ${words}`);
        // What cannot be found says so, and two folders of one name can be told apart.
        assert.ok(words.some((word) => /not found/.test(word)));
        for (const name of NAMES)
          assert.ok(
            words.some((word) => word.includes(name)),
            `no ${name} in ${words}`,
          );
        for (const hidden of ["Role", "Model", "Name", "Command"])
          assert.ok(!words.includes(hidden), `${hidden} is shown at first`);
        await areReadable(page, form, theme, { withUnavailable: true });
        await app.capture(theme.toLowerCase());
        await press(KEYS.escape);
        await page.waitGone(form);
        // Back where the form was opened from.
        await focusIsOn(page, /^New window$/);
      }

      // By the keyboard alone: the CLI is chosen, a folder is taken, and Enter opens.
      await press(KEYS.enter);
      await page.find(part("radio", "Painter", form));
      const tabTo = async (what) => {
        for (let presses = 0; presses < 20; presses += 1) {
          if (what.test(await focusedOn(page))) return;
          await press(KEYS.tab);
        }
        assert.fail(`Tab does not reach ${what}`);
      };
      await focusIsOn(page, /^$/);
      assert.ok(await isChecked("Painter"));
      await press(KEYS.right);
      await waitFor("the next CLI", () => isChecked("Shell"));
      await press(KEYS.left);
      await waitFor("the CLI before it", () => isChecked("Painter"));
      await tabTo(/ours/);
      // The whole place of a folder is told where the focus is. It repeats what the button says to
      // assistive technology, so it is hidden from that.
      await waitFor(
        "the whole place",
        async () =>
          (await page.run(
            `const shown = document.querySelector('[role="tooltip"]');
             return shown?.checkVisibility() ? shown.textContent.trim() : null`,
          )) === ours,
      );
      await app.capture("on-a-folder");
      await press(KEYS.enter);
      await waitFor("the folder", async () => (await valueOf(folder)) === ours);
      await tabTo(/^Open$/);
      await press(KEYS.enter);
      await page.waitGone(form);
      await page.find(row("Painter"));
      await waitFor("the program", () => lines(files.starts).length === 1);
      assert.equal(lines(files.starts)[0].split(" ")[1], ours);
      await app.painted(colour);
      await app.capture("opened");

      // The next time the form starts from both, with nothing said beside More options.
      const heading = async () =>
        wordsOf(await page.drawn(form)).filter((word) =>
          /^(More options|Model|Name|large|n+)$/.test(word),
        );
      await page.click(button("New window", SIDEBAR));
      await waitFor("the CLI of the last time", () => isChecked("Painter"));
      assert.equal(await valueOf(folder), ours);
      assert.deepEqual(await heading(), ["More options"]);

      // What is in it is told while it is folded, and its field comes up when that is refused.
      await app.unfoldOptions();
      const name = part("textbox", /^Name/, form);
      await page.fill(part("textbox", /^Model/, form), "large");
      await page.fill(name, "n".repeat(200));
      assert.equal(await onSmallScreen(), true, "nothing to scroll");
      const { top, bottom } = await page.box(form);
      for (const label of ["Cancel", "Open"]) {
        const box = await page.box(button(label, form));
        assert.ok(box.top > top && box.bottom < bottom, `${label} is away`);
      }
      await app.capture("unfolded");
      await press(KEYS.tab, [KEYS.shift]);
      await press(KEYS.tab, [KEYS.shift]);
      await focusIsOn(page, /^More options/);
      await press(KEYS.enter);
      await waitFor("the values beside it", async () =>
        (await heading()).includes("large"),
      );
      await app.capture("folded");
      await page.click(button("Open", form));
      await waitFor("the focus on the refused field", async () =>
        page.run(
          "return document.activeElement === arguments[0]",
          await page.find(name),
        ),
      );
      const reason = await page.box(part("alert", undefined, form));
      const buttons = await page.box(button("Open", form));
      assert.ok(reason.bottom <= buttons.top, "why is out of view");
      await app.capture("refused");

      // The daemon refuses the next one, and names the field too.
      const model = part("textbox", /^Model/, form);
      await page.fill(model, "two words");
      await page.fill(name, "large one");
      await press(KEYS.enter);
      await waitFor("the focus on what the daemon refused", async () =>
        page.run(
          "return document.activeElement === arguments[0]",
          await page.find(model),
        ),
      );
      await page.find(part("alert", undefined, form));
      await app.capture("refused-by-the-daemon");
      await page.fill(model, "large");
      await page.click(button("Open", form));
      await page.waitGone(form);
      await page.find(row("large one"));

      // The model that was used is there again, and is told without unfolding.
      await page.click(button("New window", SIDEBAR));
      await waitFor("the model of the last time", async () =>
        (await heading()).includes("large"),
      );
      await page.click(button("Close dialog", form));
      await page.waitGone(form);
    },
    {
      beforeStart: (app) => {
        const { command, ...rest } = recorder(app, paint(colour));
        Object.assign(files, rest);
        app.offer({
          painter: [
            'display_name = "Painter"',
            "[command]",
            `default = ${JSON.stringify(command)}`,
            "[model]",
            'args = ["--model", "{value}"]',
          ],
          zeppelin: [
            'display_name = "Zeppelin"',
            "[command]",
            `default = ${JSON.stringify([`missing-${token()}`])}`,
          ],
        });
      },
    },
  );
});

/**
 * The mark of yagura behind the first screen: the `box` it is in, from the corner of what is laid
 * out, and whether its lamp `isLit`, which the screen shows as a strong colour among grays. `null`
 * where it is not drawn. It is decoration, so it has no role to find it by: it is the largest one.
 */
async function watchtower(page) {
  const png = (await page.screenshot()).toString("base64");
  return page.run(
    `${PLACE_OF}
     const [png] = arguments;
     return (async () => {
       const area = (element) => {
         const { width, height } = element.getBoundingClientRect();
         return width * height;
       };
       const tower = [...document.querySelectorAll('main svg[aria-hidden="true"]')]
         .filter((picture) => picture.checkVisibility() && area(picture) > 100 * 100)
         .sort((one, other) => area(other) - area(one))[0];
       if (tower === undefined) return null;
       const image = new Image();
       image.src = "data:image/png;base64," + png;
       await image.decode();
       const canvas = document.createElement("canvas");
       canvas.width = image.width;
       canvas.height = image.height;
       const context = canvas.getContext("2d");
       context.drawImage(image, 0, 0);
       const scale = image.width / innerWidth;
       const lamp = tower.lastElementChild.getBoundingClientRect();
       const middle = [lamp.x + lamp.width / 2, lamp.y + lamp.height / 2];
       const [r, g, b] = context.getImageData(...middle.map((at) => Math.round(at * scale)), 1, 1).data;
       return {
         box: placeOf(tower.getBoundingClientRect()),
         isLit: Math.max(r, g, b) - Math.min(r, g, b) > 100,
         isPressed: tower.contains(document.elementFromPoint(...middle)),
       };
     })();`,
    png,
  );
}

test("the first window is opened with a CLI and a folder on the screen that says what yagura is for", () => {
  const colour = randomColour();
  const files = {};
  return withApp(
    "first-window",
    async (app) => {
      const { page } = app;
      const form = part("dialog", "New window");
      const press = (key, modifiers = []) => page.chord(modifiers, key);
      const folder = part("textbox", "Folder", START);
      const command = part("textbox", /^Command/, START);
      const reason = part("alert", undefined, START);
      const valueOf = async (field) =>
        page.run("return arguments[0].value", await page.find(field));
      const isChecked = async (name, within) =>
        page.run(
          'return arguments[0].querySelector("input")?.checked ?? arguments[0].checked',
          await page.find(part("radio", name, within)),
        );
      const isOn = (field) =>
        waitFor("the focus on it", () => holdsFocus(page, field));
      const tabTo = async (what) => {
        for (let presses = 0; presses < 40; presses += 1) {
          if (what.test(await focusedOn(page))) return;
          await press(KEYS.tab);
        }
        assert.fail(`Tab does not reach ${what}`);
      };
      const opened = () => lines(files.starts).length;
      const ours = join(app.project, "ours");
      mkdirSync(ours);

      // It takes no key: what was being typed when it came up opens nothing.
      await page.find(OPEN_FIRST);
      const isOnNothing = () =>
        page.run("return document.activeElement === document.body");
      assert.ok(await isOnNothing(), "the screen took the focus");
      await page.type(`typed ${KEYS.enter} `);
      assert.ok(await isOnNothing(), "a key moved the focus");

      for (const theme of ["Light", "Dark"]) {
        await app.chooseTheme(theme);
        await page.find(LEAD);
        const words = wordsOf(await page.drawn(START));
        for (const word of ["CLI", "Painter", "Shell", "Zeppelin", "Folder"])
          assert.ok(words.includes(word), `no ${word} in ${words}`);
        for (const word of ["not found", "More options…", "Commands"])
          assert.ok(words.includes(word), `no ${word} in ${words}`);
        assert.ok(!words.some((word) => /^Command \(/.test(word)), "a command");
        await areReadable(page, part("main"), theme);
        await areReadable(page, START, theme, { withUnavailable: true });
        await app.capture(theme.toLowerCase());
        // On a screen as low as the form the light behind it reaches the words on top.
        await page.layOut(1200, 440);
        await areReadable(page, part("main"), theme);
        await app.capture(`low-${theme.toLowerCase()}`);
        await page.layOut(1200, 600);
      }

      // By the keyboard alone, a refused folder is told under its field and stays in it.
      await tabTo(/^$/);
      assert.ok(await isChecked("Painter", START));
      await press(KEYS.right);
      await waitFor("the next CLI", () => isChecked("Shell", START));
      await press(KEYS.right);
      await waitFor("the last choice", () =>
        isChecked("Custom command", START),
      );
      const [asked, below] = [await page.box(command), await page.box(folder)];
      assert.ok(asked.bottom < below.top, "the command is not above the folder");
      await tabTo(/^Open window$/);
      await press(KEYS.enter);
      await isOn(command);
      await page.find(reason);
      await app.capture("no-command");
      await press(KEYS.tab, [KEYS.shift]);
      await press(KEYS.left);
      await press(KEYS.left);
      await waitFor("the first CLI", () => isChecked("Painter", START));
      assert.deepEqual(await page.shown(command), []);

      const missing = join(app.project, "missing");
      await page.fill(folder, missing);
      await press(KEYS.enter);
      await page.find(reason);
      await isOn(folder);
      assert.equal(await valueOf(folder), missing);
      const [field, why] = [await page.box(folder), await page.box(reason)];
      assert.ok(why.top >= field.bottom, "why is not under the folder");
      await areReadable(page, START, "Dark");
      await app.capture("refused");

      // Who has gone elsewhere before the answer stays there. Both in one go, so no answer is between.
      const elsewhere = button("Chat", SIDEBAR);
      await page.run(
        "arguments[0].click(); arguments[1].focus();",
        await page.find(OPEN_FIRST),
        await page.find(elsewhere),
      );
      await page.find(reason);
      assert.ok(await holdsFocus(page, elsewhere), "the answer took the focus");

      // The dialog starts from what is chosen here, and gives the focus back.
      await page.click(part("radio", "Custom command", START));
      await page.fill(command, "one token");
      await page.fill(folder, ours);
      await tabTo(/^More options…$/);
      await press(KEYS.enter);
      await page.find(form);
      assert.ok(await isChecked("Custom command", form));
      assert.equal(
        await valueOf(part("textbox", /^Command/, form)),
        "one token",
      );
      assert.equal(await valueOf(part("textbox", "Folder", form)), ours);
      await app.capture("more-options");
      await page.fill(part("textbox", "Folder", form), missing);
      await press(KEYS.escape);
      await page.waitGone(form);
      await focusIsOn(page, /^More options…$/);
      assert.equal(await valueOf(folder), ours);
      assert.equal(await valueOf(command), "one token");

      // However often it is pressed, one window opens, and the keyboard is in it.
      await page.click(part("radio", "Painter", START));
      const { left, top, right, bottom } = await page.box(OPEN_FIRST);
      await page.clickAt((left + right) / 2, (top + bottom) / 2, 3);
      await page.find(row("Painter"));
      await waitFor("the program", () => opened() > 0);
      assert.equal(lines(files.starts)[0].split(" ")[1], ours);
      await app.painted(colour);
      await page.waitGone(START);
      await page.type(`hello${KEYS.enter}`);
      await waitFor("the typing", () => /hello/.test(contents(files.received)));
      assert.equal(opened(), 1);
      await app.capture("opened");

      // Once the last window is closed the screen is back on both, and still takes no key. A model of
      // the last time goes along, here one that is refused by now.
      await page.run(
        `const [key, model] = arguments;
         const last = JSON.parse(localStorage.getItem(key));
         last.options.painter.model = model;
         localStorage.setItem(key, JSON.stringify(last));`,
        "yagura.profile-last-used",
        "two words",
      );
      await chooseInMenu(page, "Painter", "Close…");
      await page.click(
        button("Close window", part("dialog", "Close “Painter”?")),
      );
      await page.find(OPEN_FIRST);
      await waitFor("the CLI of the last time", () =>
        isChecked("Painter", START),
      );
      assert.equal(await valueOf(folder), ours);
      await page.type(`${KEYS.enter} ${KEYS.enter}`);
      await tabTo(/^Open window$/);
      assert.equal(opened(), 1);
      const told = wordsOf(await page.drawn(START));
      assert.ok(told.includes("two words"), `no model in ${told}`);
      await press(KEYS.enter);
      await page.find(reason);
      await focusIsOn(page, /^More options…$/);
      await app.capture("refused-model");
      await press(KEYS.enter);
      await page.find(form);
      await app.unfoldOptions();
      const model = part("textbox", /^Model/, form);
      assert.equal(await valueOf(model), "two words");
      await page.fill(model, "large");
      await page.click(button("Open", form));
      await page.waitGone(form);
      await page.find(row("Painter"));
      await waitFor("the program again", () => opened() === 2);

      // The windows of the last session come first, and all it takes to open one fits a small screen.
      await app.loseEverything();
      await app.start();
      const choose = button("Choose windows…", START);
      await app.page.find(choose);
      await app.page.find(OPEN_FIRST);
      for (const theme of ["Light", "Dark"]) {
        await app.chooseTheme(theme);
        await app.page.layOut(800, 568);
        const [lead, offer, open] = [
          await app.page.box(LEAD),
          await app.page.box(choose),
          await app.page.box(OPEN_FIRST),
        ];
        assert.ok(lead.top >= 0 && lead.bottom < offer.top, "the order");
        assert.ok(offer.bottom < open.top, "the order");
        assert.ok(open.bottom <= 568, `Open window ends at ${open.bottom}`);
        await app.capture(`small-${theme.toLowerCase()}`);
      }
      const drawnWhole = async () => {
        assert.equal(await app.page.sticksOut(), 0);
        for (const said of [
          ...(await app.page.drawn(LEAD)),
          ...(await app.page.drawn(START)),
        ])
          assert.ok(isWhole(said), `${said.text}: cut`);
      };
      await drawnWhole();
      await app.page.click(button("Chat", SIDEBAR));
      await app.page.find(part("complementary", "Chat"));
      await drawnWhole();
      await app.capture("small-beside-chat");
      await app.page.layOut(800, 400);
      await app.page.click(OPEN_FIRST);
      await app.page.find(frame("Painter"));
      await waitFor("the program once more", () => opened() === 3);
    },
    {
      beforeStart: (app) => {
        const { command, ...rest } = recorder(app, paint(colour));
        Object.assign(files, rest);
        app.offer({
          painter: [
            'display_name = "Painter"',
            "[command]",
            `default = ${JSON.stringify(command)}`,
            "[model]",
            'args = ["--model", "{value}"]',
          ],
          zeppelin: [
            'display_name = "Zeppelin"',
            "[command]",
            `default = ${JSON.stringify([`missing-${token()}`])}`,
          ],
        });
      },
    },
  );
});

test("the lamp behind the first screen is lit only while a window can be opened, and changes without moving where the system asks for less motion", () =>
  withApp(
    "watchtower",
    async (app) => {
      const { page } = app;
      const lamp = async (isLit, step) => {
        await waitFor(`the lamp ${isLit ? "on" : "off"}`, async () => {
          const tower = await watchtower(page);
          return tower !== null && tower.isLit === isLit;
        });
        const { isPressed } = await watchtower(page);
        assert.ok(!isPressed, "the tower takes a press");
        await app.capture(step);
      };
      await page.run(
        `globalThis.moving = 0;
         const look = () => {
           globalThis.moving = Math.max(globalThis.moving, document.getAnimations().length);
           requestAnimationFrame(look);
         };
         look();`,
      );
      await page.find(CANNOT_START);
      await lamp(false, "no-daemon");

      app.installDaemon();
      await page.click(button("Retry"));
      await page.find(OPEN_FIRST);
      await lamp(true, "ready");

      // It is behind nothing that is said or pressed, at any size it is drawn in.
      let drawn = 0;
      for (const [width, height] of [
        [1200, 760],
        [1100, 600],
        [1000, 700],
        [800, 568],
      ]) {
        await page.layOut(width, height);
        const tower = await watchtower(page);
        if (tower === null) continue;
        drawn += 1;
        for (const { text, box } of [
          ...(await page.drawn(LEAD)),
          ...(await page.drawn(START)),
        ])
          assert.ok(!overlap(tower.box, box), `the tower is behind ${text}`);
        assert.ok(tower.box.right <= width && tower.box.bottom <= height);
      }
      assert.ok(drawn > 0, "the tower is never drawn");
      await page.layOut(1200, 600);

      const end = await openEnding(app, "short");
      end();
      const card = part("region", /short.*exited/);
      await page.find(card);
      assert.deepEqual(await page.shown(OPEN_FIRST), []);
      assert.deepEqual(await page.shown(LEAD), []);
      await page.find(button(/^New window/, card));
      await lamp(false, "ended");
      assert.equal(await page.run("return globalThis.moving"), 0);
    },
    { ownPrograms: true, reducedMotion: true },
  ));

test("text typed into a window and text copied from it reach its program, and its answer the screen", () =>
  withApp(
    "input",
    async (app) => {
      const { page } = app;
      await app.connected();
      const shownText = token();
      const typed = `typed ${token()}`;
      const { command, starts, received, answer } = recorder(app, shownText);
      await app.openWindow({ command, folder: app.project, name: "listener" });
      await waitFor("the program", () => lines(starts).length === 1);

      await app.clickTerminal("listener");
      await page.type(typed + KEYS.enter);
      await waitFor("the typed line", () => lines(received).length === 1);
      assert.deepEqual(lines(received), [typed]);
      await app.painted(answer);

      const unselected = await app.pictureOfFirstLine("listener");
      const isSelected = async () =>
        (await app.pictureOfFirstLine("listener")) !== unselected;
      await app.clickTerminal("listener", 2);
      await waitFor("the selection", isSelected);
      await app.capture("selected");
      // The clipboard is written and read in the background, so each key waits for the one before: a
      // finished copy clears the selection, and a finished paste has reached the program.
      await page.chord(CLIPBOARD_KEYS, "c");
      await waitFor("the copy", async () => !(await isSelected()));
      await page.chord(CLIPBOARD_KEYS, "v");
      await waitFor("the paste", () => contents(received).endsWith(shownText));
      await page.type(KEYS.enter);
      await waitFor("the pasted line", () => lines(received).length === 2);
      assert.deepEqual(lines(received), [typed, shownText]);

      const colour = randomColour();
      await page.type(paint(colour) + KEYS.enter);
      await app.painted(colour);
      await app.capture("answered");
    },
    { ownClipboard: true },
  ));

/** Holds the next input the page sends until the function returned is called, as a busy machine can. */
async function holdNextInput(page) {
  await page.run(
    `const { fetch } = window;
     window.fetch = async (...request) => {
       if (String(request[0]).endsWith("/send_window_input")) {
         window.fetch = fetch;
         await new Promise((resolve) => {
           window.sendHeldInput = resolve;
         });
       }
       return fetch(...request);
     };`,
  );
  return () => page.run("window.sendHeldInput();");
}

test("what is typed and pasted into a window reaches its program in that order also when the first of it is late, and other windows do not wait", () =>
  withApp(
    "order",
    async (app) => {
      const { page } = app;
      await app.connected();
      const other = recorder(app, "ready");
      await app.openWindow({
        command: other.command,
        folder: app.project,
        name: "other",
      });
      const shownText = token();
      const late = recorder(app, shownText);
      await app.openWindow({
        command: late.command,
        folder: app.project,
        name: "late",
      });
      await waitFor("the programs", () =>
        [other, late].every(({ starts }) => lines(starts).length === 1),
      );

      // Something to paste.
      const unselected = await app.pictureOfFirstLine("late");
      const isSelected = async () =>
        (await app.pictureOfFirstLine("late")) !== unselected;
      await app.clickTerminal("late", 2);
      await waitFor("the selection", isSelected);
      await page.chord(CLIPBOARD_KEYS, "c");
      await waitFor("the copy", async () => !(await isSelected()));

      const sendHeld = await holdNextInput(page);
      await page.type("first ");
      await page.chord(CLIPBOARD_KEYS, "v");
      await page.type(` last${KEYS.enter}`);

      await showWindow(page, "other");
      await app.clickTerminal("other");
      const typed = token();
      await page.type(typed + KEYS.enter);
      await waitFor(
        "the line of the other window",
        () => lines(other.received).length === 1,
      );
      assert.deepEqual(lines(other.received), [typed]);

      await sendHeld();
      const wanted = `first ${shownText} last\n`;
      await waitFor(
        "all that was typed and pasted",
        () => contents(late.received).length === wanted.length,
      );
      assert.equal(contents(late.received), wanted);
      await showWindow(page, "late");
      await app.painted(late.answer);
      await app.capture("in-order");
    },
    { ownClipboard: true },
  ));

test("a renamed window keeps its name and keeps running while the application is closed", () =>
  withApp("rename", async (app) => {
    await app.connected();
    const { command, starts, received, answer } = recorder(app, "ready");
    await app.openWindow({ command, folder: app.project, name: "before" });
    await waitFor("the program", () => lines(starts).length === 1);

    await app.page.click(button("Window menu", frame("before")));
    await app.page.click(part("menuitem", "Rename…"));
    const dialog = part("dialog", "Rename window");
    await app.page.fill(part("textbox", undefined, dialog), "after");
    await app.page.click(button("Rename", dialog));
    await app.page.find(row("after"));
    await app.page.find(frame("after"));
    await app.page.waitGone(row("before"));
    await app.capture("renamed");

    await app.quitGui();
    assert.ok(
      isRunning(Number(lines(starts)[0].split(" ")[0])),
      "the program ended with the GUI",
    );
    await app.start();

    await app.page.find(row("after"));
    await app.clickTerminal("after");
    const typed = token();
    await app.page.type(typed + KEYS.enter);
    await waitFor(
      "the line typed after the restart",
      () => lines(received).length === 1,
    );
    assert.deepEqual(lines(received), [typed]);
    assert.equal(lines(starts).length, 1, "the program was started again");
    await app.painted(answer);
  }));

test("the page knows since when a window waits and what for, also after it was closed and opened", () =>
  withApp("waiting", async (app) => {
    await app.connected();
    const orders = join(app.home, "orders");
    const order = (...said) =>
      appendFileSync(orders, `${JSON.stringify(said)}\n`);
    const told = (what, wanted) =>
      waitFor(what, async () => {
        const now = await app.told("asker");
        return wanted(now) && now;
      });
    // How far a correction of the clock may have moved it since the test took `before`, besides
    // the tick by which two programs can read it apart.
    const shift = () => Date.now() - performance.now();
    const shiftBefore = shift();
    const inOrder = (...times) => {
      const slack = Math.abs(shift() - shiftBefore) + 20;
      for (const [index, time] of times.slice(1).entries())
        assert.ok(times[index] <= time + slack, `${times} within ${slack} ms`);
    };
    const before = Date.now();
    await app.openWindow({
      command: app.program("hooked.mjs", orders),
      folder: app.project,
      name: "asker",
      detection: "claude-code",
    });
    const { command } = recorder(app, "ready");
    await app.openWindow({ command, folder: app.project, name: "silent" });

    const tests = { tool_name: "Bash", tool_input: { command: "npm test" } };
    order("Working\u2026 (esc to interrupt)", "PreToolUse", tests);
    const works = await told("what it does", ({ kind }) => kind === "does");
    assert.equal(works.status, "running");
    assert.equal(works.text, "Bash: npm test");

    order("Do you want to go on?", "PermissionRequest", {
      tool_name: "Bash",
      tool_input: { command: "rm -r\n build" },
    });
    const asks = await told("what it asks", ({ kind }) => kind === "asks");
    assert.equal(asks.status, "waiting_approval");
    assert.equal(asks.text, "Bash: rm -r build");
    inOrder(before, works.since, asks.since, Date.now());
    inOrder(works.since, asks.asked, Date.now());
    const silent = await app.told("silent");
    assert.equal(silent.kind, "none", "a program without hooks said something");
    assert.equal(silent.text, undefined);
    await app.capture("asked");

    await app.quitGui();
    await app.start();
    await app.page.find(row("asker"));
    assert.deepEqual(await app.told("asker"), asks);

    // The program goes on without saying what with.
    order("Working\u2026 (esc to interrupt)", "PostToolUse", tests);
    const goesOn = await told("it to go on", (now) => now.status === "running");
    assert.equal(goesOn.kind, "none", "the answered question is still told");
    inOrder(asks.since, goesOn.since);
    assert.notEqual(goesOn.since, asks.since);
  }));

test("the page knows that the place of a window's transcript is known, and is never told the place", () =>
  withApp("transcript", async (app) => {
    await app.connected();
    const orders = join(app.home, "orders");
    const calls = join(app.home, "calls");
    const named = token();
    await app.openWindow({
      command: app.program("hooked.mjs", orders),
      folder: app.project,
      name: "keeper",
      detection: "claude-code",
    });
    await app.openWindow({
      command: app.caller(calls),
      folder: app.project,
      name: "asker",
    });
    /** All the page is told about its windows, and the facts of the window `name`. */
    const windows = async () => {
      const answer = await app.page.run(
        `return globalThis.__TAURI_INTERNALS__.invoke("list_windows");`,
      );
      assert.ok(!JSON.stringify(answer).includes(named), "the place is told");
      return (name) => answer.find((window) => window.name === name);
    };
    const known = () =>
      waitFor("the place to be known", async () => {
        const of = await windows();
        return of("keeper").transcript_known === true && of;
      });
    assert.equal((await windows())("keeper").transcript_known, false);

    const input = { transcript_path: join(app.home, `${named}.jsonl`) };
    appendFileSync(
      orders,
      `${JSON.stringify(["Working\u2026 (esc to interrupt)", "UserPromptSubmit", input])}\n`,
    );
    const of = await known();
    assert.equal(of("asker").transcript_known, false);
    await waitFor(
      "the rest of the hook",
      async () => (await app.told("keeper")).status === "running",
    );
    assert.ok(!existsSync(input.transcript_path), "the file was made");

    const told = JSON.stringify(await userOf(calls)("list_windows", {}));
    assert.ok(told.includes("keeper"), told);
    assert.ok(!told.includes(named) && !told.includes("transcript"), told);

    await app.quitGui();
    await app.start();
    await app.page.find(row("keeper"));
    await known();
    const shown = await app.page.run("return document.body.innerText;");
    assert.ok(shown.includes("keeper"), shown);
    assert.ok(!shown.includes(named), shown);
    await app.capture("known");
  }));

test("a window that waits for an answer says so in other words than one that waits for a permission", () =>
  withApp("needs-answer", async (app) => {
    const { page } = app;
    await app.connected();
    await page.layOut(1200, 600);
    const opened = async (name, profile) => {
      const orders = join(app.home, `${name}-orders`);
      await app.openWindow({
        command: app.program("hooked.mjs", orders, profile),
        folder: app.project,
        name,
        detection: profile,
      });
      return (...said) => appendFileSync(orders, `${JSON.stringify(said)}\n`);
    };
    const isListed = (name, status) =>
      waitFor(`${name} to be listed with “${status}”`, async () => {
        const found = (await listed(page)).find((one) => one.name === name);
        if (found?.status === status) return true;
        throw new Error(`it is listed with “${found?.status}”`);
      });
    // The list and the header say it in the same words, and the state stays one.
    const waits = async (name, words, step) => {
      await isListed(name, words);
      assert.equal((await app.told(name)).status, "waiting_approval");
      const said = wordsOf(await page.drawn(header(name)));
      assert.ok(said.includes(words), `the header says ${said.join("; ")}`);
      await app.capture(step);
    };
    const isOnMap = async (name, words, step) => {
      await page.click(button("See all windows", frame(name)));
      await page.find(button(`${name}, ${words}`, MAP));
      await app.capture(`${step}-map`);
      await page.click(button(`${name}, ${words}`, MAP));
      await page.find(frame(name));
    };
    const WORKING = "Working (esc to interrupt)";
    const using = (tool_name) => ({ tool_name, tool_input: {} });

    const claude = await opened("claude", "claude-code");
    const dialog = "Do you want to proceed?\n\u276f 1. Yes\n  2. No";
    const goesOn = async () => {
      claude(WORKING, "PostToolUse", using("Bash"));
      await isListed("claude", "Running");
    };
    claude(dialog, "PermissionRequest", using("Bash"));
    await waits("claude", "Needs approval", "claude-permission");
    await isOnMap("claude", "Needs approval", "claude-permission");
    await goesOn();
    claude(dialog, "PermissionRequest", using("AskUserQuestion"));
    await waits("claude", "Needs answer", "claude-question");
    await isOnMap("claude", "Needs answer", "claude-question");
    await goesOn();
    // Nothing tells what this one is for, and the question before it does not either.
    claude(dialog);
    await waits("claude", "Needs approval", "claude-untold");
    await goesOn();
    claude(dialog, "PermissionRequest", using("ExitPlanMode"));
    await waits("claude", "Needs approval", "claude-plan");

    // Codex CLI says that it will ask while it still works, and shows the question after that.
    const codex = await opened("codex", "codex-cli");
    codex(WORKING, "PreToolUse", using("request_user_input"));
    await isListed("codex", "Running");
    codex("Which one?\n  1. This\n  2. That\n  enter to submit answer");
    await waits("codex", "Needs answer", "codex-question");
    // The search says it too, on the row and in what the row is called.
    const search = part("dialog", "Go to window");
    await page.click(button(/^Go to window…/, SIDEBAR));
    const found = await waitFor("codex in the search", async () =>
      page.run(
        `const [search] = arguments;
         const rows = [...search.querySelectorAll('[role="option"]')].map((option) => ({
           name: document.getElementById(option.getAttribute("aria-labelledby")).textContent,
           words: option.innerText.trim().split(/\\s*\\n\\s*/),
         }));
         return rows.find(({ words }) => words[0] === "codex");`,
        await page.find(search),
      ),
    );
    assert.match(found.name, /^codex, Needs answer, /);
    assert.ok(found.words.includes("Needs answer"), found.words.join("; "));
    await app.capture("codex-question-search");
    await page.chord([], KEYS.escape);
    await page.waitGone(search);
    codex(WORKING, "PostToolUse", using("request_user_input"));
    await isListed("codex", "Running");
    codex(
      "Allow this command?\n  Press enter to confirm or esc to cancel",
      "PermissionRequest",
      using("Bash"),
    );
    await waits("codex", "Needs approval", "codex-permission");
  }));

test("choosing a window in the list shows it, and typing goes to it alone", () =>
  withApp("switch", async (app) => {
    const { page } = app;
    await app.connected();
    const windows = ["first", "second"].map((name) => {
      const colour = randomColour();
      return { name, colour, ...recorder(app, paint(colour)) };
    });
    const [first, second] = windows;
    const isShown = async ({ name, colour }) => {
      await page.find(frame(name));
      await app.painted(colour);
    };
    for (const { name, command } of windows) {
      await app.openWindow({ command, folder: app.project, name });
    }
    await isShown(second);
    await app.capture("second-opened");

    for (const [chosen, other] of [
      [first, second],
      [second, first],
    ]) {
      // Once, as this is what the test is about.
      await page.click(row(chosen.name));

      await page.waitGone(frame(other.name));
      await isShown(chosen);
      assert.equal((await page.look(other.colour)).pixels, 0);
      await app.clickTerminal(chosen.name);
      await page.type(`for ${chosen.name}${KEYS.enter}`);
      await waitFor("the line", () => lines(chosen.received).length === 1);
      assert.deepEqual(lines(chosen.received), [`for ${chosen.name}`]);
      await app.painted(chosen.answer);
      await app.capture(`${chosen.name}-chosen`);
    }
    assert.deepEqual(lines(first.received), ["for first"]);
  }));

test("a window is found by what it does and gone to with the keyboard alone, and nothing moves where the system asks for less motion", () =>
  withApp(
    "search",
    async (app) => {
      const { page } = app;
      await app.connected();
      const { open, works, asks } = speakers(app);
      const search = part("dialog", "Go to window");
      const press = (key, modifiers = []) => page.chord(modifiers, key);
      const planned = `Migrate ${token()}`;
      await app.openWindow({
        command: app.agent({
          plan: planned,
          window: "helper",
          vendor: "claude-code",
        }),
        folder: app.project,
        name: "planner",
      });
      await page.find(row("helper"));
      for (const name of ["asker", "builder"]) {
        await open(name);
        await works(name, "npm test");
      }
      await works("builder", "cargo doc");
      // More than a line has room for.
      await asks("asker", `deploy ${"every service ".repeat(20)}`);
      const { command, starts, received } = recorder(app, "ready");
      await app.openWindow({ command, folder: app.project, name: "typist" });
      await waitFor("the program", () => lines(starts).length === 1);
      // The order of the list is compared, so the windows without work are idle first.
      await waitFor("the others to be idle", async () => {
        const rows = await listed(page);
        return rows.filter(({ status }) => status === "Idle").length === 3;
      });
      const { asked } = await app.told("asker");
      await stopClock(page, asked + 12 * 60_000);
      await page.run(
        `globalThis.moving = 0;
         const look = () => {
           globalThis.moving = Math.max(globalThis.moving, document.getAnimations().length);
           requestAnimationFrame(look);
         };
         look();`,
      );

      /** What each row of the search shows, top to bottom, and what of it is marked. */
      const found = async () =>
        page.run(
          `return [...arguments[0].querySelectorAll('[role="option"]')].map((option) => ({
             words: option.innerText.trim().split(/\\s*\\n\\s*/),
             marked: [...option.querySelectorAll("mark")].map((mark) => mark.textContent),
             isChosen: option.getAttribute("aria-selected") === "true",
           }));`,
          await page.find(search),
        );
      const names = async () => (await found()).map(({ words }) => words[0]);
      /** The mark of the window `name` in the list on the left and in the search: its shape and colors. */
      const marksOf = async (name) =>
        page.run(
          `const [search, name] = arguments;
           const rowIn = (rows) => [...rows].find((row) =>
             row.innerText.trim().split(/\\s*\\n\\s*/)[0] === name);
           const row = rowIn(document.querySelectorAll("aside li button[aria-labelledby]"));
           const option = rowIn(search.querySelectorAll('[role="option"]'));
           // A row of the list is lit as a whole, a row of the search only around its icon.
           return [[row, row], [option, option.querySelector("[data-look]")]].map(([within, lit]) => {
             const icon = within.querySelector("svg");
             return {
               shape: [...icon.children].map((line) => line.getAttribute("d") ?? line.outerHTML),
               colour: getComputedStyle(icon).color,
               fill: getComputedStyle(lit).backgroundColor,
             };
           });`,
          await page.find(search),
          name,
        );

      // With nothing typed: what waits first, and the order of the list on the left.
      for (const theme of ["Light", "Dark"]) {
        await app.chooseTheme(theme);
        const order = namesOf(await listed(page));
        assert.equal(order[0], "asker");
        assert.equal(order.length, 5);
        await page.click(button(/^Go to window…/, SIDEBAR));
        await waitFor("the rows", async () => (await names()).length === 5);
        assert.deepEqual(await names(), order);
        const rows = await page.drawnInEach(
          await page.find(search),
          '[role="option"]',
        );
        for (const { box, drawn } of rows) {
          const [first] = wordsOf(drawn);
          const said = drawn.filter(({ text }) => text !== "");
          const middles = said.map((each) => middleOf(each.box)[1]);
          assert.ok(
            Math.max(...middles) - Math.min(...middles) < 6,
            `${first} takes more than a line`,
          );
          for (const each of said)
            assert.ok(each.box.right <= box.right, `${each.text} sticks out`);
        }
        await waitFor("the time", async () =>
          (await found())[0].words.includes("12 min"),
        );
        const [asker] = await found();
        for (const word of [/deploy/, /^project$/])
          assert.ok(
            asker.words.some((text) => word.test(text)),
            `no ${word} in ${asker.words}`,
          );
        const typist = (await found()).find(
          ({ words }) => words[0] === "typist",
        );
        assert.ok(typist.words.includes("Current"));
        // However long it waits, its mark is the one it has in the list on the left.
        for (const minutes of [1, 5, 12]) {
          await stopClock(page, asked + minutes * 60_000);
          await waitFor("the time", async () =>
            (await found())[0].words.includes(`${minutes} min`),
          );
          const [inList, inSearch] = await marksOf("asker");
          assert.deepEqual(inSearch, inList, `${theme}, ${minutes} min`);
          await areReadable(page, search, theme);
          await app.capture(`${theme.toLowerCase()}-${minutes}`);
        }
        const [inList, inSearch] = await marksOf("builder");
        assert.deepEqual(inSearch, inList, theme);
        await app.capture(`${theme.toLowerCase()}-all`);
        await press(KEYS.escape);
        await page.waitGone(search);
        await focusIsOn(page, /^Go to window…/);
      }

      // By the title of a plan its window owns.
      await press(KEYS.enter);
      await page.find(search);
      await page.type("migrate");
      await waitFor(
        "the window with the plan",
        async () => (await names()).join() === "planner",
      );
      assert.ok((await found())[0].marked.includes("Migrate"));
      await app.capture("by-its-plan");
      await press(KEYS.enter);
      await page.waitGone(search);
      await page.find(frame("planner"));

      // By what it does, and by what its row has no place for, which is then told.
      await page.click(button(/^Go to window…/, SIDEBAR));
      await page.find(search);
      await page.type("cargo");
      await waitFor(
        "the window at work",
        async () => (await names()).join() === "builder",
      );
      const [builder] = await found();
      assert.deepEqual(builder.marked, ["cargo"]);
      assert.ok(builder.isChosen);
      await app.capture("by-what-it-does");
      await press(KEYS.enter);
      await page.waitGone(search);
      await page.find(frame("builder"));

      // The keyboard is in the window that was found.
      await page.click(button(/^Go to window…/, SIDEBAR));
      await page.find(search);
      await page.type("typist");
      await waitFor(
        "the window by its name",
        async () => (await names()).join() === "typist",
      );
      await press(KEYS.enter);
      await page.find(frame("typist"));
      await page.waitGone(search);
      await page.type("here");
      await waitFor("the typing", () => contents(received) === "here");
      assert.equal(await page.run("return globalThis.moving"), 0);
    },
    { reducedMotion: true },
  ));

test("closing a window asks first, then ends the window and every process it started", () =>
  withApp("close", async (app) => {
    const { page } = app;
    await app.connected();
    const pids = join(app.home, "pids");
    await app.openWindow({
      command: app.program("family.mjs", pids),
      folder: app.project,
      name: "family",
    });
    await waitFor("both processes", () => lines(pids).length === 2);
    const family = lines(pids).map(Number);
    const dialog = part("dialog", "Close “family”?");

    await chooseInMenu(page, "family", "Close…");
    await page.find(dialog);
    await app.capture("asked");
    await page.click(button("Cancel", dialog));
    await page.waitGone(dialog);
    assert.deepEqual(family.map(isRunning), [true, true]);
    await page.find(row("family"));

    await chooseInMenu(page, "family", "Close…");
    await page.click(button("Close window", dialog));
    await page.waitGone(row("family"));
    await page.find(OPEN_FIRST);
    await waitFor("both processes to end", () => !family.some(isRunning));
    await app.capture("closed");
  }));

test("the windows lost when the machine went down can be reopened", () =>
  withApp("reopen", async (app) => {
    await app.connected();
    const { command, starts } = recorder(app, "ready");
    await app.openWindow({ command, folder: app.project, name: "keeper" });
    await waitFor("the program", () => lines(starts).length === 1);

    await app.loseEverything();
    await app.start();

    await app.page.click(button("Choose windows…"));
    await app.page.find(
      part("checkbox", /^keeper/, part("dialog", "Reopen windows")),
    );
    await app.capture("offered");
    await app.page.click(button("Reopen 1 window"));

    await app.page.find(row("keeper"));
    await waitFor("the program to run again", () => lines(starts).length === 2);
    const again = lines(starts)[1].split(" ");
    assert.equal(again[1], app.project);
    assert.ok(isRunning(Number(again[0])));
  }));

const SETTINGS = part("region", "Settings");
const SECTIONS = [
  "Permissions",
  "Notifications",
  "Appearance",
  "Keyboard",
  "Profiles",
  "Roles",
  "Integrations",
];

/** The text of the elements that describe the control `wanted`, as a screen reader reads it. */
async function descriptionOf(page, wanted) {
  return page.run(
    `// What is seen of a choice is its label, with the control inside.
     const at = "[aria-describedby]";
     const control = arguments[0].matches(at) ? arguments[0] : arguments[0].querySelector(at);
     const ids = (control?.getAttribute("aria-describedby") ?? "").split(" ");
     return ids.map((id) => document.getElementById(id)?.textContent.trim()).join(" ");`,
    await page.find(wanted),
  );
}

/** Waits until the focus is on the control called exactly `name`, as a screen reader calls it. */
function focusIsOnControl(page, name) {
  return waitFor(`the focus on ${name}`, async () => {
    const now = await focusedControl(page);
    if (now === name) return true;
    throw new Error(`it is on ${now}`);
  });
}

async function focusedControl(page) {
  const at = await page.run("return document.activeElement;");
  return (await page.ask(at, "computedlabel")).trim();
}

/** A theme of the user's own for `themes.toml`, with the lamp and the terminal's green it is told by. */
function themeFile(name, lamp, green) {
  const hex = (rgb) =>
    `#${rgb.map((value) => value.toString(16).padStart(2, "0")).join("")}`;
  const ansi = ["black", "red", "yellow", "blue", "magenta", "cyan", "white"];
  const colours = {
    "color-background": "#1e1e1e",
    "color-foreground": "#ffffff",
    "color-surface": "#2d2d2d",
    "color-border": "#404040",
    "color-primary": "#4a9eff",
    "color-success": "#28a745",
    "color-warning": hex(lamp),
    "color-error": "#dc3545",
    "color-text-primary": "#ffffff",
    "color-text-secondary": "#a0a0a0",
    "term-selection-background": "#264f78",
    "term-selection-foreground": "#ffffff",
    "term-selection-inactive-background": "#3d3d3d",
    "term-ansi-green": hex(green),
    "term-ansi-bright-green": "#23d18b",
  };
  for (const one of ansi) {
    colours[`term-ansi-${one}`] = "#808080";
    colours[`term-ansi-bright-${one}`] = "#c0c0c0";
  }
  const lines = Object.entries(colours).map(
    ([key, value]) => `${key} = "${value}"`,
  );
  return [`[themes.${name}]`, ...lines, ""].join("\n");
}

test("the theme chosen in Settings changes how the application looks", () =>
  withApp("theme", async (app) => {
    let { page } = app;
    const settings = SETTINGS;
    const isBright = async () => (await page.look()).brightness > 0.5;
    const themes = part("radiogroup", "App theme", settings);

    // The first time it opens on what an agent may do; the other sections follow in their order.
    await page.click(button("Settings", SIDEBAR));
    await page.find(part("heading", "Permissions", settings));
    const sections = await page.shown(
      button(undefined, part("navigation", "Settings sections", settings)),
    );
    const names = sections.map((one) => page.ask(one, "computedlabel"));
    assert.deepEqual(await Promise.all(names), SECTIONS);
    await page.click(button("Appearance", settings));
    await page.find(part("heading", "Appearance", settings));
    await app.capture("settings");

    // The sample of System is the light one and the dark one, each on half of it.
    const halves = await page.run(
      `const [sample] = arguments[0].querySelectorAll("[aria-hidden='true']");
       return [...sample.children].map((half) => ({
         width: Math.round(half.getBoundingClientRect().width),
         ground: getComputedStyle(half).backgroundColor,
       }));`,
      await page.find(part("radio", "System", themes)),
    );
    assert.equal(halves.length, 2);
    assert.equal(halves[0].width, halves[1].width);
    const [light, dark] = halves.map(({ ground }) =>
      Number(ground.match(/\d+/)[0]),
    );
    assert.ok(light > 200 && dark < 60, `${light} and ${dark}`);

    // Back again as well: whichever theme it starts with, one of the choices changes it.
    for (const [theme, bright] of [
      ["Dark", false],
      ["Light", true],
      ["Dark", false],
    ]) {
      await page.click(part("radio", theme, themes));
      await waitFor(
        `a screen in the ${theme} theme`,
        async () => (await isBright()) === bright,
      );
      // The mark beside the words tells the one chosen without its colour.
      const marked = await page.run(
        `return [...arguments[0].querySelectorAll("label")]
           .filter((label) => label.querySelector("svg") !== null)
           .map((label) => label.querySelector("input").value);`,
        await page.find(themes),
      );
      assert.deepEqual(marked, [theme.toLowerCase()]);
      await app.capture(theme.toLowerCase());
    }

    const themesFile = await page.run(
      `return arguments[0].querySelector("code").textContent;`,
      await page.find(settings),
    );
    await page.click(button("Close", settings));
    await page.waitGone(settings);
    assert.equal(await isBright(), false, "leaving Settings undid the theme");

    // A theme of the user's own is drawn in its own colours before it is chosen.
    const [lamp, green] = [randomColour(), randomColour()];
    mkdirSync(dirname(themesFile), { recursive: true });
    writeFileSync(themesFile, themeFile("harbour", lamp, green));
    await app.quitGui();
    await app.start();
    ({ page } = app);
    await page.click(button("Settings", SIDEBAR));
    await page.click(button("Appearance", settings));
    const own = part("radio", "harbour", themes);
    await page.find(own);
    await app.painted(lamp);
    assert.ok((await page.look(green)).pixels > 0, "not its terminal's green");
    assert.match(await descriptionOf(page, own), /themes\.toml/);
    await page.click(own);
    await waitFor("its own theme chosen", async () =>
      page.run(
        `return arguments[0].querySelector("input").checked;`,
        await page.find(own),
      ),
    );
    await app.capture("own");
  }));

test("a key is changed, refused and put back in Settings, and opens what it is for", () =>
  withApp("keys", async (app) => {
    const { page } = app;
    const settings = SETTINGS;
    const chord = [...new Set([...CLIPBOARD_KEYS, KEYS.shift])];
    const notifications = part("dialog", "Notifications");
    const saysNothingOf = async (...names) => {
      for (const name of names)
        assert.deepEqual(await page.shown(button(name, settings)), [], name);
    };

    await page.click(button("Settings", SIDEBAR));
    await page.click(button("Keyboard", settings));
    // A row without a key has nothing to take away or to put back.
    const none = "Notifications Set a key…";
    await page.find(button(none, settings));
    await saysNothingOf("Notifications Remove", "Notifications Reset");

    // One that the programs in the windows use is refused, and the row says why.
    await page.click(button(none, settings));
    await page.find(button(/^Notifications Press the keys/, settings));
    await app.capture("recording");
    await page.chord([KEYS.control], "r");
    await waitFor("why the key is refused", async () =>
      /^Not saved: .*reaches the shell/.test(
        await descriptionOf(page, button(none, settings)),
      ),
    );
    assert.ok(
      (await page.contrasts(settings)).some(({ text }) =>
        text.startsWith("Not saved: "),
      ),
      "the reason is out of view",
    );
    await app.capture("refused");

    // The row that is pressed next stays in view, far from the refusal, and its name keeps its room.
    await page.layOut(730, 600);
    await page.click(button(/^Go to window… (?!Re|Press)/, settings));
    const waiting = button(/^Go to window… Press the keys/, settings);
    const [pressed, around] = [
      await page.box(waiting),
      await page.box(settings),
    ];
    assert.ok(
      pressed.top >= around.top && pressed.bottom <= around.bottom,
      "the row that was pressed is out of view",
    );
    const share = await page.run(
      `const row = arguments[0].closest("[data-focus-scope]");
       return row.firstElementChild.clientWidth / row.clientWidth;`,
      await page.find(waiting),
    );
    assert.ok(share > 0.3, `the name has ${share} of the row`);
    await app.capture("recording-narrow");
    await page.layOut(1200, 800);

    await page.click(button(none, settings));
    await page.find(button(/^Notifications Press the keys/, settings));
    await page.chord(chord, "y");
    await page.find(button("Notifications Remove", settings));
    await saysNothingOf(none);
    await app.capture("changed");
    await page.chord(chord, "y");
    await page.find(notifications);
    await page.type(KEYS.escape);
    await page.waitGone(notifications);

    // While the row waits for a key it has nothing else to press. Esc brings that back, and the focus
    // stays on the key.
    await page.run(
      "arguments[0].focus()",
      await page.find(button(/^Notifications (?!Re)/, settings)),
    );
    await page.chord([], KEYS.enter);
    await page.find(button(/^Notifications Press the keys/, settings));
    await saysNothingOf("Notifications Remove", "Notifications Reset");
    assert.match(await focusedControl(page), /^Notifications Press the keys/);
    await page.chord([], KEYS.escape);
    await page.find(button("Notifications Remove", settings));
    await page.find(button("Notifications Reset", settings));
    assert.match(await focusedControl(page), /^Notifications (?!Press|Re)/);

    // What was pressed is gone with the change, so the focus goes to the key of the row. It is pressed
    // with the keyboard: not every webview gives the focus to a button that the mouse presses.
    const pressFocused = async (name) => {
      const pressed = await page.find(button(name, settings));
      await page.run("arguments[0].focus()", pressed);
      await focusIsOnControl(page, name);
      await page.chord([], KEYS.enter);
    };
    await pressFocused("Notifications Reset");
    await focusIsOnControl(page, none);
    await saysNothingOf("Notifications Remove", "Notifications Reset");
    await pressFocused("Board Remove");
    await focusIsOnControl(page, "Board Set a key…");
    await saysNothingOf("Board Remove");
    await pressFocused("Board Reset");
    await page.find(button("Board Remove", settings));
    assert.match(await focusedControl(page), /^Board (?!Set a key|Re)/);
    await app.capture("put-back");
  }));

test("everything in Settings can be done with the keyboard alone on the smallest screen, and nothing moves where the system asks for less motion", () =>
  withApp(
    "settings-keys",
    async (app) => {
      const { page } = app;
      await app.connected();
      const settings = SETTINGS;
      const press = (key, modifiers = []) => page.chord(modifiers, key);
      const tabTo = async (name, modifiers = []) => {
        const passed = [];
        for (let presses = 0; presses < 80; presses += 1) {
          passed.push(await focusedControl(page));
          if (passed.at(-1) === name) return;
          await press(KEYS.tab, modifiers);
        }
        assert.fail(`no Tab reaches ${name}: ${passed.join(" | ")}`);
      };
      /** One bar at the most scrolls the page down, and nothing is wider than its place. */
      const fits = async (step) => {
        assert.equal(await page.sticksOut(), 0, `${step} sticks out`);
        const found = await page.run(
          `const all = [arguments[0], ...arguments[0].querySelectorAll("*")];
           const scrolls = all.filter((one) =>
             ["auto", "scroll"].includes(getComputedStyle(one).overflowY));
           return {
             down: scrolls.filter((one) => one.scrollHeight > one.clientHeight + 1).length,
             sideways: scrolls.filter((one) => one.scrollWidth > one.clientWidth + 1).length,
           };`,
          await page.find(settings),
        );
        assert.ok(found.down <= 1, `${found.down} bars in ${step}`);
        assert.equal(found.sideways, 0, `${step} scrolls sideways`);
      };
      /** Goes through the section with Tab and returns the controls it passed by. */
      const leftOut = async () => {
        await page.run(
          `const controls = [...arguments[0].querySelectorAll(
             "h2 ~ * :is(button, input, select, textarea, summary):not(:disabled)")];
           // One stop for a group of choices, on the one chosen.
           globalThis.unreached = new Set(controls.filter(
             (one) => one.checkVisibility() && (one.type !== "radio" || one.checked)));
           document.addEventListener("focusin", ({ target }) => globalThis.unreached.delete(target));`,
          await page.find(settings),
        );
        const left = () =>
          page.run(
            "return [...globalThis.unreached].map((one) => one.innerText || one.type);",
          );
        for (let presses = 0; presses < 120; presses += 1) {
          if ((await left()).length === 0) break;
          await press(KEYS.tab);
        }
        return left();
      };
      const isOn = () =>
        page.run(
          `const at = document.activeElement;
           return (at.getAttribute("aria-checked") ?? String(at.checked)) === "true";`,
        );

      await page.layOut(800, 568);
      await page.run(
        `globalThis.moving = 0;
         const look = () => {
           globalThis.moving = Math.max(globalThis.moving, document.getAnimations().length);
           requestAnimationFrame(look);
         };
         look();`,
      );
      await tabTo("Settings");
      await press(KEYS.enter);
      await page.find(settings);
      const open = async (section) => {
        // The section before may have ended the walk anywhere, so back to the start of the page.
        await page.run(
          `arguments[0].querySelector("h1").focus();`,
          await page.find(settings),
        );
        await tabTo(section);
        await press(KEYS.enter);
        await page.find(part("heading", section, settings));
      };
      for (const section of SECTIONS) {
        await open(section);
        await fits(section);
        await app.capture(section.toLowerCase());
        assert.deepEqual(await leftOut(), [], `out of reach in ${section}`);
      }

      // A row says in words what it does; its command is under both sides of it.
      const isRow = async (control, words, state, command) => {
        const { line, side, below } = await page.run(
          `const [control, ...texts] = arguments;
           const all = [...control.closest("[data-focus-scope]").querySelectorAll("*")];
           const [line, side, below] = texts.map((text) => {
             const box = all.find((one) => one.childElementCount === 0 &&
               (one.textContent.trim() + " ").startsWith(text + " "))?.getBoundingClientRect();
             return box && { left: box.left, right: box.right, top: box.top, bottom: box.bottom };
           });
           return { line, side, below };`,
          await page.find(control),
          words,
          state,
          command,
        );
        assert.ok(line && side && below, `${words} ${state} ${command}`);
        assert.ok(line.right <= side.left, `${state} is not on the right`);
        assert.ok(below.top >= Math.max(line.bottom, side.bottom), command);
      };
      await page.layOut(1200, 800);
      await open("Profiles");
      const use = part("switch", "Use Claude Code", settings);
      const lets = "Lets you and your agents open windows with Claude Code.";
      const said = await descriptionOf(page, use);
      assert.ok(said.startsWith(`${lets} `), said);
      assert.match(said, /\. (Ready|Not found) Enabled$/);
      await isRow(use, lets, "Enabled", "claude");
      await app.capture("profiles-wide");
      await open("Integrations");
      await isRow(
        button("Claude Code Register", settings),
        "Lets Claude Code open and drive windows",
        "Register",
        "Register runs 1 command",
      );
      await app.capture("integrations-wide");
      // What it runs is folded, and the keyboard opens and closes it.
      const adds = async () =>
        (await page.drawn(settings)).some(({ text }) =>
          text.startsWith("claude mcp add"),
        );
      assert.equal(await adds(), false);
      await tabTo("Claude Code Register runs 1 command");
      await press(KEYS.enter);
      await waitFor("what Register runs", adds);
      await fits("what Register runs");
      await press(KEYS.enter);
      await waitFor("the row closed", async () => !(await adds()));
      await page.layOut(800, 568);

      await open("Permissions");
      await tabTo("Interrupt a window");
      assert.equal(await isOn(), false);
      await press(" ");
      await waitFor("the switch on", isOn);
      await waitFor("the switch to say so", async () =>
        /Runs by itself$/.test(
          await descriptionOf(
            page,
            part("switch", "Interrupt a window", settings),
          ),
        ),
      );
      await focusIsOnControl(page, "Interrupt a window");

      await open("Notifications");
      const isUnfolded = async () =>
        page.run(
          `return arguments[0].querySelector("details").open;`,
          await page.find(settings),
        );
      assert.equal(await isUnfolded(), false);
      await tabTo("More about notifications");
      await press(KEYS.enter);
      await waitFor("the rest about notifications", isUnfolded);
      await fits("the rest about notifications");

      await open("Appearance");
      await tabTo("System");
      await press(KEYS.right);
      await focusIsOnControl(page, "Light");
      await waitFor("a bright screen", async () => {
        const { brightness } = await page.look();
        return (await isOn()) && brightness > 0.5;
      });
      await press(KEYS.right);
      await focusIsOnControl(page, "Dark");
      await waitFor(
        "a dark screen",
        async () => (await page.look()).brightness < 0.5,
      );

      await open("Keyboard");
      await tabTo("Tile windows Set a key…");
      await press(KEYS.enter);
      await page.find(button(/^Tile windows Press the keys/, settings));
      await press("y", [...new Set([...CLIPBOARD_KEYS, KEYS.shift])]);
      await page.find(button("Tile windows Remove", settings));
      await tabTo("Tile windows Reset");
      await press(KEYS.enter);
      await focusIsOnControl(page, "Tile windows Set a key…");

      await open("Roles");
      await tabTo("Add role");
      await press(KEYS.enter);
      await page.find(part("textbox", undefined, settings));
      await fits("a new role");
      await app.capture("new-role");
      assert.equal(await page.run("return globalThis.moving"), 0);
    },
    { reducedMotion: true },
  ));

test("the quiet words and the warnings can be read in the light theme and in the dark one", () =>
  withApp("contrast", async (app) => {
    const { page } = app;
    await app.connected();
    const vendor = "claude-code";
    const command = app.agent({
      plan: "Readable plan",
      window: "helper",
      vendor,
    });
    await app.openWindow({ command, folder: app.project, name: "agent" });
    await page.find(row("helper"));

    const rail = part("navigation", "");
    const settings = part("region", "Settings");
    const board = part("region", "Board");
    const chat = part("complementary", "Chat");
    await page.click(button("Chat", rail));
    await page.fill(part("textbox", undefined, chat), "A post");
    await page.click(button("Send", chat));
    const closeChat = async () => {
      await page.click(button("Chat", rail));
      await page.waitGone(chat);
    };
    await closeChat();

    for (const theme of ["Light", "Dark"]) {
      const areReadable = async (place, where, expected, options) => {
        await app.capture(`${theme.toLowerCase()}-${place}`);
        const words = await page.contrasts(where, options);
        for (const pattern of expected) {
          assert.ok(
            words.some(({ text }) => pattern.test(text)),
            `${place} does not show ${pattern}`,
          );
        }
        assert.deepEqual(
          words.filter(({ contrast }) => contrast < 4.5),
          [],
          `too faint in the ${theme} theme`,
        );
      };

      await app.chooseTheme(theme);
      await page.click(button("Settings", SIDEBAR));
      await page.click(button("Permissions", settings));
      await areReadable("permissions", settings, [
        /^An agent can run any command/,
        /^Cannot be undone$/,
        /^Runs by itself$/,
        /^Asks you$/,
      ]);
      for (const section of SECTIONS) {
        await page.click(button(section, settings));
        await page.find(part("heading", section, settings));
        // What is below the edge of the screen as well.
        for (const end of ["top", "bottom"]) {
          await page.run(
            `for (const one of arguments[0].querySelectorAll("*"))
               if (getComputedStyle(one).overflowY === "auto")
                 one.scrollTop = arguments[1] === "top" ? 0 : one.scrollHeight;`,
            await page.find(settings),
            end,
          );
          await areReadable(`${section.toLowerCase()}-${end}`, settings, []);
        }
      }

      await page.click(button(/^Board/, rail));
      await page.find(button(/^Readable plan/, board));
      await areReadable("board", board, [/^Needs review$/]);

      await page.click(row("helper"));
      await page.find(frame("helper"));
      await areReadable("sidebar", part("complementary", ""), [/^helper$/]);
      await areReadable("window", frame("helper"), [
        /^project · Claude Code$/,
        /^See all$/,
      ]);
      await page.click(button("Window menu", frame("helper")));
      // What the menu only tells is in items that do nothing.
      await areReadable(
        "menu",
        part("menu"),
        [/^w[0-9a-z]{8}$/, /^Close…$/, /^Room$/],
        { withUnavailable: true },
      );
      await page.type(KEYS.escape);
      await page.waitGone(part("menu"));
      await page.click(button("Chat", rail));
      await waitFor("the post in Chat", async () =>
        (await page.contrasts(chat)).some(({ text }) => text === "A post"),
      );
      await areReadable("chat", chat, [/^\d+:\d+/, /^Write a message first$/]);
      await closeChat();
    }
  }));

/** Drags the edge of the list of windows until the list is `width` wide. */
async function setListWidth(page, width) {
  const { right, width: before } = await page.box(SIDEBAR);
  await page.drag({ x: right + 2, y: 300 }, width - before);
  await waitFor(
    `a list ${width} wide`,
    async () => (await page.box(SIDEBAR)).width === width,
  );
}

test("the marks that ask for the user are whole and leave the words and icons in view, in the list and in the strip", () =>
  withApp("marks", async (app) => {
    const { page } = app;
    await app.connected();
    const command = app.agent({
      plan: "Waiting plan",
      window: "asker",
      vendor: "claude-code",
      question: "Do you want to go on?",
      plans: 12,
    });
    await app.openWindow({ command, folder: app.project, name: "agent" });
    // One that ends by itself, which the notifications tell.
    const ending = [
      process.execPath,
      "-e",
      "process.stdin.once('data', () => process.exit(3))",
    ];
    await app.openWindow({
      command: ending,
      folder: app.project,
      name: "ending",
    });

    const board = part("region", "Board");
    const settings = part("region", "Settings");
    const places = {
      windows: button("Windows", SIDEBAR),
      board: button(/^Board/, SIDEBAR),
      chat: button("Chat", SIDEBAR),
      notifications: button(/^Notifications/, SIDEBAR),
      settings: button(/^Settings/, SIDEBAR),
    };
    const marked = (...texts) =>
      texts.map((text) => ({ text, hides: false, fits: true }));

    // Nothing is unsaved and no notification came yet.
    await page.find(button("Board", SIDEBAR));
    await page.find(button("Settings", SIDEBAR));
    assert.deepEqual(await page.marks(places.notifications), []);
    assert.deepEqual(await page.marks(places.settings), []);

    // An edit not saved in Settings, one not applied on the Board, and a window that ended.
    await page.click(places.settings);
    await page.click(button("Roles", settings));
    await page.click(button("Add role", settings));
    await page.type("tester");
    await page.find(button("Settings, unsaved changes", SIDEBAR));
    await page.click(places.board);
    await page.find(part("img", "12 plans are waiting for your review", board));
    await page.click(button(/^A task/, board));
    await waitFor("a profile to choose for the task", async () =>
      page.run(
        `const select = arguments[0].querySelector("aside select");
         const other = [...(select?.options ?? [])].find(({ value }) => value !== select.value);
         if (other === undefined) return false;
         select.value = other.value;
         select.dispatchEvent(new Event("change", { bubbles: true }));
         return true;`,
        await page.find(board),
      ),
    );
    await page.find(button("Board, unapplied changes", SIDEBAR));
    await page.click(row("ending"));
    await app.clickTerminal("ending");
    await page.type(KEYS.enter);
    await page.waitGone(row("ending"));
    await page.find(button("Notifications, 1 new", SIDEBAR));

    /** Which of the places says that it is where the user is. */
    const current = async () => {
      const found = [];
      for (const [name, place] of Object.entries(places)) {
        const said = await page.run(
          "return arguments[0].ariaCurrent",
          await page.find(place),
        );
        if (said === "page") found.push(name);
      }
      return found;
    };
    await page.find(part("heading", "1 waiting for you", SIDEBAR));
    // A wait that takes long to tell, and whose words do not change while they are measured.
    const { since } = await app.told("asker");
    await stopClock(page, since + (12 * 60 + 48) * 60_000);
    await waitFor("the long wait in the list", async () =>
      (await listed(page))[0].text.includes("12 h 48 min"),
    );
    await page.click(row("asker"));

    for (const theme of ["Light", "Dark"]) {
      await page.layOut(1200, 600);
      await app.chooseTheme(theme);
      for (const shape of ["list", "narrowest", "strip"]) {
        if (shape === "strip") {
          // The smallest the application can be made.
          await page.layOut(800, 424);
          await page.find(button("Show the window list", SIDEBAR));
        } else await setListWidth(page, shape === "list" ? 288 : 200);
        const step = `${theme.toLowerCase()}-${shape}`;

        for (const [where, inPlace] of [
          ["board", part("img", "12 plans are waiting for your review", board)],
          ["settings", settings],
          ["windows", frame("asker")],
        ]) {
          await page.click(places[where]);
          await page.find(inPlace);
          assert.deepEqual(await current(), [where], step);
          // How many wait is told once, whatever the user is looking at.
          assert.deepEqual(await page.marks(places.windows), [], step);
          if (shape === "strip") {
            const said = (await page.drawn(SIDEBAR)).map(({ text }) => text);
            // The other number counts the notification.
            assert.equal(said.filter((text) => text === "1").length, 2, step);
          } else await page.find(part("heading", "1 waiting for you", SIDEBAR));
          if (where !== "board") continue;
          const words = await page.contrasts(inPlace);
          assert.deepEqual(
            words.map(({ text }) => text),
            ["12"],
          );
          assert.ok(
            words.every(({ contrast }) => contrast >= 4.5),
            `too faint in the ${theme} theme`,
          );
        }

        // A window just opened shows a "?" until its state is known, so any mark is not enough.
        await waitFor("the mark of Chat", async () =>
          (await page.marks(places.chat)).some(({ text }) => text === ""),
        );
        await app.capture(step);
        assert.deepEqual(await page.marks(places.board), marked("12", ""));
        assert.deepEqual(await page.marks(places.chat), marked(""));
        assert.deepEqual(await page.marks(places.notifications), marked("1"));
        assert.deepEqual(await page.marks(places.settings), marked(""));

        const { right, bottom } = await page.box(SIDEBAR);
        const drawn = await page.drawn(SIDEBAR);
        for (const [index, one] of drawn.entries()) {
          assert.ok(isWhole(one), `${step}: “${one.text}” is cut off`);
          assert.ok(
            one.box.right <= right && one.box.bottom <= bottom,
            `${step}: “${one.text}” leaves the sidebar`,
          );
          for (const other of drawn.slice(index + 1)) {
            assert.ok(
              !overlap(one.box, other.box),
              `${step}: “${one.text}” and “${other.text}” overlap`,
            );
          }
        }
        for (const place of Object.values(places)) {
          const box = await page.box(place);
          assert.ok(box.right <= right && box.bottom <= bottom, step);
        }
        const words = drawn.map(({ text }) => text);
        for (const word of ["Windows", "Board", "Chat"])
          assert.equal(words.includes(word), shape !== "strip", step);
        assert.equal(await page.sticksOut(), 0, step);
        await areReadable(page, SIDEBAR, theme);
      }
    }
  }));

test("only a request that ends a window's program has an Allow button that warns", () =>
  withApp("approval", async (app) => {
    const { page } = app;
    await app.connected();
    const answers = join(app.home, "answers");
    const bridge = join(process.env.E2E_BIN_DIR, "yagura-mcp");
    await app.openWindow({
      command: app.program("asker.mjs", bridge, "helper", answers),
      folder: app.project,
      name: "asker",
    });
    await page.find(row("helper"));
    await showWindow(page, "asker");

    const settings = part("region", "Settings");
    /** The fill of `wanted` once it has faded from the one it had for the last question. */
    const fillOf = async (wanted) =>
      page.run(
        `const [element] = arguments;
         const fading = element.getAnimations().map(({ finished }) => finished);
         return Promise.allSettled(fading).then(() => getComputedStyle(element).backgroundColor);`,
        await page.find(wanted),
      );
    /** The fill of the button `name` of the dialog `title`, which `open` opens. */
    const fillInDialog = async (title, name, open) => {
      const dialog = part("dialog", title);
      await open();
      const fill = await fillOf(button(name, dialog));
      await page.click(button("Cancel", dialog));
      await page.waitGone(dialog);
      return fill;
    };
    /**
     * Has the agent use `tool`, checks the card that asks for it once another window is shown, and
     * answers it with `decision`.
     */
    const decide = async (tool, headline, step, fill, decision) => {
      const answered = lines(answers).length;
      await app.clickTerminal("asker");
      await page.type(tool + KEYS.enter);
      // While the window that asks is shown, it asks in place.
      await page.find(part("region", headline, frame("asker")));
      assert.deepEqual(await page.shown(part("dialog")), []);
      await showWindow(page, "helper");
      await page.waitGone(part("region", headline, frame("asker")));
      const card = part("region", headline);
      await page.find(card);
      await app.capture(step);
      assert.equal(await fillOf(button("Allow", card)), fill, step);
      assert.ok(!(await holdsFocus(page, card)), "it took the focus");
      await toHeader(page);
      await waitFor("the focus on Deny", async () =>
        page.run(
          "return arguments[0] === document.activeElement",
          await page.find(button("Deny", card)),
        ),
      );
      await settled(page, card);
      await page.click(button(decision, card));
      await page.waitGone(card);
      await waitFor("the answer", () => lines(answers).length > answered);
      await showWindow(page, "asker");
      return lines(answers).at(-1);
    };

    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);

      const ordinary = await fillInDialog(
        "Rename window",
        "Rename",
        async () => {
          await page.click(button("Window menu", frame("asker")));
          await page.click(part("menuitem", "Rename…"));
        },
      );
      const warning = await fillInDialog("Close “asker”?", "Close window", () =>
        chooseInMenu(page, "asker", "Close…"),
      );
      assert.notEqual(ordinary, warning);

      const name = theme.toLowerCase();
      assert.match(
        await decide(
          "broadcast_chat",
          /^asker wants to post to everyone/,
          `${name}-post`,
          ordinary,
          "Deny",
        ),
        /request was denied/,
      );
      const isLast = theme === "Dark";
      const closing = await decide(
        "close_window",
        /^asker wants to close helper/,
        `${name}-close`,
        warning,
        isLast ? "Allow" : "Deny",
      );
      if (isLast) await page.waitGone(row("helper"));
      else {
        assert.match(closing, /request was denied/);
        await page.find(row("helper"));
      }
    }

    // What is switched on in Settings happens without asking, and the other rows go on asking.
    const planner = await openPlanner(app);
    const reviewOf = async (title) => {
      const planId = await planner.plan(title, [{ id: "one", title: "One" }]);
      const { plans } = await planner.use("list_plans", {});
      return plans.find(({ plan_id }) => plan_id === planId).review;
    };
    assert.equal(await reviewOf("Reviewed plan"), "pending");
    const permission = (name) => part("switch", name, settings);
    const says = (name, words) =>
      waitFor(`${name} to say ${words}`, async () =>
        (await descriptionOf(page, permission(name))).endsWith(words),
      );
    await page.click(button(/^Settings/, SIDEBAR));
    await page.click(button("Permissions", settings));
    for (const name of [
      "Broadcast to a chat room",
      "Run a new plan without review",
    ]) {
      await says(name, "Asks you");
      await page.click(permission(name));
      await says(name, "Runs by itself");
    }
    // The warning is there whether the switch is on or off.
    for (const [name, words] of [
      ["Open a window", "Cannot be undone Runs by itself"],
      ["Close a window", "Cannot be undone Asks you"],
      ["Run a new plan without review", "Cannot be undone Runs by itself"],
    ])
      await says(name, words);
    for (const name of ["Interrupt a window", "Broadcast to a chat room"])
      assert.doesNotMatch(
        await descriptionOf(page, permission(name)),
        /undone/,
      );
    await app.capture("permissions");
    await page.click(button("Close", settings));
    await page.waitGone(settings);

    // A plan nobody has to review has no review to tell.
    assert.equal(await reviewOf("Plan without review"), undefined);
    const answered = lines(answers).length;
    await showWindow(page, "asker");
    await app.clickTerminal("asker");
    await page.type(`broadcast_chat${KEYS.enter}`);
    await waitFor("the post", () => lines(answers).length > answered);
    assert.doesNotMatch(lines(answers).at(-1), /denied/);

    // Switched off, it asks again.
    await page.click(button(/^Settings/, SIDEBAR));
    await page.find(part("heading", "Permissions", settings));
    await page.click(permission("Run a new plan without review"));
    await says("Run a new plan without review", "Cannot be undone Asks you");
    assert.equal(await reviewOf("Reviewed again"), "pending");
  }));

test("Chat opens on the room that needs the user, and stays on a room while it is open", () =>
  withApp("chat-room", async (app) => {
    const { page } = app;
    await app.connected();
    const rail = part("navigation", "");
    const chat = part("complementary", "Chat");
    const settings = part("region", "Settings");
    const input = (room) => part("textbox", `Message to ${room}`, chat);
    const toggleChat = () => page.click(button("Chat", rail));
    const closeChat = async () => {
      await toggleChat();
      await page.waitGone(chat);
    };
    const shows = (text) =>
      waitFor(`“${text}” in Chat`, async () =>
        (await page.contrasts(chat)).some((word) => word.text.includes(text)),
      );
    const answer = async (room) => {
      await page.fill(input(room), "Answered");
      await page.click(button("Send", chat));
      await shows("Answered");
    };
    // The mark on the Chat button is the only sign of a post while Chat is closed.
    const isMarked = (marked) =>
      waitFor(
        `the Chat button ${marked ? "with" : "without"} its mark`,
        async () =>
          (await page.run(
            `return arguments[0].querySelector("[aria-label]") !== null`,
            await page.find(button("Chat", rail)),
          )) === marked,
      );

    const rooms = {};
    for (const name of ["alpha", "beta"]) {
      const folder = join(app.home, name);
      const posts = join(app.home, `${name}-posts`);
      mkdirSync(folder);
      await app.openWindow({ command: app.poster(posts), folder, name });
      rooms[name] = (text) => appendFileSync(posts, `${text}\n`);
    }

    // Nothing is addressed to the user: the first room.
    await toggleChat();
    await page.find(input("main"));
    await closeChat();

    // One room, while another was seen last.
    rooms.beta("@user first question");
    await isMarked(true);
    await toggleChat();
    await page.find(input("beta"));
    await shows("first question");
    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      await shows("first question");
      await app.capture(`needing-${theme.toLowerCase()}`);
    }

    // Posts that arrive while Chat is open move neither the room nor the draft.
    await page.fill(input("beta"), "half a thought");
    rooms.alpha("@user second question");
    await page.click(button(/^beta/, chat));
    await page.find(part("menuitemradio", /^alpha[^]*needs you/));
    await app.capture("arrived");
    await page.click(button(/^beta/, chat));
    await page.waitGone(part("menuitemradio", /^alpha/));
    rooms.beta("a remark to nobody");
    await shows("a remark to nobody");
    assert.equal(
      await page.run(
        "return arguments[0].value",
        await page.find(input("beta")),
      ),
      "half a thought",
    );
    await closeChat();

    // Several rooms: the newest message to the user counts, not the newest post.
    await toggleChat();
    await page.find(input("alpha"));
    await shows("second question");
    await app.capture("newest");
    await answer("alpha");
    await closeChat();

    // A room asked for by name is the one shown.
    // Its menu button shows while the pointer is on its heading.
    await page.click(button("alpha (1)", part("complementary", "")));
    await page.click(button("Room actions", part("complementary", "")));
    await page.click(part("menuitem", "Open chat"));
    await page.find(input("alpha"));
    await shows("Answered");
    // The press on its heading hid the room; Show windows shows it, with the keyboard on its window.
    await page.waitGone(row("alpha"));
    await page.click(button("Show windows", chat));
    const shownRow = await page.find(row("alpha"));
    await waitFor("the focus on the row of alpha", () =>
      page.run("return document.activeElement === arguments[0]", shownRow),
    );
    await closeChat();

    // Only the first room still waits; once it is answered, the room seen last comes back.
    await toggleChat();
    await answer("beta");
    await isMarked(false);
    await page.click(button(/^beta/, chat));
    await page.click(part("menuitemradio", /^alpha/));
    await page.find(input("alpha"));
    await closeChat();
    await toggleChat();
    await page.find(input("alpha"));
    await shows("second question");
  }));

/**
 * What the headers of the windows show at each of `widths` (of the window, in CSS pixels; as they
 * are when left out): how many whole letters of the name, and which other parts, by what each says
 * or is called. A part counts when all of it is inside its window. The windows get their own widths back afterwards.
 */
function headers(page, windows, widths = [null]) {
  return page.run(
    `const [widths, ...windows] = arguments;
     const shown = (window) => {
       const frame = window.getBoundingClientRect();
       const holds = (box) =>
         box.width > 2 && box.left >= frame.left && box.right <= frame.right &&
         box.top >= frame.top && box.bottom <= frame.bottom;
       const title = window.querySelector("h2");
       const header = title.closest('[role="group"]');
       const text = title.firstChild.data.trim();
       const range = document.createRange();
       const start = title.firstChild.data.indexOf(text);
       const cut = title.scrollWidth > title.clientWidth;
       // The ellipsis covers the last letters of a name that is cut.
       const ellipsis = cut && getComputedStyle(title).textOverflow === "ellipsis" ? 13 : 0;
       const end = title.getBoundingClientRect().right - ellipsis + 0.5;
       const letters = [...text].filter((_, index) => {
         range.setStart(title.firstChild, start + index);
         range.setEnd(title.firstChild, start + index + 1);
         const box = range.getBoundingClientRect();
         return box.right <= end && box.right <= frame.right;
       }).length;
       const parts = [];
       for (const element of header.querySelectorAll("*")) {
         if (element === title || !element.checkVisibility() || !holds(element.getBoundingClientRect())) continue;
         const said = element.getAttribute("aria-label") ??
           (element.childElementCount === 0 ? element.textContent.trim() : "");
         if (said !== "") parts.push(said);
       }
       if (holds(header.querySelector("svg").getBoundingClientRect())) parts.push("status icon");
       return { name: text, width: Math.round(frame.width), letters, parts };
     };
     return widths.map((width) => windows.map((window) => {
       const own = window.style.width;
       if (width !== null) window.style.width = width + "px";
       const answer = shown(window);
       window.style.width = own;
       return answer;
     }));`,
    widths,
    ...windows,
  );
}

test("with many windows side by side every header keeps its name and its menu", () =>
  withApp("many", async (app) => {
    let { page } = app;
    await app.connected();
    const names = Array.from({ length: 21 }, (_, i) => `Worker ${i + 1}`);
    for (const name of names) {
      const { command } = recorder(app, "ready");
      await app.openWindow({ command, folder: app.project, name });
    }
    const rail = part("navigation", "");
    const settings = part("region", "Settings");
    const sidebar = part("complementary", "");
    const essentials = ({ parts }) =>
      ["status icon", "Window menu"].every((kept) => parts.includes(kept));

    // The order in which the parts go is the same in both views and on a magnified screen.
    const order = [
      /^See all$/,
      /^project$/,
      /^(Just now|\d+ min)$/,
      /^(Idle|Running|Unknown)$/,
      /^See all windows$/,
    ];
    const goInOrder = async (name, narrowest, going) => {
      const widths = [];
      for (let width = 760; width >= narrowest; width -= 4) widths.push(width);
      const looks = (
        await headers(page, [await page.find(frame(name))], widths)
      ).flat();
      for (const look of looks) {
        const seen = JSON.stringify(look);
        assert.ok(look.letters >= 4, `the name is lost: ${seen}`);
        assert.ok(essentials(look), `a part that stays is lost: ${seen}`);
      }
      const widthsWith = (wanted) =>
        looks
          .filter(({ parts }) => parts.some((said) => wanted.test(said)))
          .map(({ width }) => width);
      const goneBelow = order.map((wanted) => {
        const shownAt = widthsWith(wanted);
        assert.equal(shownAt[0], looks[0].width, `${wanted} is not shown`);
        // Once gone, a part does not come back.
        assert.deepEqual(
          shownAt,
          looks.slice(0, shownAt.length).map(({ width }) => width),
        );
        return shownAt.at(-1);
      });
      assert.deepEqual(
        goneBelow.map((width) => width > narrowest),
        order.map((_, i) => i < going),
      );
      const gone = goneBelow.slice(0, going);
      assert.ok(
        gone.every((width, i) => i === 0 || width < gone[i - 1]),
        `not in order: ${gone}`,
      );
    };
    const tile = async () => {
      await page.click(button("View: Arrange freely", sidebar));
      await page.click(part("menuitem", "Tile windows"));
    };
    const areTiled = async () => {
      const [tiled] = await headers(page, await page.shown(part("article")));
      assert.deepEqual(tiled.map(({ name }) => name).sort(), names.toSorted());
      for (const look of tiled) {
        const seen = JSON.stringify(look);
        assert.ok(look.width < 206, `not narrow: ${seen}`);
        assert.ok(look.letters >= 4 && essentials(look), seen);
      }
    };
    await goInOrder("Worker 21", 320, 1);

    // The list has room for whole names too, several to a line as none of them has anything to do.
    await waitFor("the names to share lines", async () => {
      const lines = new Set((await listed(page)).map(({ top }) => top)).size;
      if (lines <= Math.ceil(names.length / 2)) return true;
      throw new Error(`they are on ${lines}`);
    });
    // From the last to the first, which leaves it at its top.
    for (const name of names.toReversed()) {
      await page.reach(row(name));
      const drawn = await page.drawn(row(name));
      const [said] = drawn.filter(({ text }) => text === name);
      assert.ok(said !== undefined && isWhole(said), `“${name}” is cut off`);
      const { top, bottom } = said.box;
      assert.ok(bottom - top > 10, `“${name}” is ${bottom - top} high`);
    }
    await app.capture("list");

    await arrangeFreely(page);
    await tile();
    // 116px is what 21 windows get in the smallest main window yagura allows.
    await goInOrder("Worker 1", 116, 5);

    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      await app.capture(`tiled-${theme.toLowerCase()}`);
      await areTiled();
    }

    // Every operation is in the window's menu, there and in the list.
    const first = frame("Worker 1");
    assert.deepEqual(await page.shown(button("Interrupt", first)), []);
    await page.click(button("Window menu", first));
    await page.find(part("menuitem", "Minimize"));
    await app.capture("menu");
    await page.click(part("menuitem", "Interrupt"));
    const asked = part("dialog", "Interrupt “Worker 1”?");
    await page.click(button("Cancel", asked));
    await page.waitGone(asked);
    await page.click(button("Window menu", first));
    await page.click(part("menuitem", "Maximize"));
    await chooseInMenu(page, "Worker 1", "Restore");
    await chooseInMenu(page, "Worker 1", "Minimize");
    await page.waitGone(first);

    // The menu of its row in the list has them too.
    await page.run("arguments[0].focus()", await page.find(row("Worker 3")));
    await page.chord([KEYS.shift], KEYS.f10);
    await page.find(part("menuitem", "Show only this window"));
    await page.click(part("menuitem", "Minimize"));
    await page.waitGone(frame("Worker 3"));

    // Again on a screen at 200%. Only GTK reads this variable; elsewhere the application just
    // restarts, which also brings the minimized windows back.
    await app.quitGui();
    app.isolated.env.GDK_SCALE = "2";
    await app.start();
    page = app.page;
    await page.find(row("Worker 1"));
    await tile();
    await waitFor(
      "every window to be on screen",
      async () => (await page.shown(part("article"))).length === names.length,
    );
    await app.capture("tiled-200-percent");
    await areTiled();
    await goInOrder("Worker 1", 116, 5);

    await chooseInMenu(page, "Worker 2", "Close…");
    await page.click(
      button("Close window", part("dialog", "Close “Worker 2”?")),
    );
    await page.waitGone(row("Worker 2"));
  }));

test("with Chat open on a small screen, the room, the posts and the waiting window can be told, and nothing sticks out", () =>
  withApp("narrow", async (app) => {
    const { page } = app;
    await app.connected();
    const rail = part("navigation", "");
    const sidebar = part("complementary", "");
    const settings = part("region", "Settings");
    const board = part("region", "Board");
    const chat = part("complementary", "Chat");
    const card = button(/^“release-notes/);
    const ended = "release-notes-writer-for-the-documentation-archive";
    const waiting = "release-notes-writer-for-the-documentation-site";
    const vendor = "claude-code";
    const asks = async (plan, window, name) => {
      const question = "Do you want to proceed?";
      const command = app.agent({ plan, window, vendor, question });
      await app.openWindow({ command, folder: app.project, name });
      await page.find(row(window));
    };

    const widthBefore = (await page.box(sidebar)).width;
    const endOne = await openEnding(app, "one that ends");
    const endOther = await openEnding(app, ended);
    await asks("A plan", waiting, "agent");
    await page.find(part("heading", "1 waiting for you", sidebar));
    assert.equal(
      (await page.box(sidebar)).width,
      widthBefore,
      "a long name changed the width of the list",
    );
    await asks("Another plan", "helper", "other agent");
    // The notice of the one that ended first is only a count on the card of the other.
    endOne();
    await page.find(button(/^“one that ends/));
    endOther();
    await page.find(card);

    await page.click(button("Chat", rail));
    await page.fill(part("textbox", undefined, chat), "A post");
    await page.click(button("Send", chat));

    for (const theme of ["Light", "Dark"]) {
      await page.layOut(1200, 600);
      await app.chooseTheme(theme);

      for (const [width, height] of [
        [800, 600],
        [720, 450],
      ]) {
        await page.layOut(width, height);
        const step = `${theme.toLowerCase()}-${width}`;
        const nothingSticksOut = async (shown) => {
          await app.capture(`${step}-${shown}`);
          assert.equal(await page.sticksOut(), 0, `${step}-${shown}`);
        };

        // The strip tells how many windows wait, and the notification bar tells the notices.
        await page.find(button("Show the window list", SIDEBAR));
        const strip = wordsOf(await page.drawn(SIDEBAR)).join(" ");
        assert.match(strip, /\b2 (Just now|\d+ min)/, step);
        await nothingSticksOut("chat");
        const drawn = await page.drawn(chat);
        for (const [index, one] of drawn.entries()) {
          assert.ok(
            one.text !== "" || isWhole(one),
            `${step}: an icon of Chat is cut off`,
          );
          for (const other of drawn.slice(index + 1)) {
            assert.ok(
              !overlap(one.box, other.box),
              `${step}: “${one.text}” and “${other.text}” overlap`,
            );
          }
        }
        for (const text of ["main", "Show windows", "A post"]) {
          assert.ok(
            drawn.some((one) => one.text === text && isWhole(one)),
            `${step}: “${text}” is cut off`,
          );
        }

        const sentence = await page.drawn(card);
        const name = sentence.find(({ text }) => text === ended);
        assert.ok(
          name !== undefined && name.box.right - name.box.left > 80,
          `${step}: too little of the name is left`,
        );
        // The name and what comes after it give way to the icon and to the count of the other.
        assert.ok(
          sentence.every(
            (one) => one === name || /exited/.test(one.text) || isWhole(one),
          ),
          `${step}: more than the sentence is cut short`,
        );
        assert.ok(wordsOf(sentence).includes("+1"), `${step}: no count`);

        await page.click(button(/^Board/, rail));
        await page.find(button(/^A plan/, board));
        await nothingSticksOut("board");
        await page.click(button("Settings", SIDEBAR));
        await page.find(settings);
        await nothingSticksOut("settings");
        await page.click(button("Close", settings));
        await page.waitGone(settings);
      }
    }
  }));

test("the list of windows is as wide as it was dragged, and its header fits at every width", () =>
  withApp("sidebar", async (app) => {
    const { page } = app;
    await app.connected();
    const sidebar = part("complementary", "");
    const command = recorder(app, "ready").command;
    const name = "release-notes-writer-for-the-documentation-site";
    await app.openWindow({ command, folder: app.project, name });

    for (const width of [360, 200]) {
      await setListWidth(page, width);
      await app.capture(`dragged-to-${width}`);
      const list = await page.box(sidebar);
      const drawn = await page.drawn(sidebar);
      for (const [index, one] of drawn.entries()) {
        assert.ok(one.box.right <= list.right, `“${one.text}” leaves the list`);
        for (const other of drawn.slice(index + 1)) {
          assert.ok(
            !overlap(one.box, other.box),
            `“${one.text}” and “${other.text}” overlap`,
          );
        }
      }
    }
  }));

/**
 * Windows of a CLI that says what it does and asks, as Claude Code does. `open` opens one, `works`,
 * `asks` and `rests` have it do that, and wait until the page knows.
 */
function speakers(app) {
  const orders = (name) => join(app.home, `${name}-orders`);
  const say = async (name, status, ...said) => {
    appendFileSync(orders(name), `${JSON.stringify(said)}\n`);
    await waitFor(
      `${name} to be ${status}`,
      async () => (await app.told(name)).status === status,
    );
  };
  const bash = (command) => ({ tool_name: "Bash", tool_input: { command } });
  return {
    open: (name, folder = app.project) =>
      app.openWindow({
        command: app.program("hooked.mjs", orders(name)),
        folder,
        name,
        detection: "claude-code",
      }),
    works: (name, command) =>
      say(
        name,
        "running",
        "Working\u2026 (esc to interrupt)",
        "PreToolUse",
        bash(command),
      ),
    asks: (name, command) =>
      say(
        name,
        "waiting_approval",
        "Do you want to go on?",
        "PermissionRequest",
        bash(command),
      ),
    rests: (name) => say(name, "waiting_input", "\u276f\u00a0", "Stop", {}),
  };
}

const NEXT = button("Next window needing you", SIDEBAR);

/** The rows of the list, top to bottom, each with the name and the status it is called by. */
function listed(page) {
  return page.run(
    `return [...document.querySelectorAll("aside li button[aria-labelledby]")].map((row) => {
       const { top, height } = row.getBoundingClientRect();
       const said = document.getElementById(row.getAttribute("aria-labelledby")).textContent.trim();
       const [name, status] = said.split(", ");
       return { name, status, top, height, text: row.innerText };
     });`,
  );
}

const namesOf = (rows) => rows.map(({ name }) => name);

/** Has the page's clock stand still at `atMs`, in milliseconds since the Unix epoch. */
function stopClock(page, atMs) {
  return page.run("const [atMs] = arguments; Date.now = () => atMs;", atMs);
}

/** What the element `wanted` is filled with, and whether it glows. */
async function lightOf(page, wanted) {
  return page.run(
    `const { backgroundColor, boxShadow } = getComputedStyle(arguments[0]);
     return { fill: backgroundColor, glows: boxShadow !== "none" };`,
    await page.find(wanted),
  );
}

/** How far the glow of the element `wanted` reaches above it, and how far up its list is drawn. */
async function glowOf(page, wanted) {
  return page.run(
    `const [element] = arguments;
     let list = element.parentElement;
     while (getComputedStyle(list).overflowY === "visible") list = list.parentElement;
     const { boxShadow } = getComputedStyle(element);
     const [, down, blur, spread] = (boxShadow.match(/-?[\\d.]+(?=px)/g) ?? [0, 0, 0, 0]).map(Number);
     return {
       reach: blur + spread - down,
       room: element.getBoundingClientRect().top - list.getBoundingClientRect().top,
     };`,
    await page.find(wanted),
  );
}

/** How many pixels of the screen have a color that only a lit lamp has. */
async function litPixels(page) {
  const lamps = await page.run(
    `const probe = document.createElement("i");
     document.body.append(probe);
     const colours = ["--lamp", "--lamp-weak", "--lamp-weak-line"].map((lamp) => {
       probe.style.color = "var(" + lamp + ")";
       return getComputedStyle(probe).color.match(/\\d+/g).map(Number);
     });
     probe.remove();
     return colours;`,
  );
  let pixels = 0;
  for (const lamp of lamps) pixels += (await page.look(lamp)).pixels;
  return pixels;
}

async function areReadable(page, where, theme, options) {
  assert.deepEqual(
    (await page.contrasts(where, options)).filter(
      ({ contrast }) => contrast < 4.5,
    ),
    [],
    `too faint in the ${theme} theme`,
  );
}

test("the windows that wait are on top, the longest wait first, and get brighter the longer they wait", () =>
  withApp("waiting-list", async (app) => {
    const { page } = app;
    await app.connected();
    const { open, works, asks } = speakers(app);
    const waiting = [1, 2, 3, 4, 5, 6].map((n) => `waiter ${n}`);
    // Opened in another order than the one they will ask in.
    for (const name of [...waiting.toReversed(), "worker"]) await open(name);
    const { command } = recorder(app, "ready");
    await app.openWindow({ command, folder: app.project, name: "idler" });
    await works("worker", "npm run build");
    for (const name of waiting) await works(name, "npm test");
    await waitFor("the window without work to be idle", async () =>
      (await listed(page)).some(
        ({ name, status }) => name === "idler" && status === "Idle",
      ),
    );

    // Nobody waits: the busy windows, then the idle one, and no lamp anywhere.
    assert.deepEqual(namesOf(await listed(page)), [
      ...waiting.toReversed(),
      "worker",
      "idler",
    ]);
    assert.deepEqual(await page.shown(NEXT), []);
    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      await app.capture(`nobody-${theme.toLowerCase()}`);
      assert.equal(await litPixels(page), 0, `a lamp is lit (${theme})`);
      await areReadable(page, SIDEBAR, theme);
    }

    for (const [index, name] of waiting.entries()) {
      await asks(name, `task ${index + 1}`);
      if (index !== 4) continue;
      // Up to five, each is a card that says what it asks.
      await page.find(part("heading", "5 waiting for you", SIDEBAR));
      for (const [i, { text }] of (await listed(page)).slice(0, 5).entries())
        assert.match(text, new RegExp(`Needs approval\\s+Bash: task ${i + 1}`));
      await app.capture("five");
    }
    await page.find(part("heading", "6 waiting for you", SIDEBAR));
    const six = await listed(page);
    assert.deepEqual(namesOf(six), [...waiting, "worker", "idler"]);
    // From six on, three cards and a line for each of the others.
    const [line] = six.slice(-1);
    for (const [index, { name, height, text }] of six.slice(0, 6).entries()) {
      const isCard = index < 3;
      assert.equal(height > line.height * 1.5, isCard, `${name}: ${height}`);
      assert.equal(/Needs approval/.test(text), isCard, text);
      assert.match(text, /Just now|\d+ min/);
    }

    // The third wait's own start, so how long the test takes does not count.
    const { asked } = await app.told("waiter 3");
    const lights = new Map();
    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      for (const minutes of [0, 4, 10]) {
        await stopClock(page, asked + minutes * 60_000);
        const waited = minutes === 0 ? "Just now" : `${minutes} min`;
        await waitFor(`${waited} on the last card`, async () => {
          const [, , last] = await listed(page);
          return last.text.includes(waited);
        });
        await app.capture(`${theme.toLowerCase()}-${minutes}-minutes`);
        await areReadable(page, SIDEBAR, theme);
        lights.set(minutes, await lightOf(page, row("waiter 3")));
      }
      const { reach, room } = await glowOf(page, row("waiter 1"));
      assert.ok(reach > 0, `the first card has no glow (${theme})`);
      assert.ok(reach <= room, `glow of ${reach} in ${room} (${theme})`);
      const [outline, weak, strong] = [0, 4, 10].map((m) => lights.get(m));
      assert.equal(outline.fill, "rgba(0, 0, 0, 0)", "a new wait is filled");
      assert.equal(new Set([outline, weak, strong].map((l) => l.fill)).size, 3);
      assert.deepEqual(
        [outline, weak, strong].map(({ glows }) => glows),
        [false, false, true],
      );
    }

    // The next window is the longest wait, then the one after it.
    await page.click(NEXT);
    await page.find(frame("waiter 1"));
    await page.click(NEXT);
    await page.find(frame("waiter 2"));
    // One that is answered goes back to the others at work, once the pointer is not on the list.
    await page.clickAt(...middleOf(await page.box(frame("waiter 2"))), 0);
    await works("waiter 1", "npm test");
    await page.find(part("heading", "5 waiting for you", SIDEBAR));
    assert.deepEqual(namesOf(await listed(page)).slice(0, 7), [
      ...waiting.slice(1),
      "waiter 1",
      "worker",
    ]);
    await app.capture("one-answered");
  }));

for (const reducedMotion of [false, true]) {
  const how = reducedMotion ? ", where the system asks for less motion" : "";
  test(`a finished window that was looked at and left is kept under Seen, unlit, until it finishes again${how}`, () =>
    withApp(
      reducedMotion ? "seen-still" : "seen",
      async (app) => {
        const { page } = app;
        await app.connected();
        const { open, works, asks, rests } = speakers(app);
        for (const name of ["first", "second", "busy"]) {
          await open(name);
          await works(name, "npm test");
        }
        const waiting = (count) =>
          part("heading", `${count} waiting for you`, SIDEBAR);
        const seen = (count) =>
          part("heading", new RegExp(`^Seen\\s*${count}$`), SIDEBAR);
        /** The names of the rows, those said to be seen marked with a star. */
        const rows = () =>
          page.run(
            `return [...document.querySelectorAll("aside li button[aria-labelledby]")].map((row) => {
               const said = document.getElementById(row.getAttribute("aria-labelledby")).textContent.trim();
               return said.split(", ")[0] + (/, seen$/.test(said) ? "*" : "");
             }).join();`,
          );
        const leaveList = async (name) =>
          page.clickAt(...middleOf(await page.box(frame(name))), 0);
        const isWholeEverywhere = async (where, theme) => {
          assert.equal(await page.sticksOut(), 0, theme);
          await areReadable(page, where, theme);
        };

        await rests("first");
        await rests("second");
        await page.find(waiting(2));
        assert.equal(await rows(), "first,second,busy");
        assert.deepEqual(
          await page.shown(part("heading", /^Seen/, SIDEBAR)),
          [],
        );

        // Looked at, it stays as it is; left, it is no longer counted, and moves once the pointer is off the list.
        await page.click(NEXT);
        await page.find(frame("first"));
        await leaveList("first");
        await page.find(waiting(2));
        assert.equal(await rows(), "first,second,busy");
        const spot = middleOf(await page.box(row("busy")));
        await page.clickAt(...spot, 0);
        await page.clickAt(...spot);
        await page.find(frame("busy"));
        await page.find(waiting(1));
        assert.equal(await rows(), "first*,second,busy");
        await app.capture("held");
        await leaveList("busy");
        await page.find(seen(1));
        assert.equal(await rows(), "second,first*,busy");
        const [, line] = await listed(page);
        assert.match(
          line.text.trim(),
          /^first\s+Needs input\s+(Just now|\d+ min)$/,
        );
        await app.capture("one-seen");

        // The next window is the one that was not looked at, and a page is a way to leave it too.
        await page.click(NEXT);
        await page.find(frame("second"));
        await page.find(waiting(1));
        await page.click(button("See all windows", frame("second")));
        await page.find(button("second, Needs input, seen", MAP));
        await page.click(button(/^Back to one/, MAP));
        await page.waitGone(MAP);
        await leaveList("second");
        await page.find(seen(2));
        assert.equal(await rows(), "first*,second*,busy");
        // The keyboard gets to them as to any row.
        await page.run("arguments[0].focus()", await page.find(row("second")));
        await page.chord([], KEYS.up);
        await focusIsOn(page, /^first\s/);
        await page.chord([], KEYS.enter);
        await page.find(frame("first"));

        const search = part("dialog", "Go to window");
        // How it looks in both themes is told once; less motion changes how it moves.
        for (const theme of reducedMotion ? ["Dark"] : ["Light", "Dark"]) {
          const shot = theme.toLowerCase();
          await app.chooseTheme(theme);
          // No lamp anywhere: the list, the header, the search, every window at once and the strip.
          await page.click(row("first"));
          await leaveList("first");
          await app.capture(`${shot}-list`);
          assert.equal(await litPixels(page), 0, `a lamp is lit (${theme})`);
          await isWholeEverywhere(SIDEBAR, theme);
          await page.click(button(/^Go to window…/, SIDEBAR));
          await page.find(search);
          await app.capture(`${shot}-search`);
          assert.equal(await litPixels(page), 0, `the search (${theme})`);
          await page.chord([], KEYS.escape);
          await page.waitGone(search);
          await page.click(button("See all windows", frame("first")));
          await page.reach(button(/^first, /, MAP));
          await app.capture(`${shot}-all`);
          assert.equal(await litPixels(page), 0, `See all (${theme})`);
          await isWholeEverywhere(MAP, theme);
          await page.click(button(/^Back to one/, MAP));
          await page.waitGone(MAP);

          const { width } = await page.box(SIDEBAR);
          await setListWidth(page, 200);
          await app.capture(`${shot}-narrow-list`);
          await isWholeEverywhere(SIDEBAR, theme);
          await setListWidth(page, width);
          await page.layOut(800, 600);
          await page.find(button("Show the window list", SIDEBAR));
          await app.capture(`${shot}-strip`);
          assert.match(
            (await page.drawn(SIDEBAR)).map(({ text }) => text).join(" "),
            /\b0\b/,
          );
          assert.equal(await litPixels(page), 0, `the strip (${theme})`);
          await isWholeEverywhere(SIDEBAR, theme);
          await page.click(button("See all windows", frame("first")));
          await page.reach(button(/^first, /, MAP));
          await app.capture(`${shot}-small-all`);
          await isWholeEverywhere(MAP, theme);
          await page.click(button(/^Back to one/, MAP));
          await page.waitGone(MAP);
          await page.click(button("Show the window list", SIDEBAR));
          await page.find(seen(2));
          await app.capture(`${shot}-strip-list`);
          await isWholeEverywhere(SIDEBAR, theme);
          await page.click(row("second"));
          await page.find(frame("second"));
          await page.layOut(1200, 600);
          await page.find(seen(2));
        }

        // With no other to go to, the next window is a seen one, and the filter keeps them.
        await page.click(NEXT);
        await page.find(frame("first"));
        await page.click(button("Needs you", SIDEBAR));
        await leaveList("first");
        await waitFor(
          "only what waits",
          async () => (await rows()) === "first*,second*",
        );
        await page.click(button("Needs you", SIDEBAR));
        await leaveList("first");
        await page.click(row("busy"));
        await leaveList("busy");

        // It finishes again while the user is in another application, and the click that brings yagura
        // forward goes on from it, so nobody saw it yet. The page is told so, and no window takes the front.
        await works("first", "npm run build");
        await page.click(row("first"));
        await leaveList("first");
        await page.run('window.dispatchEvent(new Event("blur"));');
        await rests("first");
        await page.find(waiting(1));
        await page.run('window.dispatchEvent(new Event("focus"));');
        await page.run("arguments[0].click()", await page.find(row("busy")));
        await page.find(frame("busy"));
        await page.find(waiting(1));
        await page.find(seen(1));
        assert.equal(await rows(), "first,second*,busy");
        assert.ok((await litPixels(page)) > 0, "no lamp is lit");
        await app.capture("finished-again");

        // A question stays lit however often it is looked at.
        await asks("busy", "deploy");
        await page.click(row("second"));
        await leaveList("second");
        await page.find(waiting(2));
        assert.equal(await rows(), "first,busy,second*");

        // Back at yagura, a look counts again; a window that closes leaves its row unlit.
        await page.click(row("first"));
        await leaveList("first");
        const busy = middleOf(await page.box(row("busy")));
        await page.clickAt(...busy, 0);
        await page.clickAt(...busy);
        await page.find(waiting(1));
        const invoke = (command, args) =>
          page.run(
            "return globalThis.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]);",
            command,
            args,
          );
        const windows = await invoke("list_windows");
        const { window_id } = windows.find(({ name }) => name === "busy");
        await invoke("close_window", { window_id, force: true });
        await waitFor("the closed window's row to be unlit", () =>
          page.run(
            `const row = document.querySelector("aside li [aria-disabled]");
             return row?.dataset.windowId === arguments[0] && row.dataset.lamp === undefined;`,
            window_id,
          ),
        );
      },
      { reducedMotion },
    ));
}

test("in a narrow application a strip keeps how many windows wait and the way to the next one", () =>
  withApp("strip", async (app) => {
    const { page } = app;
    await app.connected();
    const { open, works, asks } = speakers(app);
    for (const name of ["first", "second", "busy"]) {
      await open(name);
      await works(name, "npm test");
    }
    const isOpen = async () => (await page.shown(row("busy"))).length > 0;
    const count = async () =>
      (await page.drawn(SIDEBAR)).map(({ text }) => text).join(" ");
    const opener = button("Show the window list", SIDEBAR);

    await page.layOut(800, 600);
    const strip = await page.box(SIDEBAR);
    assert.ok(strip.width < 80, `the strip is ${strip.width} wide`);
    assert.equal(await isOpen(), false);
    assert.match(await count(), /\b0\b/);
    assert.equal(await litPixels(page), 0);
    await app.capture("nobody");

    await asks("first", "one");
    await asks("second", "two");
    for (const theme of ["Light", "Dark"]) {
      await page.layOut(1200, 600);
      await app.chooseTheme(theme);
      await page.layOut(800, 600);
      await page.find(opener);
      assert.match(await count(), /\b2\b/);
      assert.ok((await page.drawn(SIDEBAR)).every(isWhole));
      await app.capture(`waiting-${theme.toLowerCase()}`);
      assert.equal(await page.sticksOut(), 0);
      await areReadable(page, SIDEBAR, theme);
    }
    await page.click(NEXT);
    await page.find(frame("first"));
    await page.click(NEXT);
    await page.find(frame("second"));

    // The list opens over the windows, which keep their size, and goes when a window is chosen.
    const before = await page.box(frame("second"));
    await page.click(opener);
    await page.find(row("busy"));
    await app.capture("list");
    assert.deepEqual(await page.box(frame("second")), before);
    assert.equal(await page.sticksOut(), 0);
    // A row's menu and the dialog it opens are drawn outside the list, yet belong to it.
    const more = await page.run(
      `return arguments[0].closest("li").querySelector('[aria-label="Window menu"]');`,
      await page.find(row("busy")),
    );
    await page.clickAt(...middleOf(await page.boxOf(more)));
    await page.click(part("menuitem", "Rename…"));
    const dialog = part("dialog", "Rename window");
    await page.click(button("Cancel", dialog));
    await page.waitGone(dialog);
    assert.ok(await isOpen(), "the list closed with the menu of its row");
    await page.click(row("busy"));
    await page.find(frame("busy"));
    await waitFor("the list to close", async () => !(await isOpen()));

    // With enough room the list is back.
    await page.run("arguments[0].focus()", await page.find(opener));
    await page.layOut(1200, 600);
    const back = await page.find(row("busy"));
    await page.find(part("heading", "2 waiting for you", SIDEBAR));
    await waitFor("the focus on the window that is shown", () =>
      page.run("return document.activeElement === arguments[0]", back),
    );
  }));

test("everything in the list of windows can be done with the keyboard alone", () =>
  withApp("keyboard", async (app) => {
    const { page } = app;
    await app.connected();
    const { open, works, asks } = speakers(app);
    for (const name of ["asker", "one", "two"]) {
      await open(name);
      await works(name, "npm test");
    }
    await asks("asker", "deploy");

    const focused = () =>
      page.run(
        `const at = document.activeElement;
         const named = document.getElementById(at.getAttribute("aria-labelledby"));
         return (named?.textContent ?? at.getAttribute("aria-label") ?? at.innerText).trim();`,
      );
    const isOn = (what) =>
      waitFor(`the focus on ${what}`, async () => {
        const now = await focused();
        if (what.test(now)) return true;
        throw new Error(`it is on ${now}`);
      });
    const isInside = (where) =>
      waitFor("the focus in what was opened", async () =>
        page.run(
          "return arguments[0].contains(document.activeElement)",
          await page.find(where),
        ),
      );
    const press = (key, modifiers = []) => page.chord(modifiers, key);
    /** Presses a key, called `name`, until the focus is on `what`. */
    const pressTo = async (what, name, ...pressed) => {
      const passed = [];
      for (let presses = 0; presses < 12; presses += 1) {
        await press(...pressed);
        passed.push(await focused());
        if (what.test(passed.at(-1))) return;
      }
      assert.fail(`${name} does not reach ${what}: ${passed.join(" | ")}`);
    };
    /** Presses Tab until the focus is on `what`; Shift goes back. */
    const tabTo = (what, back = false) =>
      pressTo(what, "Tab", KEYS.tab, back ? [KEYS.shift] : []);
    const toggleSidebar = () =>
      press("e", [...new Set([...CLIPBOARD_KEYS, KEYS.shift])]);
    const names = async () => namesOf(await listed(page));

    // From the window to its row, along the rows, and to the window that waits.
    await app.clickTerminal("two");
    await toggleSidebar();
    await isOn(/^two, /);
    await press(KEYS.up);
    await isOn(/^one, /);
    await press(KEYS.up);
    await isOn(/^asker, /);
    await app.capture("on-a-card");
    await press(KEYS.enter);
    await page.find(frame("asker"));
    await toggleSidebar();
    await isOn(/^asker, /);

    // The menu of a row, which also moves it.
    await press(KEYS.down);
    await isOn(/^one, /);
    await press(KEYS.f10, [KEYS.shift]);
    await page.find(part("menuitem", "Move down"));
    await pressTo(/^Move down/, "The down key", KEYS.down);
    await press(KEYS.enter);
    await waitFor(
      "the new order",
      async () => (await names()).join() === "asker,two,one",
    );
    await isOn(/^one, /);

    // Above the rows: where to go, and what the list shows.
    await tabTo(/^Chat$/, true);
    await press(KEYS.enter);
    const chat = part("complementary", "Chat");
    await page.find(chat);
    await isInside(chat);
    await press(KEYS.escape);
    await page.waitGone(chat);
    await toggleSidebar();
    await tabTo(/^Board$/, true);
    await press(KEYS.enter);
    await page.find(part("region", "Board"));
    await isOn(/^Board$/);
    await toggleSidebar();
    await tabTo(/^Windows$/, true);
    await press(KEYS.enter);
    await page.waitGone(part("region", "Board"));
    await isInside(frame("asker"));
    await toggleSidebar();
    await isOn(/^asker, /);
    await tabTo(/^Next window needing you$/, true);
    await press(KEYS.enter);
    await page.find(frame("asker"));
    await toggleSidebar();
    await tabTo(/^View: /, true);
    await press(KEYS.enter);
    await page.find(part("menuitemradio", "Arrange freely"));
    await press(KEYS.escape);
    await isOn(/^View: /);
    await tabTo(/^Needs you$/, true);
    await press(" ");
    await waitFor(
      "only what waits",
      async () => (await names()).join() === "asker",
    );
    await press(" ");
    await waitFor("every window", async () => (await names()).length === 3);

    // The rooms and the buttons below the rows.
    await tabTo(/^project \(3\)$/);
    await press(KEYS.enter);
    await waitFor(
      "only what waits, as its room is hidden",
      async () => (await names()).join() === "asker",
    );
    await app.capture("room-hidden");
    await press(KEYS.enter);
    await waitFor("every window", async () => (await names()).length === 3);
    await tabTo(/^Room actions$/);
    await press(KEYS.enter);
    await page.find(part("menuitem", "Open chat"));
    await press(KEYS.escape);
    await isOn(/^Room actions$/);
    await tabTo(/^Go to window…/);
    await tabTo(/^New window$/);
    await press(KEYS.enter);
    await page.find(part("dialog", "New window"));
    await press(KEYS.escape);
    await page.waitGone(part("dialog"));
    await tabTo(/^Notifications/);
    await press(KEYS.enter);
    const notifications = part("dialog", "Notifications");
    const besideSidebar = (await page.box(SIDEBAR)).right;
    await waitFor(
      "the notifications beside the sidebar",
      async () => (await page.box(notifications)).left >= besideSidebar,
    );
    await app.capture("notifications");
    await press(KEYS.escape);
    await page.waitGone(notifications);
    await isOn(/^Notifications/);
    await tabTo(/^Settings$/);
    await press(KEYS.enter);
    const settings = part("region", "Settings");
    await page.find(settings);
    await press(KEYS.escape);
    await page.waitGone(settings);
    await toggleSidebar();

    // The divider beside the list, whose arrow keys set how wide the list is.
    await tabTo(/^Window list width$/);
    const { width } = await page.box(SIDEBAR);
    await press(KEYS.right);
    await waitFor(
      "a wider list",
      async () => (await page.box(SIDEBAR)).width > width,
    );
    await app.capture("wider");
    await press(KEYS.left);
    await waitFor(
      "the width it had",
      async () => (await page.box(SIDEBAR)).width === width,
    );

    // A focused row keeps the focus when its window starts to wait and it moves up.
    await toggleSidebar();
    await press(KEYS.down);
    await isOn(/^two, /);
    await asks("two", "publish");
    await isOn(/^two, Needs approval/);

    // A button that the strip has too keeps the focus, and the strip's own takes it over from a row.
    await tabTo(/^Board$/, true);
    await page.layOut(800, 600);
    await page.find(button("Show the window list", SIDEBAR));
    await isOn(/^Board$/);
    await page.layOut(1200, 600);
    await page.find(row("two"));
    await isOn(/^Board$/);
    await tabTo(/^two, /);
    await page.layOut(800, 600);
    await isOn(/^Show the window list$/);
    // Its buttons work as those of the list do, also with the list open over the windows.
    await tabTo(/^Settings$/);
    await press(KEYS.enter);
    await page.find(settings);
    await toggleSidebar();
    await tabTo(/^Notifications/);
    await press(KEYS.enter);
    await page.find(notifications);
    assert.equal((await names()).length, 3, "the list closed under them");
    await press(KEYS.escape);
    await page.waitGone(notifications);
    await isOn(/^Notifications/);
    await tabTo(/^Windows$/, true);
    await press(KEYS.enter);
    await page.waitGone(settings);
    await waitFor(
      "the list to close",
      async () => (await names()).length === 0,
    );

    // It opens the list over the windows and closes it.
    await app.clickTerminal("asker");
    await toggleSidebar();
    await isOn(/^asker, /);
    await press(KEYS.escape);
    await isOn(/^Show the window list$/);
    assert.deepEqual(await names(), []);
    await tabTo(/^Next window needing you$/);
    await press(KEYS.enter);
    await page.find(frame("two"));
    await toggleSidebar();
    await isOn(/^two, /);
    await press(KEYS.enter);
    await waitFor(
      "the list to close",
      async () => (await names()).length === 0,
    );
  }));

for (const reducedMotion of [false, true]) {
  const how = reducedMotion
    ? "changes places at once where the system asks for less motion"
    : "slides to its new place";
  const name = reducedMotion ? "still" : "moving";
  test(`a window that starts to wait ${how}`, () =>
    withApp(
      name,
      async (app) => {
        const { page } = app;
        await app.connected();
        const { open, works, asks } = speakers(app);
        for (const window of ["upper", "lower"]) {
          await open(window);
          await works(window, "npm test");
        }
        // Every place and every running animation the rows are seen with, frame by frame.
        await page.run(
          `const seen = (globalThis.seen = { moving: 0, tops: [] });
           const look = () => {
             seen.moving = Math.max(seen.moving, document.getAnimations().length);
             const rows = [...document.querySelectorAll("aside li button[data-window-id]")];
             const row = rows.find((each) => each.innerText.includes("lower"));
             const top = row?.getBoundingClientRect().top;
             if (top !== undefined && top !== seen.tops.at(-1)) seen.tops.push(top);
             requestAnimationFrame(look);
           };
           look();`,
        );
        const drawn = await page.find(row("lower"));
        await asks("lower", "deploy");
        await page.find(part("heading", "1 waiting for you", SIDEBAR));
        assert.ok(
          await page.run("return arguments[0].isConnected", drawn),
          "the row was drawn anew, so a press on it as it moves is lost",
        );
        // The screenshot waits for the end of what moves.
        await app.capture("moved");
        const seen = await page.run("return globalThis.seen");
        assert.deepEqual(namesOf(await listed(page)), ["lower", "upper"]);
        if (reducedMotion) {
          // So do the pages, and the strip and the list.
          await page.click(button("Board", SIDEBAR));
          await page.find(part("region", "Board"));
          await page.layOut(800, 600);
          await page.click(button("Windows", SIDEBAR));
          await page.waitGone(part("region", "Board"));
          await page.click(button("Show the window list", SIDEBAR));
          await page.find(row("lower"));
          const { moving } = await page.run("return globalThis.seen");
          assert.equal(moving, 0, "something moved with the place");
          assert.equal(seen.moving, 0, "something moved");
          assert.equal(seen.tops.length, 2, `it was at ${seen.tops}`);
        } else {
          assert.ok(seen.moving > 0, "nothing moved");
          assert.ok(seen.tops.length > 2, `it was at ${seen.tops} only`);
        }
      },
      { reducedMotion },
    ));
}

test("no row of the list moves or becomes another window while the pointer is on the list", () =>
  withApp("held", async (app) => {
    const { page } = app;
    await app.connected();
    const { open, works, asks } = speakers(app);
    for (const name of ["one", "two", "three", "four"]) {
      await open(name);
      await works(name, "npm test");
    }
    // Without a detection it is at work while it prints and idle after, by its name only.
    const prints = join(app.home, "prints");
    for (const name of ["printer", "shell"])
      await app.openWindow({
        command: app.program("hooked.mjs", prints),
        folder: app.project,
        name,
      });
    const names = async () => namesOf(await listed(page));
    const listIs = (what, wanted) =>
      waitFor(what, async () => (await names()).join() === wanted);
    const all = "one,two,three,four,printer,shell";
    await waitFor("both to be idle", async () =>
      (await listed(page)).slice(4).every(({ status }) => status === "Idle"),
    );
    /** Moves the pointer onto the row called `name`, and answers where that is. */
    const pointAt = async (name) => {
      const { left, top, bottom } = await page.boxOf(
        await page.find(row(name)),
      );
      const spot = { x: left + 20, y: (top + bottom) / 2 };
      await page.clickAt(spot.x, spot.y, 0);
      return spot;
    };
    const away = async () => {
      const { x, y } = await app.firstLine("two");
      await page.clickAt(x, y, 0);
      // It outlasts the pointer a little, and would take the next press beside the list.
      await page.waitGone(part("tooltip"));
    };
    const invoke = (command, args) =>
      page.run(
        "return globalThis.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]);",
        command,
        args,
      );
    // WebKitGTK's driver takes a heading that can be cut short for one that is not on screen.
    const reads = (words) =>
      waitFor(words, async () =>
        (await page.drawn(SIDEBAR)).some(({ text }) => text.trim() === words),
      );

    const spot = await pointAt("two");
    // Every place each row is seen at, frame by frame.
    await page.run(
      `const places = (globalThis.places = {});
       const look = () => {
         for (const row of document.querySelectorAll("aside li button[data-window-id]")) {
           const { left, top, width, height } = row.getBoundingClientRect();
           (places[row.dataset.windowId] ??= new Set()).add([left, top, width, height].join());
         }
         globalThis.looking = requestAnimationFrame(look);
       };
       look();`,
    );
    await asks("four", "deploy");
    await reads("1 waiting for you");
    await asks("one", "rm -rf build");
    await reads("2 waiting for you");
    appendFileSync(prints, `${JSON.stringify(["a\nb\nc\nd"])}\n`);
    await waitFor("the output", async () =>
      (await listed(page)).slice(4).some(({ status }) => status === "Running"),
    );
    /** Ends the window called `name`, whose row the list keeps. */
    const end = async (name) => {
      const windows = await invoke("list_windows");
      const { window_id } = windows.find((each) => each.name === name);
      await invoke("close_window", { window_id, force: true });
      await waitFor(`${name} to be told closed`, () =>
        page.run(
          `return document.querySelector("aside li [aria-disabled]")?.dataset.windowId === arguments[0];`,
          window_id,
        ),
      );
    };
    await end("three");
    await invoke("open_window", {
      command: app.program("hooked.mjs", join(app.home, "none")),
      cwd: app.project,
      name: "late",
    });
    // The room counts it, though the list does not have it yet.
    await page.find(button(/\(6\)$/, SIDEBAR));
    await app.capture("held");
    const places = await page.run(
      `cancelAnimationFrame(globalThis.looking);
       return Object.values(globalThis.places).map((seen) => [...seen]);`,
    );
    assert.equal(places.length, 6);
    for (const seen of places) assert.equal(seen.length, 1, seen.join(" | "));
    assert.equal((await names()).join(), all);

    // A press goes to the window the pointer was put on; away from the list all is in its place.
    await page.clickAt(spot.x, spot.y);
    await page.find(frame("two"));
    assert.equal((await names()).join(), all);
    await away();
    await listIs("the order", "four,one,two,printer,shell,late");

    // Who types is not about to press, wherever the pointer was left.
    await app.clickTerminal("two");
    await pointAt("two");
    await works("four", "npm test");
    await reads("1 waiting for you");
    assert.equal((await names())[0], "four");
    await page.type("x");
    await listIs("the order while typing", "one,two,four,printer,shell,late");

    // The heading of the windows that wait takes as much room when none does, however narrow the list.
    await away();
    await setListWidth(page, 200);
    await pointAt("two");
    const topOf = async () => (await page.boxOf(await page.find(row("two")))).top;
    const before = await topOf();
    await works("one", "npm test");
    await reads("0 waiting for you");
    assert.equal(await topOf(), before);
    const [shownWide, wide] = await page.run(
      `const { clientWidth, scrollWidth } = document.querySelector("aside ul").parentElement;
       return [clientWidth, scrollWidth];`,
    );
    assert.equal(wide, shownWide, "the list scrolls sideways");
    await app.capture("held-none-waiting");
    await away();

    // What the list says in place of rows is not held.
    await page.click(button("Needs you", SIDEBAR));
    await page.click(button("Show all windows", SIDEBAR));
    await page.find(row("late"));

    // The row the focus goes to does not take the press on the row of a closed window.
    await pointAt("two");
    await page.run("arguments[0].focus()", await page.find(row("shell")));
    await end("shell");
    await page.chord([], " ");
    await page.waitGone(row("shell"));
    await page.find(frame("two"));
  }));

/** What the header of the window called `name` is. */
const header = (name) => part("group", name, frame(name));

const wordsOf = (drawn) =>
  drawn.map(({ text }) => text).filter((text) => text !== "");

/** What the focus is on, by what it is called. */
function focusedOn(page) {
  return page.run(
    `const at = document.activeElement;
     const label = at.querySelector(".popup-menu__label");
     return (at.getAttribute("aria-label") ?? label?.innerText ?? at.innerText).trim();`,
  );
}

/** Waits until the focus is on what is called `what`. */
function focusIsOn(page, what) {
  return waitFor(`the focus on ${what}`, async () => {
    const now = await focusedOn(page);
    if (what.test(now)) return true;
    throw new Error(`it is on ${now}`);
  });
}

test("the header of a window tells its name, where it runs, its state and since when, and its menu the rest", () =>
  withApp("header", async (app) => {
    const { page } = app;
    await app.connected();
    const { open, works, asks } = speakers(app);
    const name = "release-notes-writer";
    await open("other");
    await open(name);
    await works(name, "npm test");
    const menu = button("Window menu", frame(name));
    const chat = part("complementary", "Chat");
    const isInView = async (step) => {
      const drawn = await page.drawn(header(name));
      const [said] = drawn.filter(({ text }) => text === name);
      assert.ok(said !== undefined && isWhole(said), `${step}: no whole name`);
      const frameBox = await page.box(frame(name));
      const menuBox = await page.box(menu);
      assert.ok(menuBox.right <= frameBox.right, `${step}: “⋯” is cut off`);
      assert.equal(await page.sticksOut(), 0, step);
      for (const [index, one] of drawn.entries())
        for (const other of drawn.slice(index + 1))
          assert.ok(
            !overlap(one.box, other.box),
            `${step}: “${one.text}” and “${other.text}” overlap`,
          );
      return drawn;
    };

    await page.layOut(1200, 600);
    const { since } = await app.told(name);
    await stopClock(page, since + 12 * 60_000);
    await waitFor("the time", async () =>
      wordsOf(await page.drawn(header(name))).includes("12 min"),
    );
    const drawn = await isInView("wide");
    assert.deepEqual(wordsOf(drawn), [
      name,
      "project",
      "Running",
      "12 min",
      "See all",
    ]);
    // The icons of the state, of the button and of the menu.
    assert.equal(drawn.length, 5 + 3);
    await app.capture("running");

    // What went from the header, and every operation there is.
    await page.click(menu);
    await focusIsOn(page, /^Rename…$/);
    const items = wordsOf(await page.drawn(part("menu")));
    for (const item of [
      "Theme",
      "Rename…",
      "Interrupt",
      "See all windows",
      "Close…",
      "Window ID",
      "Folder",
      "Room",
      app.project,
    ])
      assert.ok(items.includes(item), `no ${item} in ${items}`);
    assert.ok(items.some((item) => /^w[0-9a-z]{8}$/.test(item)));
    // It is headed by the window, and the theme is below what is done with it.
    assert.equal(items[0], name);
    const order = ["Rename…", "Close…", "Theme", "Window ID"];
    assert.deepEqual(
      items.filter((item) => order.includes(item)),
      order,
    );
    await app.capture("menu");
    await page.type(KEYS.escape);
    await page.waitGone(part("menu"));
    await focusIsOn(page, /^Window menu$/);

    // A press outside closes it as well, and one on nothing gives the focus back.
    await page.click(menu);
    await focusIsOn(page, /^Rename…$/);
    const nothing = part("heading", "Rooms", SIDEBAR);
    await page.clickAt(...middleOf(await page.box(nothing)));
    await page.waitGone(part("menu"));
    await focusIsOn(page, /^Window menu$/);

    // The longer it waits, the brighter its state is lit.
    await asks(name, "deploy");
    const wait = await app.told(name);
    const lit = async () =>
      page.run(
        `return [...arguments[0].querySelectorAll("*")].map((each) => getComputedStyle(each))
           .filter(({ backgroundColor, boxShadow }) => boxShadow !== "none").length;`,
        await page.find(header(name)),
      );
    for (const theme of ["Light", "Dark"]) {
      await page.layOut(1200, 600);
      await app.chooseTheme(theme);
      for (const [minutes, glowing] of [
        [1, 0],
        [5, 0],
        [14, 1],
      ]) {
        await stopClock(page, wait.asked + minutes * 60_000);
        await waitFor("the time", async () =>
          wordsOf(await page.drawn(header(name))).includes(`${minutes} min`),
        );
        await areReadable(page, header(name), theme);
        assert.equal(await lit(), glowing, `after ${minutes} minutes`);
        await app.capture(`${theme.toLowerCase()}-${minutes}`);
      }
      await page.click(menu);
      await page.find(part("menu"));
      await areReadable(page, part("menu"), theme, { withUnavailable: true });
      await page.type(KEYS.escape);
      await page.waitGone(part("menu"));

      // On the smallest screen, with Chat beside the window.
      await page.click(button("Chat", SIDEBAR));
      await page.find(chat);
      for (const width of [1200, 800]) {
        await page.layOut(width, 600);
        const step = `${theme.toLowerCase()}-chat-${width}`;
        await isInView(step);
        await app.capture(step);
        await areReadable(page, header(name), theme);
        const chatBox = await page.box(chat);
        assert.ok((await page.box(menu)).right <= chatBox.left, step);
        await page.click(menu);
        await page.find(part("menuitem", "Close…"));
        await page.type(KEYS.escape);
        await page.waitGone(part("menu"));
      }
      await page.click(button("Close chat", chat));
      await page.waitGone(chat);
    }

    // Every window, and this one alone again.
    await page.layOut(1200, 600);
    await page.click(button("See all windows", frame(name)));
    await page.find(button(/^other, /, MAP));
    await app.capture("all");
    await page.click(button(/^Back to one/, MAP));
    await page.waitGone(MAP);
    await page.find(frame(name));
    assert.deepEqual(await page.shown(frame("other")), []);
  }));

/** The file that the window called `name`, opened with `openAsker`, adds its answers to. */
const answersTo = (app, name) => join(app.home, `${name}-answers`);

/** Has the window called `name` ask for the use of `tool`, wherever the user is. */
const order = (app, name, tool) =>
  appendFileSync(`${answersTo(app, name)}-orders`, `${tool}\n`);

/** What a request says of the time it is still open for. */
const TIME_LEFT = /^Denied automatically in (\d+) s$/;

/** Waits until what is asked takes a click, which its buttons, or a menu, say of themselves. */
async function settled(page, asked) {
  await waitFor("the request to take a click", async () =>
    page.run(
      `const takes = "[data-takes-answer]";
       return arguments[0].matches(takes) || arguments[0].querySelector(takes) !== null;`,
      await page.find(asked),
    ),
  );
}

/** Opens a window that asks yagura for what each line typed into it names; answers go to a file. */
async function openAsker(app, name = "asker", helper = "helper") {
  const answers = answersTo(app, name);
  const bridge = join(process.env.E2E_BIN_DIR, "yagura-mcp");
  await app.openWindow({
    command: app.program("asker.mjs", bridge, helper, answers),
    folder: app.project,
    name,
  });
  await app.page.find(row(helper));
  await showWindow(app.page, name);
  /** Waits for the answer after the first `count` and returns it. */
  return async (count) => {
    await waitFor("the answer", () => lines(answers).length > count);
    return lines(answers)[count];
  };
}

test("what yagura asks for the window in view is allowed or denied in a band over it", () =>
  withApp("band", async (app) => {
    const { page } = app;
    await app.connected();
    const answer = await openAsker(app);
    const post = part("region", /^asker wants to post/, frame("asker"));
    const closing = part("region", /^asker wants to close/, frame("asker"));

    let count = 0;
    for (const theme of ["Light", "Dark"]) {
      await page.layOut(1200, 600);
      await app.chooseTheme(theme);
      for (const width of [1200, 800]) {
        await page.layOut(width, 600);
        await app.clickTerminal("asker");
        await page.type(`broadcast_chat${KEYS.enter}`);
        await settled(page, post);
        const said = wordsOf(await page.drawn(post));
        for (const word of ["A post to everyone", "Deny", "Allow", TIME_LEFT])
          assert.ok(
            said.some((text) => text.match(word)),
            `no ${word} in ${said}`,
          );
        assert.deepEqual(await page.shown(part("dialog")), []);
        await app.capture(`${theme.toLowerCase()}-${width}`);
        await areReadable(page, post, theme);
        assert.equal(await page.sticksOut(), 0);
        // It lies over the terminal's top, not over the header.
        const { bottom } = await page.box(header("asker"));
        assert.ok((await page.box(post)).top >= bottom - 1);

        const isDenied = width === 800;
        await page.click(button(isDenied ? "Deny" : "Allow", post));
        assert.equal(
          /request was denied/.test(await answer(count)),
          isDenied,
          theme,
        );
        count += 1;
        await page.waitGone(post);
      }
    }

    // Arranged freely, all that is asked can be read in a small window too: in the band as long as
    // it fits with some of the terminal below, else on the card.
    await page.layOut(1200, 600);
    await arrangeFreely(page);
    await page.find(frame("helper"));
    const onCard = part("region", /^asker wants to post/);
    const sizeTo = async (width, height) => {
      const { right, bottom, left, top } = await page.box(frame("asker"));
      const corner = { x: right - 4, y: bottom - 4 };
      await page.drag(corner, width - (right - left), height - (bottom - top));
      await waitFor("the window's new size", async () => {
        const now = await page.box(frame("asker"));
        return (
          Math.abs(now.right - now.left - width) < 2 &&
          Math.abs(now.bottom - now.top - height) < 2
        );
      });
    };
    const ask = async () => {
      await app.clickTerminal("asker");
      await page.type(`broadcast_chat${KEYS.enter}`);
    };
    await sizeTo(320, 260);
    await ask();
    await settled(page, onCard);
    assert.deepEqual(await page.shown(post), []);
    await app.capture("small");
    await page.click(button("Deny", onCard));
    await answer(count);
    count += 1;
    await page.waitGone(onCard);

    await sizeTo(500, 400);
    await ask();
    await settled(page, post);
    assert.equal((await page.shown(onCard)).length, 1, "asked twice");
    const { hidden, lines: linesInView } = await page.run(
      `const [band] = arguments;
       const frame = band.closest("[data-window-frame]").getBoundingClientRect();
       const text = band.querySelector("pre");
       const body = text.closest("[data-approval-body]");
       body.scrollTop = body.scrollHeight;
       const end = document.createRange();
       end.setStart(text.firstChild, text.firstChild.data.length - 1);
       end.setEnd(text.firstChild, text.firstChild.data.length);
       const inside = (part, outer) => {
         const [a, b] = [part.getBoundingClientRect(), outer];
         return a.top >= b.top && a.bottom <= b.bottom && a.left >= b.left && a.right <= b.right;
       };
       const { paddingTop, paddingBottom } = getComputedStyle(body);
       const line = parseFloat(getComputedStyle(text).lineHeight);
       return {
         hidden: [
           ...[...band.querySelectorAll("button, p")].map((each) => [each.innerText, each, frame]),
           ["the end of the body", end, body.getBoundingClientRect()],
           ["the body", body, frame],
         ].filter(([, part, outer]) => !inside(part, outer)).map(([what]) => what),
         lines: (body.clientHeight - parseFloat(paddingTop) - parseFloat(paddingBottom)) / line,
       };`,
      await page.find(post),
    );
    assert.deepEqual(hidden, []);
    assert.ok(linesInView >= 3, `${linesInView} lines of the body`);
    const under = (await page.box(frame("asker"))).bottom;
    assert.ok(under - (await page.box(post)).bottom > 50, "no terminal left");
    await app.capture("fits");

    // Where the user went meanwhile keeps the keyboard once the question is answered.
    const isAnsweredAt = async (place, step) => {
      await page.waitGone(post);
      await settled(page, onCard);
      await app.capture(`over-${step}`);
      await page.click(button("Deny", onCard));
      await answer(count);
      count += 1;
      await page.waitGone(onCard);
      await waitFor("the keyboard where the user went", () =>
        holdsFocus(page, place),
      );
    };
    await showWindow(page, "helper");
    await isAnsweredAt(frame("helper"), "another-window");
    await showWindow(page, "asker");
    await ask();
    await settled(page, post);
    await page.click(button("Settings", SIDEBAR));
    await isAnsweredAt(part("region", "Settings"), "settings");
    await showWindow(page, "asker");
    await chooseInMenu(page, "asker", "Show only this window");
    await page.waitGone(frame("helper"));

    // The map shows no window whole, so what is asked is on the card there.
    await ask();
    await settled(page, post);
    await page.click(button("See all windows", frame("asker")));
    await isAnsweredAt(MAP, "map");
    await page.click(button(/^asker, /, MAP));
    await page.waitGone(MAP);
    // Once the window has grown to its place, a click finds its terminal.
    await page.reach(header("asker"));

    // What cannot be undone says so, and names who asks and the window it is about by their IDs.
    await page.layOut(1200, 600);
    await app.clickTerminal("asker");
    await page.type(`close_window${KEYS.enter}`);
    await settled(page, closing);
    const ids = wordsOf(await page.drawn(closing)).filter((word) =>
      /^w[0-9a-z]{8}$/.test(word),
    );
    assert.equal(new Set(ids).size, 2, `the IDs are ${ids}`);
    await app.capture("close");
    await page.click(button("Allow", closing));
    await page.waitGone(row("helper"));
    await answer(count);
  }));

/** Which ends of what an agent wants to send are in view where the request shows it. */
async function endsInView(page, asked) {
  return page.run(
    `const body = arguments[0].querySelector("[data-approval-body]");
     const around = body.getBoundingClientRect();
     // The pre of what is closed is not drawn; its summary, which opens it, is the last line then.
     const drawn = [...body.querySelectorAll("pre, summary")].filter(
       (part) => !part.matches("details:not([open]) > pre"),
     );
     const isInView = (text, from, to) => {
       const range = document.createRange();
       range.setStart(text, from);
       range.setEnd(text, to);
       const { top, bottom } = range.getBoundingClientRect();
       return top >= around.top && bottom <= around.bottom;
     };
     const last = drawn.at(-1).lastChild;
     const { length } = last.data.trimEnd();
     return {
       start: isInView(drawn[0].firstChild, 0, 1),
       end: isInView(last, length - 1, length),
     };`,
    await page.find(asked),
  );
}

/** What a request says of who asks, of what and for how long that is not all in view. */
async function cutOff(page, asked) {
  return page.run(
    `const [request] = arguments;
     const around = request.getBoundingClientRect();
     const parts = [...request.querySelectorAll("p, button")];
     return parts.filter((part) => {
       if (!part.checkVisibility({ visibilityProperty: true })) return false;
       const range = document.createRange();
       range.selectNodeContents(part);
       return [...range.getClientRects()].some((line) => {
         const [x, y] = [line.x + line.width / 2, line.y + line.height / 2];
         return line.width > 0 && !(
           line.left >= around.left && line.right <= around.right + 1 &&
           line.top >= around.top && line.bottom <= around.bottom + 1 &&
           request.contains(document.elementFromPoint(x, y))
         );
       });
     }).map((part) => part.innerText);`,
    await page.find(asked),
  );
}

/** Has a window that writes down every key it is sent, shown and with the keyboard in it. */
async function openTypist(app) {
  const typist = recorder(app, "ready");
  await app.openWindow({
    command: typist.command,
    folder: app.project,
    name: "typist",
  });
  await showWindow(app.page, "typist");
  await app.clickTerminal("typist");
  /** Whether what is typed still goes to it, wherever the focus was before. */
  typist.isTypedInto = async () => {
    const typed = token();
    await app.page.type(typed);
    await waitFor("the typing in the terminal", () =>
      contents(typist.received).endsWith(typed),
    );
  };
  return typist;
}

const DENIED = /request was denied/;
/** What a request says while there is more to scroll to. */
const MORE = "More below";

test("what another window asks is answered on a card by the keyboard alone, which stays where the user types", () =>
  withApp(
    "card",
    async (app) => {
      const { page } = app;
      await app.connected();
      const answer = await openAsker(app);
      const typist = await openTypist(app);
      const asked = part("region", /^asker wants to post/);
      const press = (key) => page.chord([], key);
      const timeLeft = async () => {
        const said = wordsOf(await page.drawn(asked));
        const left = said.map((text) => TIME_LEFT.exec(text)?.[1]);
        return Number(left.find((seconds) => seconds !== undefined));
      };
      await page.run(
        `globalThis.moving = 0;
         const look = () => {
           globalThis.moving = Math.max(globalThis.moving, document.getAnimations().length);
           requestAnimationFrame(look);
         };
         look();`,
      );

      // It comes up while the user types, and none of the keys goes to it.
      await page.layOut(1200, 600);
      await app.clickTerminal("typist");
      await typist.isTypedInto();
      order(app, "asker", "broadcast_chat");
      await page.type("typed while it comes up ");
      await settled(page, asked);
      await page.type(KEYS.enter);
      await typist.isTypedInto();
      assert.equal(lines(answersTo(app, "asker")).length, 0);

      // It lies over the terminal, below the header, and leaves the rest of it to the user.
      const card = await page.box(asked);
      assert.ok(card.top >= (await page.box(header("typist"))).bottom - 1);
      assert.ok(card.left > (await page.box(frame("typist"))).left + 100);
      await app.clickTerminal("typist");
      await typist.isTypedInto();

      // By the keyboard to the card and back, then through it to the end of what would be posted.
      await page.layOut(800, 400);
      await settled(page, asked);
      await toHeader(page);
      await focusIsOn(page, /^Deny$/);
      await app.capture("focus");
      await toHeader(page);
      await typist.isTypedInto();
      await toHeader(page);
      await focusIsOn(page, /^Deny$/);
      await press(KEYS.tab);
      await focusIsOn(page, /^Allow$/);
      await press(KEYS.tab);
      assert.deepEqual(await endsInView(page, asked), {
        start: true,
        end: false,
      });
      const tellsMore = async () =>
        wordsOf(await page.drawn(asked)).includes(MORE);
      assert.ok(await tellsMore(), "nothing tells of the rest of the post");
      for (let presses = 0; (await tellsMore()) && presses < 100; presses += 1)
        await page.hold(KEYS.down);
      assert.ok(!(await tellsMore()), "the end of the post is not reached");
      assert.ok((await endsInView(page, asked)).end, "yet it is not in view");
      await app.capture("end");

      // The post is there as it was written, and what is sent for it can be opened with the keys.
      const texts = async () =>
        page.run(
          `return [...arguments[0].querySelectorAll("pre")].map((pre) => pre.checkVisibility() && pre.innerText);`,
          await page.find(asked),
        );
      const [post, whole] = await texts();
      const before = await page.box(asked);
      assert.match(post, /^A post to everyone\n1\n2\n[^]*\nThe end of the post$/);
      assert.equal(whole, false);
      await press(KEYS.tab);
      await focusIsOn(page, /^All that is sent$/);
      await press(KEYS.enter);
      await waitFor("all that is sent", async () =>
        (await texts())[1]?.startsWith?.("[yagura chat] {"),
      );
      // Opened, it makes nothing higher: the request stays where it is.
      assert.deepEqual(await page.box(asked), before);
      await app.capture("whole");

      await toHeader(page);
      await typist.isTypedInto();
      await toHeader(page);
      await focusIsOn(page, /^Deny$/);
      await press(KEYS.enter);
      assert.match(await answer(0), DENIED);
      await page.waitGone(asked);
      await typist.isTypedInto();

      // One that names a window which takes no posts says that it reaches none. All that is sent is
      // higher than what so short a post takes, and still moves nothing.
      await page.layOut(1200, 600);
      const settings = part("region", "Settings");
      const posts = part("switch", "Post in a chat room", settings);
      await page.click(button(/^Settings/, SIDEBAR));
      await page.click(button("Permissions", settings));
      await page.click(posts);
      await waitFor("a post to need the user", async () =>
        (await descriptionOf(page, posts)).endsWith("Asks you"),
      );
      await page.click(button("Close", settings));
      await page.waitGone(settings);
      await app.clickTerminal("typist");
      order(app, "asker", "send_chat");
      await settled(page, asked);
      const short = await page.drawn(asked);
      for (const text of ["Handed to no window", "@helper A short post"])
        assert.ok(wordsOf(short).includes(text), `no ${text}`);
      assert.ok(!wordsOf(short).includes(MORE));
      const place = await page.box(asked);
      for (const isOpen of [true, false]) {
        await toHeader(page);
        for (let stops = 0; stops < 3; stops += 1) await press(KEYS.tab);
        await focusIsOn(page, /^All that is sent$/);
        await press(KEYS.enter);
        await waitFor("all that is sent to open or close", async () =>
          isOpen === ((await texts())[1] !== false),
        );
        assert.deepEqual(await page.box(asked), place, `open: ${isOpen}`);
        await app.capture(`short-${isOpen ? "open" : "closed"}`);
        await toHeader(page);
      }
      await page.click(button("Deny", asked));
      assert.match(await answer(1), DENIED);
      await page.waitGone(asked);
      await page.layOut(800, 400);
      await app.clickTerminal("typist");

      // What is opened over the next one meanwhile does not become the place to go back to.
      order(app, "asker", "broadcast_chat");
      await settled(page, asked);
      await toHeader(page);
      await focusIsOn(page, /^Deny$/);
      const box = part("dialog");
      await page.chord([...new Set([...CLIPBOARD_KEYS, KEYS.shift])], "p");
      await page.find(box);
      await press(KEYS.escape);
      await page.waitGone(box);
      await focusIsOn(page, /^Deny$/);
      await settled(page, asked);
      await press(KEYS.tab);
      await focusIsOn(page, /^Allow$/);
      await press(KEYS.enter);
      assert.ok(!DENIED.test(await answer(2)));
      await page.waitGone(asked);
      await typist.isTypedInto();

      let count = 3;
      for (const theme of ["Light", "Dark"]) {
        await page.layOut(1200, 600);
        await app.chooseTheme(theme);
        for (const [width, height] of [
          [1200, 600],
          [800, 400],
        ]) {
          const step = `${theme.toLowerCase()}-${width}`;
          await page.layOut(width, height);
          order(app, "asker", "broadcast_chat");
          await settled(page, asked);
          await app.capture(step);

          // Who asks whom for what, and for how long, whole beside the edge of the window.
          const drawn = await page.drawn(asked);
          const said = wordsOf(drawn);
          for (const word of [
            /^asker$/,
            /wants to post/,
            /^From$/,
            /^To$/,
            /^broadcast_chat$/,
            /^Deny$/,
            /^Allow$/,
            TIME_LEFT,
          ])
            assert.ok(
              said.some((text) => word.test(text)),
              `${step}: no ${word} in ${said}`,
            );
          assert.deepEqual(await cutOff(page, asked), [], step);
          const { start, end } = await endsInView(page, asked);
          assert.ok(start, `${step}: the post does not begin in view`);
          assert.equal(said.includes(MORE), !end, `${step}: is there more`);
          assert.equal(await page.sticksOut(), 0, step);
          await areReadable(page, asked, theme);
          assert.deepEqual(await page.shown(part("dialog")), []);
          const seconds = await timeLeft();
          assert.ok(seconds > 0 && seconds <= 60, `${seconds} s are left`);
          await waitFor("less time", async () => (await timeLeft()) < seconds);

          await page.click(button("Deny", asked));
          assert.match(await answer(count), DENIED, step);
          count += 1;
          await page.waitGone(asked);
        }
      }

      // One that ends while the keyboard is on it says so there, and the key that closes that goes
      // no further.
      await page.layOut(1200, 600);
      await app.clickTerminal("typist");
      await typist.isTypedInto();
      order(app, "asker", "broadcast_chat");
      await settled(page, asked);
      await toHeader(page);
      await focusIsOn(page, /^Deny$/);
      order(app, "asker", "leave");
      const over = part("region", "This request is over");
      await settled(page, over);
      assert.deepEqual(await page.shown(asked), []);
      await focusIsOn(page, /^Back to the terminal$/);
      await app.capture("over");
      await areReadable(page, over, "Dark");
      const receivedBefore = contents(typist.received);
      await press(KEYS.enter);
      await page.waitGone(over);
      const typed = token();
      await page.type(typed);
      await waitFor("the typing in the terminal", () =>
        contents(typist.received).endsWith(typed),
      );
      assert.equal(contents(typist.received), receivedBefore + typed);
      assert.equal(await page.run("return globalThis.moving"), 0);
    },
    { reducedMotion: true },
  ));

test("requests that come together are answered one after the other, the oldest first, and not through what is open over them", () =>
  withApp("card-order", async (app) => {
    const { page } = app;
    await app.connected();
    const first = await openAsker(app, "asker", "helper");
    const second = await openAsker(app, "rival", "aide");
    const typist = await openTypist(app);
    const ofAsker = part("region", /^asker wants to post/);
    const ofRival = part("region", /^rival wants to post/);
    const answered = (name) => lines(answersTo(app, name)).length;
    await page.layOut(1200, 600);

    // One at a time, and the second click of a double click answers nothing.
    order(app, "asker", "broadcast_chat");
    await page.find(ofAsker);
    order(app, "rival", "broadcast_chat");
    await waitFor("both to be counted", async () =>
      wordsOf(await page.drawn(ofAsker)).some((text) => /^1 of 2/.test(text)),
    );
    await settled(page, ofAsker);
    assert.deepEqual(await page.shown(ofRival), []);
    await app.capture("two");
    await page.clickAt(...middleOf(await page.box(button("Deny", ofAsker))), 2);
    assert.match(await first(0), DENIED);
    await settled(page, ofRival);
    assert.equal(answered("rival"), 0);
    await typist.isTypedInto();

    // An open dialog keeps the keyboard, and the card behind it takes nothing until it closes.
    // The page is laid out so wide that the card is beside the dialog.
    await page.layOut(1800, 600);
    await settled(page, ofRival);
    const deny = await page.find(button("Deny", ofRival));
    const spot = middleOf(await page.boxOf(deny));
    await page.click(button("New window", SIDEBAR));
    const form = part("dialog", "New window");
    await page.find(part("radio", "Shell", form));
    await app.capture("behind");
    await toHeader(page);
    assert.ok(await holdsFocus(page, form));
    const { x, y } = await page.onScreen({ x: spot[0], y: spot[1] });
    assert.ok(
      await page.run(
        `const [form, deny, x, y] = arguments;
         const isAt = (part) => {
           const { left, top, right, bottom } = part.getBoundingClientRect();
           return left <= x && x <= right && top <= y && y <= bottom;
         };
         return isAt(deny) && !isAt(form);`,
        await page.find(form),
        deny,
        x,
        y,
      ),
      "Deny is not beside the dialog",
    );
    await page.clickAt(...spot);
    await toHeader(page);
    if ((await page.shown(form)).length > 0) await page.type(KEYS.escape);
    await page.waitGone(form);
    await settled(page, ofRival);
    assert.equal(answered("rival"), 0);
    await page.layOut(1200, 600);
    await settled(page, ofRival);

    // So does an open menu, which the click only closes.
    await page.click(button("Window menu", frame("typist")));
    await page.find(part("menu"));
    await app.capture("menu");
    await page.clickAt(...middleOf(await page.box(button("Deny", ofRival))));
    await page.waitGone(part("menu"));
    await settled(page, ofRival);
    assert.equal(answered("rival"), 0);

    // One in the window in view and one elsewhere: both can be answered, from the older one.
    await showWindow(page, "asker");
    await app.clickTerminal("asker");
    order(app, "asker", "broadcast_chat");
    await settled(page, part("region", /^asker wants to post/, frame("asker")));
    await page.find(ofRival);
    assert.ok(
      !overlap(await page.box(ofAsker), await page.box(ofRival)),
      "the card hides the band",
    );
    await app.capture("band-and-card");
    await toHeader(page);
    await focusIsOn(page, /^Deny$/);
    assert.ok(await holdsFocus(page, ofRival), "not the older one first");
    await toHeader(page);
    await waitFor("the focus in the band", () => holdsFocus(page, ofAsker));
    await toHeader(page);
    await waitFor(
      "the focus back in the terminal",
      async () =>
        !(await holdsFocus(page, ofAsker)) &&
        !(await holdsFocus(page, ofRival)) &&
        (await holdsFocus(page, frame("asker"))),
    );
    await toHeader(page);
    await waitFor("the focus on the card", () => holdsFocus(page, ofRival));
    await page.type(KEYS.enter);
    assert.match(await second(0), DENIED);
    await page.waitGone(ofRival);
    await toHeader(page);
    await waitFor("the focus in the band", () => holdsFocus(page, ofAsker));
    // One that comes up elsewhere meanwhile leaves the keyboard on the button it is on.
    order(app, "rival", "broadcast_chat");
    await settled(page, ofRival);
    await focusIsOn(page, /^Deny$/);
    assert.ok(await holdsFocus(page, ofAsker), "not on the button it was on");
    await page.type(KEYS.enter);
    assert.match(await first(1), DENIED);
    await page.waitGone(ofAsker);
    await waitFor(
      "the focus back in the terminal",
      async () =>
        !(await holdsFocus(page, ofRival)) &&
        (await holdsFocus(page, frame("asker"))),
    );
    await settled(page, ofRival);
    await page.click(button("Deny", ofRival));
    assert.match(await second(1), DENIED);

    // While another application is in front, one that ends under the keyboard makes room for one
    // that waits, and for one that comes later, and the way back to the terminal is kept.
    const third = await openAsker(app, "third", "scribe");
    const ofThird = part("region", /^third wants to post/);
    const over = part("region", "This request is over");
    await showWindow(page, "typist");
    await app.clickTerminal("typist");
    await typist.isTypedInto();
    order(app, "asker", "broadcast_chat");
    await settled(page, ofAsker);
    order(app, "rival", "broadcast_chat");
    await waitFor("both to be counted", async () =>
      wordsOf(await page.drawn(ofAsker)).some((text) => /^1 of 2/.test(text)),
    );
    await toHeader(page);
    await waitFor("the focus on the card", () => holdsFocus(page, ofAsker));
    const receivedBefore = contents(typist.received);
    // What the page hears of it, told to it alone, so that no window has to take the front.
    await page.run('window.dispatchEvent(new Event("blur"));');
    order(app, "asker", "leave");
    await settled(page, ofRival);
    await waitFor("the focus on the next", () => holdsFocus(page, ofRival));
    await focusIsOn(page, /^Deny$/);
    order(app, "rival", "leave");
    await settled(page, over);
    await focusIsOn(page, /^Back to the terminal$/);
    order(app, "third", "broadcast_chat");
    await settled(page, ofThird);
    assert.deepEqual(await page.shown(over), []);
    await waitFor("the focus on the last", () => holdsFocus(page, ofThird));
    await focusIsOn(page, /^Deny$/);
    // Coming back, its buttons take no press at first. Looked at in the page, before they do again:
    // a task of its own runs once all that the event set off has been drawn into the page.
    const taking = await page.run(
      `const takes = () => arguments[0].querySelector("[data-takes-answer]") !== null;
       const before = takes();
       window.dispatchEvent(new Event("focus"));
       return new Promise((resolve) => setTimeout(() => resolve([before, takes()])));`,
      await page.find(ofThird),
    );
    assert.deepEqual(taking, [true, false], "the half second not started over");
    await settled(page, ofThird);
    await page.type(KEYS.enter);
    assert.match(await third(0), DENIED);
    await page.waitGone(ofThird);
    const typed = token();
    await page.type(typed);
    await waitFor("the typing in the terminal", () =>
      contents(typist.received).endsWith(typed),
    );
    assert.equal(contents(typist.received), receivedBefore + typed);
  }));

test("the notification bar tells no waiting window, and is there only as long as it holds a notice", () =>
  withApp("notice-bar", async (app) => {
    const { page } = app;
    await app.connected();
    const { open, works, asks } = speakers(app);
    const bar = part("region", "Notification bar");
    await open("waiter");
    await works("waiter", "npm test");
    const end = await openEnding(app, "ending");
    await openTypist(app);
    // Low enough for every screen, as what is seen of the last line is counted on it.
    await page.layOut(1200, 500);

    // The line above the one that is typed on, at the very end of the terminal.
    await page.type(KEYS.enter.repeat(40));
    const last = randomColour();
    await page.type(paint(last) + KEYS.enter);
    await app.painted(last);
    const { pixels } = await page.look(last);
    const isInView = () =>
      waitFor(
        "the last line in view",
        async () => (await page.look(last)).pixels === pixels,
      );

    const alone = await page.box(frame("typist"));
    await asks("waiter", "publish");
    await page.find(part("heading", "1 waiting for you", SIDEBAR));
    assert.deepEqual(await page.shown(bar), []);
    assert.deepEqual(await page.box(frame("typist")), alone);

    end();
    await page.find(bar);
    assert.ok(
      wordsOf(await page.drawn(bar)).every((text) => !text.includes("waiter")),
    );
    await waitFor(
      "the window above the bar",
      async () =>
        (await page.box(frame("typist"))).bottom <= (await page.box(bar)).top,
    );
    await isInView();
    await app.capture("shown");

    await page.click(button("Dismiss this notice", bar));
    await page.waitGone(bar);
    await waitFor(
      "the window as high as before",
      async () => (await page.box(frame("typist"))).bottom === alone.bottom,
    );
    await isInView();
    await app.capture("gone");
  }));

test("everything in the header of a window can be done with the keyboard alone, and nothing moves where the system asks for less motion", () =>
  withApp(
    "header-keys",
    async (app) => {
      const { page } = app;
      await app.connected();
      const answer = await openAsker(app);
      const press = (key, modifiers = []) => page.chord(modifiers, key);
      const choose = async (item) => {
        await toHeader(page);
        await focusIsOn(page, /^Window menu$/);
        await press(KEYS.enter);
        const menu = await page.find(part("menu"));
        await waitFor("the focus in the menu", () =>
          page.run(
            "return arguments[0].contains(document.activeElement)",
            menu,
          ),
        );
        for (let presses = 0; presses < 20; presses += 1) {
          if (item.test(await focusedOn(page))) break;
          await press(KEYS.down);
        }
        await focusIsOn(page, item);
        await press(KEYS.enter);
      };
      await page.run(
        `globalThis.moving = 0;
         const look = () => {
           globalThis.moving = Math.max(globalThis.moving, document.getAnimations().length);
           requestAnimationFrame(look);
         };
         look();`,
      );

      // From the terminal to the header and back.
      await app.clickTerminal("asker");
      await toHeader(page);
      await focusIsOn(page, /^Window menu$/);
      await app.capture("on-the-menu");
      await toHeader(page);

      // The band, without the focus having left the terminal by itself.
      await page.type(`broadcast_chat${KEYS.enter}`);
      const band = part("region", /^asker wants to post/, frame("asker"));
      await page.find(band);
      await toHeader(page);
      await focusIsOn(page, /^Deny$/);
      await app.capture("on-the-band");
      await settled(page, band);
      await press(KEYS.enter);
      assert.match(await answer(0), /request was denied/);
      await page.waitGone(band);

      // The answer sent the keyboard back to the terminal, where the next question is asked.
      await page.type(`broadcast_chat${KEYS.enter}`);
      await page.find(band);
      await toHeader(page);
      await focusIsOn(page, /^Deny$/);
      await press(KEYS.tab);
      await focusIsOn(page, /^Allow$/);
      await settled(page, band);
      await press(KEYS.enter);
      assert.doesNotMatch(await answer(1), /request was denied/);
      await page.waitGone(band);

      // The operations of the menu.
      await choose(/^Rename…$/);
      const rename = part("dialog", "Rename window");
      await page.find(rename);
      await press(KEYS.escape);
      await page.waitGone(rename);
      // Back where the dialog was opened from, and from there to the terminal.
      await focusIsOn(page, /^Window menu$/);
      await toHeader(page);
      await choose(/^See all windows$/);
      await page.find(MAP);
      await focusIsOn(page, /^asker/);
      await press(KEYS.escape);
      await page.waitGone(MAP);
      await toHeader(page);
      await focusIsOn(page, /^Window menu$/);
      await press(KEYS.tab, [KEYS.shift]);
      await focusIsOn(page, /^See all windows$/);
      await press(KEYS.enter);
      await page.find(MAP);
      await focusIsOn(page, /^asker/);
      await press(KEYS.enter);
      await page.waitGone(MAP);
      await arrangeFreely(page);
      await page.find(frame("helper"));
      await choose(/^Show only this window$/);
      await page.waitGone(frame("helper"));
      await arrangeFreely(page);
      await page.find(frame("helper"));
      await choose(/^Maximize$/);
      await page.waitGone(frame("helper"));
      await choose(/^Restore$/);
      await page.find(frame("helper"));
      // A maximized window hides the others as Focus does; the map has them all the same.
      await choose(/^Maximize$/);
      await page.waitGone(frame("helper"));
      await choose(/^See all windows$/);
      await page.find(button(/^helper, /, MAP));
      await press(KEYS.escape);
      await page.waitGone(MAP);
      await choose(/^Restore$/);
      await page.find(frame("helper"));
      await choose(/^Close…$/);
      const close = part("dialog", "Close “asker”?");
      await page.find(close);
      await app.capture("close");
      await press(KEYS.escape);
      await page.waitGone(close);

      assert.equal(await page.run("return globalThis.moving"), 0);
    },
    { reducedMotion: true },
  ));

/**
 * The sections of the map: what each is headed, and its windows with the place of their tiles. It is
 * told from the corner of the map, as the page itself scrolls on a screen lower than what is laid out.
 */
async function mapped(page) {
  return page.run(
    `const [map] = arguments;
     const corner = map.getBoundingClientRect();
     // Scrolling leaves fractions that differ beyond what is drawn.
     const from = (start, at) => Math.round((at - start) * 100) / 100;
     return [...map.querySelectorAll("section")].map((section) => ({
       title: section.querySelector("h2").innerText.trim().replaceAll(/\\s+/g, " "),
       tiles: [...section.querySelectorAll("li button")].map((tile) => {
         const box = tile.getBoundingClientRect();
         const text = tile.innerText.trim();
         return {
           name: text.split("\\n")[0],
           text,
           left: from(corner.left, box.left),
           top: from(corner.top, box.top),
           right: from(corner.left, box.right),
           bottom: from(corner.top, box.bottom),
         };
       }),
     }));`,
    await page.find(MAP),
  );
}

/** Whether each window of `names` has a tile on the map that is called by its name and its state. */
async function areTilesCalled(page, names) {
  const labels = [];
  for (const tile of await page.shown(button(/, /, MAP)))
    labels.push((await page.ask(tile, "computedlabel")).trim());
  const uncalled = names.filter(
    (name) => !labels.some((label) => label.startsWith(`${name}, `)),
  );
  assert.deepEqual(uncalled, [], `the tiles are called ${labels.join("; ")}`);
}

const tilesOf = (sections) => sections.flatMap(({ tiles }) => tiles);
const placesOf = (sections) =>
  tilesOf(sections).map(({ name, left, top }) => ({ name, left, top }));
const namesByFolder = (sections) =>
  sections.map(({ title, tiles }) => [title, ...namesOf(tiles)]);

/** Whether the name and the state of every window on the map can be read, scrolled to if need be. */
async function areTilesWhole(page, step) {
  assert.equal(await page.sticksOut(), 0, step);
  const tiles = tilesOf(await mapped(page));
  for (const [index, one] of tiles.entries())
    for (const other of tiles.slice(index + 1))
      assert.ok(!overlap(one, other), `${step}: ${one.name}, ${other.name}`);
  const status = /^(Idle|Running|Unknown|Needs approval)$/;
  const each = await page.drawnInEach(
    await page.find(MAP),
    "section li button",
  );
  assert.equal(each.length, tiles.length, step);
  for (const [index, { box, drawn }] of each.entries()) {
    const { name } = tiles[index];
    for (const [what, wanted] of [
      ["name", (text) => text === name],
      ["state", (text) => status.test(text)],
    ]) {
      const said = drawn.filter(({ text }) => wanted(text));
      const at = `${step}: the ${what} of ${name}`;
      assert.ok(said.length > 0, `${at} is not shown`);
      for (const line of said) {
        assert.ok(isWhole(line), `${at} is cut off`);
        assert.ok(line.box.bottom - line.box.top > 10, `${at} is too low`);
        assert.ok(line.box.bottom <= box.bottom, `${at} sticks out`);
      }
    }
  }
}

test("the map has every window by its folder in the order they were opened, and none moves when its state changes", () =>
  withApp("map", async (app) => {
    const { page } = app;
    await app.connected();
    const { open, works, asks } = speakers(app);
    const [api, web] = ["api", "web"].map((name) => join(app.home, name));
    for (const folder of [api, web]) mkdirSync(folder);
    await page.layOut(1200, 600);
    await open("Header", app.project);
    await open("Orders", api);
    await open("Cart badge", app.project);
    await open("Search", web);

    // The user's order of the list is the list's own.
    for (const place of [1, 0]) {
      const moved = await page.find(row("Cart badge"));
      await page.run("arguments[0].focus()", moved);
      await page.chord([KEYS.shift], KEYS.f10);
      await page.click(part("menuitem", "Move up"));
      await waitFor(
        "the new order of the list",
        async () => namesOf(await listed(page)).indexOf("Cart badge") === place,
      );
    }

    await page.click(button("See all windows", frame("Search")));
    await page.find(MAP);
    const byFolder = [
      ["project 2", "Header", "Cart badge"],
      ["api 1", "Orders"],
      ["web 1", "Search"],
    ];
    assert.deepEqual(namesByFolder(await mapped(page)), byFolder);
    assert.deepEqual(await page.shown(part("article")), []);

    // The sidebar is the strip, which can still open the list.
    await page.click(button("Show the window list", SIDEBAR));
    await page.find(row("Search"));
    await page.click(button("Hide the window list", SIDEBAR));

    const before = placesOf(await mapped(page));
    // Beside Chat on the smallest screen, where what is above the tiles needs more than one line.
    const chat = part("complementary", "Chat");
    const besideChat = async () => {
      const places = [];
      for (const [name, block] of [
        ["Search", "end"],
        ["Header", "start"],
      ]) {
        const tile = button(new RegExp(`^${name}, `), MAP);
        await page.reach(tile);
        await page.run(
          "arguments[0].closest('section').scrollIntoView({ block: arguments[1] })",
          await page.find(tile),
          block,
        );
        places.push(placesOf(await mapped(page)));
      }
      return places;
    };
    await page.click(button("Chat", SIDEBAR));
    await page.find(chat);
    await page.layOut(800, 600);
    const narrowBefore = await besideChat();
    await app.capture("beside-chat-before");
    await works("Orders", "npm test");
    assert.deepEqual(await besideChat(), narrowBefore, "a window moved");
    await works("Cart badge", "npm run build");
    await asks("Cart badge", "deploy");
    await waitFor("what each does", async () => {
      const texts = tilesOf(await mapped(page)).map(({ text }) => text);
      return (
        texts.some((text) => /^Orders\s+Bash: npm test\s+Running/.test(text)) &&
        texts.some((text) => /^Cart badge\s+Bash: deploy\s+Needs/.test(text)) &&
        // A window whose program said nothing has nothing in between.
        texts.some((text) => /^Header\s+Unknown/.test(text))
      );
    });
    assert.deepEqual(await besideChat(), narrowBefore, "a window moved");
    await app.capture("beside-chat-after");
    await areTilesWhole(page, "beside Chat");
    await areTilesCalled(page, ["Header", "Cart badge", "Orders", "Search"]);
    await page.click(button("Close chat", chat));
    await page.waitGone(chat);
    await page.layOut(1200, 600);
    assert.deepEqual(placesOf(await mapped(page)), before, "a window moved");
    const heading = wordsOf(await page.drawn(MAP)).slice(0, 6);
    assert.deepEqual(heading, [
      "4 windows",
      "1 waiting for you",
      "1 working",
      "2 with unknown status",
      "Back to one",
      "Esc",
    ]);

    const { asked } = await app.told("Cart badge");
    const isReadable = async (step, theme) => {
      for (const width of [1200, 800]) {
        await page.layOut(width, 600);
        // The colours change no size.
        if (theme === "Light")
          await areTilesWhole(page, `${step}, ${width} wide`);
        await page.run(
          `arguments[0].querySelector("li button").scrollIntoView({ block: "nearest" })`,
          await page.find(MAP),
        );
        await app.capture(`${step}-${width}`);
        await areReadable(page, MAP, theme);
      }
      await page.layOut(1200, 600);
    };
    const seeAll = async () => {
      await page.click(button("See all windows", frame("Search")));
      // The window is over the other tiles until it is in its own place.
      await page.reach(button(/^Search, /, MAP));
    };
    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      await seeAll();
      // The longer it waits, the brighter its tile is lit.
      const fills = [];
      for (const minutes of [1, 5, 14]) {
        await stopClock(page, asked + minutes * 60_000);
        await waitFor("the time", async () =>
          tilesOf(await mapped(page)).some(({ text }) =>
            text.endsWith(`${minutes} min`),
          ),
        );
        const { fill } = await lightOf(page, button(/^Cart badge, /, MAP));
        fills.push(fill);
        await areReadable(page, MAP, theme);
      }
      assert.equal(new Set(fills).size, 3, `${fills}`);
      await isReadable(`${theme.toLowerCase()}-4`, theme);
    }

    // With 21 windows, 15 of them in one folder.
    await page.click(button(/^Search, /, MAP));
    await page.waitGone(MAP);
    const added = [
      ...Array.from({ length: 13 }, () => app.project),
      api,
      api,
      api,
      web,
    ];
    for (const [index, folder] of added.entries()) {
      const { command } = recorder(app, "ready");
      await app.openWindow({ command, folder, name: `Worker ${index + 1}` });
    }
    await showWindow(page, "Search");
    await seeAll();
    const workers = added.map((folder, index) => [
      folder,
      `Worker ${index + 1}`,
    ]);
    const workersIn = (wanted) =>
      workers.filter(([folder]) => folder === wanted).map(([, name]) => name);
    assert.deepEqual(namesByFolder(await mapped(page)), [
      ["project 15", "Header", "Cart badge", ...workersIn(app.project)],
      ["api 4", "Orders", ...workersIn(api)],
      ["web 2", "Search", ...workersIn(web)],
    ]);
    await areTilesCalled(page, [
      ...["Header", "Cart badge", "Orders", "Search"],
      ...workers.map(([, name]) => name),
    ]);
    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      await seeAll();
      await isReadable(`${theme.toLowerCase()}-21`, theme);
    }
  }));

test("everything on the map can be done with the keyboard alone, and Escape in a terminal stays with its program", () =>
  withApp("map-keys", async (app) => {
    const { page } = app;
    await app.connected();
    const api = join(app.home, "api");
    mkdirSync(api);
    const [one, two, three] = ["one", "two", "three"].map((name) => ({
      name,
      ...recorder(app, "ready"),
    }));
    for (const [{ name, command }, folder] of [
      [one, app.project],
      [two, api],
      [three, app.project],
    ])
      await app.openWindow({ command, folder, name });
    await page.layOut(1200, 600);

    const press = (key, modifiers = []) => page.chord(modifiers, key);
    const shortcut = (key) =>
      press(key, [...new Set([...CLIPBOARD_KEYS, KEYS.shift])]);
    /** What is typed now reaches the program of `window`, and with it the keyboard is there. */
    const typesInto = async ({ name, received }) => {
      const typed = token();
      await page.type(typed);
      await waitFor(`the typing in ${name}`, () =>
        contents(received).endsWith(typed),
      );
    };

    // An Escape typed into a program is the program's, before and after the map was open.
    await app.clickTerminal("three");
    await press(KEYS.escape);
    await waitFor("the Escape", () => contents(three.received) === "\x1b");
    await page.find(frame("three"));

    await shortcut("g");
    await page.find(MAP);
    await focusIsOn(page, /^three/);
    await app.capture("opened");
    await press(KEYS.left);
    await focusIsOn(page, /^one/);
    await press(KEYS.right);
    await focusIsOn(page, /^three/);
    // On to the folder beside it, whose one window is its last as well.
    await press(KEYS.right);
    await focusIsOn(page, /^two/);
    await press(KEYS.enter);
    await page.waitGone(MAP);
    await page.find(frame("two"));
    await typesInto(two);

    await shortcut("g");
    await focusIsOn(page, /^two/);
    await press(KEYS.left);
    await focusIsOn(page, /^three/);
    await press(KEYS.escape);
    await page.waitGone(MAP);
    // Where the keyboard went on the map changed nothing.
    await page.find(frame("two"));
    await typesInto(two);
    assert.equal(contents(three.received), "\x1b");

    // The tiles are one stop of the Tab key; around it are the ways back and to a new window.
    await shortcut("g");
    await focusIsOn(page, /^two/);
    await press(KEYS.tab, [KEYS.shift]);
    await focusIsOn(page, /^New window in api$/);
    await press(KEYS.enter);
    const form = part("dialog", "New window");
    const folderOf = async () =>
      page.run(
        "return arguments[0].value",
        await page.find(part("textbox", "Folder", form)),
      );
    // The profiles come from the daemon, and the folder outlasts them.
    await page.find(part("radio", "Shell", form));
    assert.equal(await folderOf(), api);
    await app.capture("new-window");
    await press(KEYS.escape);
    await page.waitGone(form);
    await page.find(MAP);
    await focusIsOn(page, /^New window in api$/);
    await press(KEYS.tab, [KEYS.shift]);
    await focusIsOn(page, /^New window in project$/);
    await press(KEYS.tab, [KEYS.shift]);
    await focusIsOn(page, /^Back to one/);
    await press(KEYS.enter);
    await page.waitGone(MAP);
    await typesInto(two);

    // The strip beside the map is part of it: its buttons work, and Escape leads back.
    await shortcut("g");
    await focusIsOn(page, /^two/);
    await shortcut("e");
    await focusIsOn(page, /two/);
    await press(KEYS.escape);
    await focusIsOn(page, /^Show the window list$/);
    await press(KEYS.escape);
    await page.waitGone(MAP);
    await page.find(row("one"));
    await typesInto(two);

    // The new window runs in the folder of its section.
    await shortcut("g");
    await page.click(button("New window in api", MAP));
    await page.find(part("radio", "Shell", form));
    await page.click(part("radio", "Custom command", form));
    const four = recorder(app, "ready");
    await page.fill(
      part("textbox", /^Command/, form),
      four.command.join(KEYS.enter),
    );
    await app.unfoldOptions();
    await page.fill(part("textbox", /^Name/, form), "four");
    await page.click(button("Open", form));
    await page.waitGone(form);
    await page.waitGone(MAP);
    await page.find(frame("four"));
    await waitFor("the program", () => lines(four.starts).length === 1);
    assert.equal(lines(four.starts)[0].split(" ")[1], api);

    // Arranged freely, the map leads back to that.
    await arrangeFreely(page);
    await page.find(frame("two"));
    await shortcut("g");
    await page.find(button(/^Back to the windows/, MAP));
    await shortcut("g");
    await page.waitGone(MAP);
    await page.find(frame("two"));
    await page.find(frame("four"));

    // The window of the tile ends by itself: the keyboard goes on from the one in its place.
    await shortcut("g");
    await focusIsOn(page, /^four/);
    await press(KEYS.left);
    await focusIsOn(page, /^two/);
    process.kill(Number(lines(two.starts)[0].split(" ")[0]));
    await focusIsOn(page, /^four/);
    await page.find(MAP);

    // Pressed beside its controls a list leaves the focus on itself or on nothing, as the webview has
    // it; either way Escape closes the list before the map.
    const notifications = part("dialog", "Notifications");
    await page.click(button(/^Notifications/, SIDEBAR));
    await page.click(part("heading", "Notifications", notifications));
    await waitFor("the focus off the controls", () =>
      page.run('return document.activeElement.matches("body, dialog")'),
    );
    await press(KEYS.escape);
    await page.waitGone(notifications);
    await page.find(MAP);
    await focusIsOn(page, /^Notifications/);
    await press(KEYS.escape);
    await page.waitGone(MAP);
    await typesInto(four);

    // Closing the map while typing in Chat sends none of it to a program.
    await shortcut("g");
    await focusIsOn(page, /^four/);
    await page.click(button("Chat", SIDEBAR));
    const input = part("textbox", /^Message to/, part("complementary", "Chat"));
    await page.click(input);
    const received = contents(four.received);
    await shortcut("g");
    await page.waitGone(MAP);
    const typed = token();
    await page.type(typed);
    const draft = await page.find(input);
    await waitFor("the typing in Chat", async () =>
      (await page.run("return arguments[0].value", draft)).endsWith(typed),
    );
    assert.equal(contents(four.received), received);
  }));

test("a window turns into its tile on the map and back into the window", () =>
  withApp("map-moving", async (app) => {
    const { page } = app;
    await app.connected();
    for (const name of ["one", "two"]) {
      const { command } = recorder(app, "ready");
      await app.openWindow({ command, folder: app.project, name });
    }
    await page.layOut(1200, 600);
    // How wide the window and its tile are drawn, frame by frame: a slower move than the
    // user's, as a busy machine leaves out frames.
    await page.run(
      `document.documentElement.style.setProperty("--dur-move", "2000ms");
       const seen = (globalThis.seen = []);
       const look = () => {
         const drawn = [...document.querySelectorAll("article, section li button")];
         for (const element of drawn) {
           const { width } = element.getBoundingClientRect();
           const what = element.localName === "article" ? "window" : "tile";
           const isOther = (element.ariaLabel ?? element.innerText).startsWith("one");
           if (width === 0 || isOther) continue;
           if (seen.at(-1)?.width !== width) seen.push({ what, width });
         }
         requestAnimationFrame(look);
       };
       look();`,
    );
    const widths = async (wanted) => {
      const seen = await page.run("return globalThis.seen.splice(0)");
      return seen
        .filter(({ what }) => what === wanted)
        .map(({ width }) => width);
    };
    const { width: whole } = await page.box(frame("two"));
    await widths("window");

    await page.click(button("See all windows", frame("two")));
    await page.find(MAP);
    // The screenshot waits for the end of what moves.
    await app.capture("map");
    const tile = (await page.box(button(/^two, /, MAP))).width;
    const shrinking = await widths("tile");
    assert.ok(shrinking.length > 2, `it was ${shrinking} wide only`);
    assert.ok(shrinking[0] > whole / 2, `it began ${shrinking[0]} wide`);
    assert.deepEqual(
      shrinking,
      shrinking.toSorted((a, b) => b - a),
    );
    assert.ok(Math.abs(shrinking.at(-1) - tile) < 1);

    await page.click(button(/^two, /, MAP));
    await page.waitGone(MAP);
    await app.capture("window");
    const growing = await widths("window");
    assert.ok(growing.length > 2, `it was ${growing} wide only`);
    assert.ok(growing[0] < whole / 2, `it began ${growing[0]} wide`);
    assert.deepEqual(
      growing,
      growing.toSorted((a, b) => a - b),
    );
    assert.ok(Math.abs(growing.at(-1) - whole) < 1);
  }));

const BOARD = part("region", "Board");

/**
 * How a test uses yagura's tools through the program `caller.mjs` that reads the file `calls`: the
 * function returned uses `tool` and returns its answer once it is there.
 */
function userOf(calls) {
  let asked = 0;
  return async (tool, args) => {
    appendFileSync(calls, `${JSON.stringify([tool, args])}\n`);
    const at = asked;
    asked += 1;
    const answers = `${calls}-answers`;
    await waitFor(`the answer of ${tool}`, () => lines(answers).length > at);
    const { result } = JSON.parse(lines(answers)[at]);
    const [{ text }] = result.content;
    assert.ok(!result.isError, `${tool}: ${text}`);
    return JSON.parse(text);
  };
}

/** Opens a window called `name` whose program makes and changes plans. */
async function openPlanner(app, name = "planner") {
  const calls = join(app.home, `${name}-calls`);
  await app.openWindow({
    command: app.caller(calls),
    folder: app.project,
    name,
  });
  const use = userOf(calls);
  const task = ({ id, after = [], ...rest }) => ({
    task_id: id,
    depends_on: after,
    writes: [],
    ...rest,
  });
  return {
    use,
    plan: async (title, tasks, ticket) => {
      const ticketRef = ticket === undefined ? {} : { ticket_ref: ticket };
      const made = await use("create_plan", {
        title,
        tasks: tasks.map(task),
        ...ticketRef,
      });
      return made.plan_id ?? made.plan.plan_id;
    },
    replan: (planId, title, tasks) =>
      use("update_plan", { plan_id: planId, title, tasks: tasks.map(task) }),
  };
}

/** The columns of the Board: what each is headed, and its tasks with their places. */
async function columns(page) {
  return page.run(
    `${PLACE_OF}
     return [...arguments[0].querySelectorAll("section")]
       .filter((section) => section.querySelector("h2") !== null && section.closest("aside") === null)
       .map((section) => ({
         title: section.querySelector("h2").innerText.trim().replaceAll(/\\s+/g, " "),
         box: placeOf(section.getBoundingClientRect()),
         tasks: [...section.querySelectorAll("li")].map((task) => ({
           text: task.innerText.trim().replaceAll(/\\s+/g, " "),
           box: placeOf(task.getBoundingClientRect()),
         })),
       }));`,
    await page.find(BOARD),
  );
}

const titlesOf = (found) => found.map(({ title }) => title);

/** Opens the list of plans on the Board and returns what each says, top to bottom. */
async function listPlans(page, shown) {
  await page.click(button(shown, BOARD));
  await page.find(part("menu"));
  const said = [];
  for (const plan of await page.shown(part("menuitemradio")))
    said.push(
      await page.run(
        "return arguments[0].innerText.trim().replaceAll(/\\s+/g, ' ');",
        plan,
      ),
    );
  return said;
}

test("the Board opens on the plan that has waited longest for a review, and stays on a plan while it is open", () =>
  withApp("board-choice", async (app) => {
    const { page } = app;
    await app.connected();
    const planner = await openPlanner(app);
    const rail = part("navigation", "");
    const openBoard = () => page.click(button(/^Board/, rail));
    const closeBoard = async () => {
      await page.click(button("Close", BOARD));
      await page.waitGone(BOARD);
    };
    const one = { id: "one", title: "First step" };
    const two = { id: "two", title: "Second step", after: ["one"] };
    const old = await planner.plan("Old plan", [one, two], "tracker 7");
    const reviewOf = async (planId) => {
      const { plans } = await planner.use("list_plans", {});
      return plans.find(({ plan_id }) => plan_id === planId)?.review;
    };

    // The old plan is read and approved, and the user goes elsewhere.
    await openBoard();
    await settled(page, BOARD);
    assert.ok(
      (await page.drawn(BOARD)).some(({ text }) => text === "tracker 7"),
      "the reference is not on the page",
    );
    await page.click(button("Approve plan", BOARD));
    await page.waitGone(button("Approve plan", BOARD));
    assert.equal(await reviewOf(old), "approved");
    await app.capture("approved");
    await closeBoard();

    // Of the plans that came meanwhile, the Board shows the one that waits longest.
    const first = await planner.plan("First new", [one]);
    const second = await planner.plan("Second new", [one, two]);
    await openBoard();
    await page.find(button(/^First new/, BOARD));
    await page.find(button("1 other plan is waiting for your review", BOARD));
    const listed = await listPlans(page, /^First new/);
    await app.capture("list");
    assert.deepEqual(
      listed.map((text) => /^(First|Second|Old) \w+/.exec(text)?.[0]),
      ["First new", "Second new", "Old plan"],
    );
    assert.deepEqual(
      listed.map((text) => /Needs review/.test(text)),
      [true, true, false],
    );
    // How far a plan is that the user has read, else how large it is.
    assert.match(listed[1], /2 tasks/);
    assert.match(listed[2], /0 of 2 done/);

    // While the old plan is changed, another one comes: nothing on the screen gives way to it.
    await page.click(part("menuitemradio", /^Old plan/));
    await page.click(button(/^First step/, BOARD));
    const model = part("textbox", /^Model/, BOARD);
    await waitFor("a profile to choose", async () =>
      page.run(
        `const select = arguments[0].querySelector("aside select");
         if (![...(select?.options ?? [])].some(({ value }) => value === "claude-code")) return false;
         select.value = "claude-code";
         select.dispatchEvent(new Event("change", { bubbles: true }));
         return true;`,
        await page.find(BOARD),
      ),
    );
    await page.fill(model, "not applied yet");
    const third = await planner.plan("Third new", [one]);
    await page.find(button("3 other plans are waiting for your review", BOARD));
    await page.find(button(/^Old plan/, BOARD));
    const typed = () =>
      page
        .find(model)
        .then((field) => page.run("return arguments[0].value;", field));
    assert.equal(await typed(), "not applied yet");
    const [, { tasks }] = await columns(page);
    assert.equal(tasks[0].text, "First step Ready to start Unapplied");
    await app.capture("another-came");

    // The way to the plan that waits longest. It was rewritten since the user looked at it, which
    // is told until they look at the task that changed; then it is approved.
    await planner.replan(first, "First new", [
      { ...one, title: "First step, rewritten" },
    ]);
    await page.click(button(/^3 other plans/, BOARD));
    await page.find(button(/^First new/, BOARD));
    const says = (what) => async () =>
      (await page.drawn(BOARD)).some(({ text }) => text.includes(what));
    const rewritten = "1 task has changed since you looked at this plan.";
    await waitFor("the word of the change", says(rewritten));
    assert.equal(
      (await columns(page))[1].tasks[0].text,
      "First step, rewritten Starts once you approve the plan Changed",
    );
    await app.capture("rewritten");
    await page.click(button(/^First step, rewritten/, BOARD));
    await waitFor("the usual words", says("Waiting for your review."));
    await settled(page, BOARD);
    await page.click(button("Approve plan", BOARD));
    await page.waitGone(button("Approve plan", BOARD));
    assert.equal(await reviewOf(first), "approved");
    assert.equal(await reviewOf(second), "pending");
    assert.equal(await reviewOf(third), "pending");

    // The edit is still there, and the menu of a window opens its own plan whatever else waits.
    await closeBoard();
    await page.click(row("planner"));
    await chooseInMenu(page, "planner", /^Open plan in the Board/);
    await page.find(button(/^Old plan/, BOARD));
    await page.click(button(/^First step/, BOARD));
    assert.equal(await typed(), "not applied yet");
    await app.capture("from-the-menu");

    // Deleting is in the menu of the plan, and asks first.
    await page.click(button("Plan menu", BOARD));
    await page.click(part("menuitem", "Delete plan…"));
    const question = part("dialog", "Delete the plan “Old plan”?");
    await page.click(button("Delete plan", question));
    await page.waitGone(question);
    await page.find(button(/^Second new/, BOARD));
    assert.equal(await reviewOf(old), undefined);

    // One that its owner deletes is not replaced by another under the user's eyes.
    await page.find(button("Approve plan", BOARD));
    await planner.use("delete_plan", { plan_id: second });
    await page.find(part("heading", "“Second new” was deleted.", BOARD));
    await page.waitGone(button("Approve plan", BOARD));
    await app.capture("deleted");
    await page.click(button(/^1 other plan/, BOARD));
    await page.find(button(/^Third new/, BOARD));
    await page.find(button("Approve plan", BOARD));
  }));

/**
 * Makes a plan of 30 tasks, has the user approve it, and opens a window for five of them: one works,
 * two ask, one failed and one succeeded. Returns what the test goes on with.
 */
async function openBusyPlan(app, orders) {
  const { page } = app;
  const planner = await openPlanner(app);
  const started = [
    { id: "id-api", title: "Build the API" },
    { id: "id-form", title: "Draw the form" },
    { id: "id-mail", title: "Send the mail" },
    { id: "id-lint", title: "Clean the old code" },
    { id: "id-types", title: "Write the types" },
  ];
  const rest = Array.from({ length: 23 }, (_, index) => ({
    id: `id-later-${index}`,
    title: `Later step ${index + 1}`,
    after: ["id-types", "id-api"],
  }));
  const planId = await planner.plan("A large plan", [
    ...started.map((task) => ({ ...task, profile: "worker" })),
    {
      id: "id-review",
      title: "Review the checkout",
      after: ["id-types", "id-api", "id-form", "id-mail"],
      writes: ["docs/review.md"],
      instruction: "Read every change once more.",
    },
    ...rest,
    { id: "id-notes", title: "Write the notes", after: ["id-review"] },
  ]);
  await page.click(button(/^Board/, SIDEBAR));
  await page.find(button(/^A large plan/, BOARD));
  await app.capture("before-the-approval");
  const waits = await columns(page);
  assert.deepEqual(titlesOf(waits), ["Now 0", "Next 30", "Done 0"]);
  assert.match(waits[1].tasks[0].text, /Starts once you approve the plan$/);
  await settled(page, BOARD);
  await page.click(button("Approve plan", BOARD));
  await page.waitGone(button("Approve plan", BOARD));

  const windows = new Map();
  for (const { id, title } of started) {
    const { window_id } = await planner.use("open_task_window", {
      plan_id: planId,
      task_id: id,
      name: `${title.toLowerCase()} window`,
    });
    windows.set(title, window_id);
  }
  const add = (title, file, line) =>
    appendFileSync(
      join(orders, `${windows.get(title)}-${file}`),
      `${JSON.stringify(line)}\n`,
    );
  const say = async (title, status, ...said) => {
    add(title, "orders", said);
    await waitFor(`${title} to be ${status}`, async () => {
      const now = await app.told(`${title.toLowerCase()} window`);
      return now.status === status;
    });
  };
  const bash = { tool_name: "Bash", tool_input: { command: "npm test" } };
  const works = (title) =>
    say(
      title,
      "running",
      "Working\u2026 (esc to interrupt)",
      "PreToolUse",
      bash,
    );
  const asks = (title) =>
    say(
      title,
      "waiting_approval",
      "Do you want to go on?",
      "PermissionRequest",
      bash,
    );
  const reports = async (title, outcome, summary) => {
    add(title, "calls", ["send_report", { outcome, summary }]);
    await waitFor(
      `the report on ${title}`,
      () =>
        lines(join(orders, `${windows.get(title)}-calls-answers`)).length > 0,
    );
    await say(title, "waiting_input", "\u276f\u00a0", "Stop", {});
  };
  for (const { title } of started) await works(title);
  await reports("Clean the old code", "failed", "The old code is still used.");
  await reports("Write the types", "succeeded", "All types are in place.");
  await asks("Send the mail");
  await asks("Draw the form");
  return { works, asks, planId, planner };
}

const textsOf = ({ tasks }) => tasks.map(({ text }) => text);

test("the Board tells what is under way, what comes after it and what is done, and only what waits for the user is lit", () => {
  let orders;
  return withApp(
    "board-columns",
    async (app) => {
      const { page } = app;
      await app.connected();
      const { works } = await openBusyPlan(app, orders);
      const now = part("region", /^Now/, BOARD);
      const mail = button(/^Send the mail/, now);

      const progress = /^1 of 30 done, 4 under way, 2 waiting for you$/;
      await waitFor("how far the plan is", async () =>
        (await page.drawn(BOARD)).some(({ text }) => progress.test(text)),
      );
      const [under, next, done] = await columns(page);
      assert.deepEqual(titlesOf([under, next, done]), [
        "Now 4",
        "Next 25",
        "Done 1",
      ]);
      // What waits is on top, the longest wait first; what went wrong is told in words.
      const asked = "Needs approval";
      assert.deepEqual(textsOf(under), [
        `Send the mail ${asked} · send the mail window`,
        `Draw the form ${asked} · draw the form window`,
        "Build the API Running · build the api window",
        "Clean the old code Failed · clean the old code window",
      ]);
      // In the order the tasks start in, with the names of what is not done yet.
      assert.equal(
        next.tasks[0].text,
        "Review the checkout Starts after “Build the API” and 2 more",
      );
      assert.equal(
        next.tasks[1].text,
        "Later step 1 Starts after “Build the API”",
      );
      assert.equal(
        next.tasks.at(-1).text,
        "Write the notes Starts after “Review the checkout”",
      );
      assert.deepEqual(textsOf(done), [
        "Write the types Succeeded · write the types window",
      ]);
      assert.ok(!/id-/.test(JSON.stringify([under, next, done])), "an id");

      // Lit are the two that wait, the more the longer, and nothing else.
      const { since } = await app.told("send the mail window");
      for (const theme of ["Light", "Dark"]) {
        await page.click(button("Close", BOARD));
        await page.waitGone(BOARD);
        await app.chooseTheme(theme);
        await page.click(button(/^Board/, SIDEBAR));
        for (const [minutes, glows] of [
          [0, false],
          [5, false],
          [12, true],
        ]) {
          await stopClock(page, since + minutes * 60_000 + 1_000);
          await waitFor(
            `the light after ${minutes} minutes`,
            async () => (await lightOf(page, mail)).glows === glows,
          );
        }
        await page.layOut(1200, 700);
        await app.capture(`${theme.toLowerCase()}-lit`);
        await areReadable(page, BOARD, theme);
        const lit = await lightOf(page, mail);
        for (const other of [/^Build the API/, /^Clean the old code/])
          assert.notEqual(
            (await lightOf(page, button(other, now))).fill,
            lit.fill,
          );

        // All 30 are within reach: each column scrolls below its name, which stays.
        const { bottom } = await page.box(BOARD);
        for (const { title, box } of await columns(page))
          assert.ok(box.bottom <= bottom, `${title} ends below the page`);
        await page.reach(button(/^Write the notes/, BOARD));
        const scrolled = (await columns(page))[1];
        const last = scrolled.tasks.at(-1).box;
        assert.ok(last.bottom <= scrolled.box.bottom, "the last is not whole");
        await page.find(part("heading", "Next 25", BOARD));
        await app.capture(`${theme.toLowerCase()}-scrolled`);

        // The details of a task, beside the columns and over them on a small screen.
        await page.click(button(/^Review the checkout/, BOARD));
        await page.find(part("heading", "Review the checkout", BOARD));
        await app.capture(`${theme.toLowerCase()}-details`);
        await areReadable(page, BOARD, theme);
        await page.layOut(800, 600);
        const details = part("dialog", "Review the checkout");
        await page.find(details);
        assert.equal(await page.sticksOut(), 0, "the details stick out");
        await app.capture(`${theme.toLowerCase()}-details-small`);
        await areReadable(page, details, theme);
        await page.click(button("Close details", details));
        await page.waitGone(details);
        assert.equal(await page.sticksOut(), 0, "the columns stick out");
        for (const word of ["Send the mail", "Draw the form"])
          assert.ok(
            (await page.drawn(BOARD)).some(
              (one) => one.text === word && isWhole(one),
            ),
            `“${word}” is cut off`,
          );
        await app.capture(`${theme.toLowerCase()}-small`);
        await areReadable(page, BOARD, theme);
        await page.layOut(1200, 700);
      }

      // One that goes on after its report is under way again, and slides there.
      await page.run(
        `globalThis.slid = [];
         const look = () => {
           for (const { effect } of document.getAnimations())
             if (effect.getKeyframes().some(({ transform }) => /translate/.test(transform)))
               globalThis.slid.push(effect.target.innerText.trim());
           requestAnimationFrame(look);
         };
         look();`,
      );
      await works("Write the types");
      await waitFor(
        "the task back under way",
        async () => (await columns(page))[2].title === "Done 0",
      );
      const slid = await page.run("return globalThis.slid;");
      assert.ok(
        slid.some((text) => text.startsWith("Write the types")),
        `slid: ${[...new Set(slid)]}`,
      );
      // The lit card leads to the window that asks.
      await page.click(mail);
      await page.find(frame("send the mail window"));
      await page.waitGone(BOARD);
    },
    {
      beforeStart: (app) => {
        orders = app.offerWorker();
      },
    },
  );
});

test("everything on the Board can be done with the keyboard alone, and nothing moves where the system asks for less motion", () => {
  let orders;
  return withApp(
    "board-keys",
    async (app) => {
      const { page } = app;
      await app.connected();
      const { works, asks, planId, planner } = await openBusyPlan(app, orders);
      await planner.plan("Another plan", [
        { id: "id-only", title: "Only one" },
      ]);
      const press = (key, modifiers = []) => page.chord(modifiers, key);
      const back = () => press(KEYS.tab, [KEYS.shift]);
      const toggleBoard = () =>
        press("t", [...new Set([...CLIPBOARD_KEYS, KEYS.shift])]);
      /** Presses Tab until the focus is on what is called `what`. */
      const tabTo = async (what, step = () => press(KEYS.tab)) => {
        for (let presses = 0; presses < 80; presses += 1) {
          if (what.test(await focusedOn(page))) return;
          await step();
        }
        assert.fail(`no Tab reaches ${what}`);
      };
      /** Opens the menu of the button called `opener` and chooses `item`. */
      const choose = async (opener, item) => {
        await tabTo(opener);
        await press(KEYS.enter);
        await arrowTo(item);
        await press(KEYS.enter);
      };
      const arrowTo = async (item) => {
        await page.find(part("menu"));
        await waitFor("the focus in the menu", () =>
          holdsFocus(page, part("menu")),
        );
        for (let presses = 0; presses < 20; presses += 1) {
          if (item.test(await focusedOn(page))) break;
          await press(KEYS.down);
        }
        await focusIsOn(page, item);
      };
      const task = async () => {
        const { tasks } = await planner.use("get_plan", { plan_id: planId });
        return tasks.find(({ task_id }) => task_id === "id-review");
      };
      await page.layOut(1200, 700);
      await page.run(
        `globalThis.moving = 0;
         const look = () => {
           globalThis.moving = Math.max(globalThis.moving, document.getAnimations().length);
           requestAnimationFrame(look);
         };
         look();`,
      );
      if ((await page.shown(BOARD)).length > 0) await toggleBoard();
      await page.waitGone(BOARD);

      // The name of the plan is the heading; the list of plans opens from it.
      await toggleBoard();
      await focusIsOn(page, /^Another plan/);
      // The plan is read once the page is open, and no Tab reaches what is not there yet.
      await page.find(button("Approve plan", BOARD));
      await tabTo(/^Approve plan$/);
      await settled(page, BOARD);
      await press(KEYS.enter);
      await focusIsOn(page, /^Approved$/);
      await press(KEYS.escape);
      await page.waitGone(BOARD);
      await toggleBoard();
      await press(KEYS.tab);
      await choose(/^Another plan/, /^A large plan/);
      await page.find(button(/^A large plan/, BOARD));

      // The details of a task that waits for others, with everything there is to do in them.
      const details = part("complementary", "Review the checkout");
      await tabTo(/^Review the checkout/);
      await press(KEYS.enter);
      await focusIsOn(page, /^Review the checkout$/);
      await page.find(details);
      const profile = () =>
        page.run(
          `const at = document.activeElement;
           return at.tagName === "SELECT" ? at.value : null;`,
        );
      // The keys that choose from a list belong to the system and reach it through no driver.
      const chooseWorker = () =>
        page.run(
          `const list = document.activeElement;
           list.value = "worker";
           list.dispatchEvent(new Event("change", { bubbles: true }));`,
        );
      for (let presses = 0; (await profile()) === null; presses += 1) {
        assert.ok(presses < 20, "no Tab reaches the profile");
        await press(KEYS.tab);
      }
      await app.capture("on-the-profile");
      await chooseWorker();
      await tabTo(/^Discard$/);
      await press(KEYS.enter);
      await back();
      for (let presses = 0; (await profile()) === null; presses += 1) {
        assert.ok(presses < 20, "no Tab goes back to the profile");
        await back();
      }
      assert.equal(await profile(), "", "the edit was not discarded");
      await chooseWorker();
      await tabTo(/^Apply$/);
      await press(KEYS.enter);
      await waitFor(
        "the assignment",
        async () => (await task()).user?.profile === "worker",
      );
      await tabTo(/^Reset to default$/);
      await press(KEYS.enter);
      await waitFor("no assignment", async () => !(await task()).user);

      // The instruction takes the place of the details and gives it back.
      await tabTo(/^Instruction$/);
      await press(KEYS.enter);
      await focusIsOn(page, /^Instruction$/);
      await page.find(button("Back to the details", BOARD));
      await app.capture("on-the-instruction");
      await press(KEYS.escape);
      await page.waitGone(button("Back to the details", BOARD));
      await focusIsOn(page, /^Instruction$/);
      await press(KEYS.escape);
      await page.waitGone(details);
      await focusIsOn(page, /^Review the checkout/);

      // A task under way: its details from the button beside it, its window from the card.
      // Escape closes the details first, wherever on the page it is pressed.
      await tabTo(/^Details of “Build the API”$/, back);
      await press(KEYS.enter);
      await focusIsOn(page, /^Build the API$/);
      await tabTo(/^A large plan/, back);
      await press(KEYS.escape);
      await page.waitGone(part("complementary", "Build the API"));
      await focusIsOn(page, /^A large plan/);
      await tabTo(/^Details of “Build the API”$/);
      await press(KEYS.enter);
      await focusIsOn(page, /^Build the API$/);
      await press(KEYS.escape);
      await focusIsOn(page, /^Details of “Build the API”$/);

      // Cards change their places at once.
      await works("Draw the form");
      await asks("Build the API");
      await waitFor("the new order", async () =>
        /^Build the API Needs/.test((await columns(page))[0].tasks[1].text),
      );
      await focusIsOn(page, /^Details of “Build the API”$/);

      // What the plan's own menu does.
      await tabTo(/^A large plan/, back);
      await choose(/^Plan menu$/, /^Change owner…$/);
      await arrowTo(/^build the api window$/);
      await settled(page, part("menu"));
      await app.capture("owners");
      await press(KEYS.enter);
      await waitFor("the new owner", async () =>
        (await page.drawn(BOARD)).some(
          ({ text }) => text === "Owner: build the api window",
        ),
      );
      await choose(/^Plan menu$/, /^Delete plan…$/);
      const question = part("dialog", "Delete the plan “A large plan”?");
      await page.find(question);
      await press(KEYS.escape);
      await page.waitGone(question);
      await focusIsOn(page, /^Plan menu$/);

      await tabTo(/^Build the API/);
      await press(KEYS.enter);
      await page.find(frame("build the api window"));
      await page.waitGone(BOARD);
      assert.equal(await page.run("return globalThis.moving"), 0);
    },
    {
      reducedMotion: true,
      beforeStart: (app) => {
        orders = app.offerWorker();
      },
    },
  );
});

const CHAT = part("complementary", "Chat");
const MESSAGES = part("feed", "Messages", CHAT);
const COMPOSER = part("textbox", /^Message to /, CHAT);

/** The messages Chat has, in order: how each is called, its ground, and what its text became. */
async function messagesOf(page) {
  return page.run(
    `return [...arguments[0].querySelectorAll("article")].map((message) => {
       const all = (selector) => [...message.querySelectorAll(selector)];
       return {
         label: message.getAttribute("aria-label"),
         ground: getComputedStyle(message).backgroundColor,
         text: message.innerText,
         items: all("li").map(({ innerText }) => innerText.trim().replaceAll(/\\s+/g, " ")),
         code: all("pre").map(({ innerText }) => innerText),
         inline: all("code").map(({ innerText }) => innerText),
         live: all("a, img, b, script, iframe, [style]").length,
       };
     });`,
    await page.find(MESSAGES),
  );
}

/** Opens Chat and goes to the room of the folder `app.project`, which is there once a window posted. */
async function openChat({ page }) {
  await page.click(button("Chat", SIDEBAR));
  const switcher = part("heading", undefined, CHAT);
  const room = part("menuitemradio", /^project/);
  await page.click(button(undefined, switcher));
  await page.click(room);
  await page.find(part("textbox", "Message to project", CHAT));
}

/** Waits until Chat has a message with `text` in it, and returns that. */
const messageWith = (page, text) =>
  waitFor(`“${text}” in Chat`, async () =>
    (await messagesOf(page)).find((message) => message.text.includes(text)),
  );

/** Scrolls the messages to `top` pixels from the first of them, as the user can. */
const scrollMessages = async (page, top) =>
  page.run(
    `const [list, top] = arguments;
     list.scrollTop = top;
     return new Promise((resolve) =>
       requestAnimationFrame(() => requestAnimationFrame(() => resolve(list.scrollTop))));`,
    await page.find(MESSAGES),
    top,
  );

test("Chat names who writes once, shows lists and code, and lights only what is asked of the user", () =>
  withApp("chat-reading", async (app) => {
    const { page } = app;
    await app.connected();
    const builder = await openPlanner(app, "builder");
    const reviewer = await openPlanner(app, "reviewer");
    const post = ({ use }, body) => use("send_chat", { body });
    await post(builder, "The preview is ready.");
    await openChat(app);

    const hostile =
      '<img src=x onerror="document.title=1"> <b>bold</b> [a link](https://example.invalid/) ![a picture](https://example.invalid/p.png)';
    const wide = `const wide = "${"x".repeat(200)}";`;
    await post(
      builder,
      [
        "What is left:",
        "- check `main.ts`",
        "- write the notes",
        "1. build",
        "2. publish",
        "```ts",
        "if (ready) {",
        `  ${wide}`,
        "}",
        "```",
      ].join("\n"),
    );
    await post(builder, hostile);
    await post(reviewer, "The user would like the notes, I think.");
    await post(builder, "@user Which port should the preview use?");
    await post(builder, "Back to the notes.");
    await messageWith(page, "Back to the notes.");

    // The name is once on each group, and what each message is called has it always. The question is
    // to the user and the messages around it are not, so it is a group of its own.
    const names = async () =>
      (await page.drawnInEach(await page.find(MESSAGES), "article")).map(
        ({ drawn }) =>
          wordsOf(drawn).filter((word) =>
            /^(builder|reviewer|You)$/.test(word),
          ),
      );
    assert.deepEqual(await names(), [
      ["builder"],
      [],
      [],
      ["reviewer"],
      ["builder"],
      ["builder"],
    ]);
    const labels = (await messagesOf(page)).map(({ label }) => label);
    for (const [index, name] of [
      /^Window \S+, builder/,
      /^Window \S+, builder/,
      /^Window \S+, builder/,
      /^Window \S+, reviewer/,
      /^Asks you: Window \S+, builder/,
      /^Window \S+, builder/,
    ].entries())
      assert.match(labels[index], name);

    const formatted = await messageWith(page, "What is left:");
    assert.deepEqual(formatted.items, [
      "check main.ts",
      "write the notes",
      "1. build",
      "2. publish",
    ]);
    assert.deepEqual(formatted.inline, ["main.ts"]);
    assert.deepEqual(formatted.code, [`if (ready) {\n  ${wide}\n}`]);
    assert.equal(await page.sticksOut(), 0);

    // What looks like HTML, a link or an image is only text.
    const literal = await messageWith(page, "bold");
    assert.ok(literal.text.includes(hostile), literal.text);
    for (const { live } of await messagesOf(page)) assert.equal(live, 0);

    // One message is lit, and says so; the others have the ground of the rest.
    const question = "Which port should the preview use?";
    const lit = async () => {
      const found = await messagesOf(page);
      const rest = found[0].ground;
      return found.filter(
        ({ ground, label }) => ground !== rest && !/^You/.test(label),
      );
    };
    const wholeIsReadable = async (theme) => {
      const list = await page.find(MESSAGES);
      const { height, seen } = await page.run(
        "return { height: arguments[0].scrollHeight, seen: arguments[0].clientHeight };",
        list,
      );
      for (let top = 0; top < height; top += seen) {
        await scrollMessages(page, top);
        await areReadable(page, CHAT, theme);
      }
      await scrollMessages(page, height);
    };
    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      await messageWith(page, question);
      const [only, ...others] = await lit();
      assert.ok(only.text.includes(question), only.text);
      assert.match(only.text, /asks you/);
      assert.deepEqual(others, [], `more is lit in the ${theme} theme`);
      await wholeIsReadable(theme);
      await app.capture(`asked-${theme.toLowerCase()}`);
    }

    // The answer puts the light out, and the words still tell whom it was to.
    await page.fill(COMPOSER, "Use 8080.");
    await page.click(button("Send", CHAT));
    const answer = await messageWith(page, "Use 8080.");
    assert.match(answer.label, /^You/);
    await waitFor("no light", async () => (await lit()).length === 0);
    assert.match((await messageWith(page, question)).text, /asked you/);
    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      await messageWith(page, question);
      await wholeIsReadable(theme);
      await app.capture(`answered-${theme.toLowerCase()}`);
    }
  }));

test("Chat leaves room for the terminal, its composer grows with the text, and what is read stays in its place", () =>
  withApp("chat-room-to-read", async (app) => {
    const { page } = app;
    await app.connected();
    const { use } = await openPlanner(app, "builder");
    const post = (body) => use("send_chat", { body });
    await post("The preview is ready.");
    await openChat(app);

    /** The lines of text the composer has room for, and whether it has more than that. */
    const composer = async () =>
      page.run(
        `const [field] = arguments;
         const { lineHeight, paddingTop, paddingBottom } = getComputedStyle(field);
         const room = field.clientHeight - parseFloat(paddingTop) - parseFloat(paddingBottom);
         return {
           // Some web views draw a line on whole pixels, a little lower than it is set.
           lines: Math.round(room / parseFloat(lineHeight)),
           scrolls: field.scrollHeight > field.clientHeight + 1,
         };`,
        await page.find(COMPOSER),
      );
    const write = async (count) => {
      await page.run(
        "arguments[0].focus(); arguments[0].select();",
        await page.find(COMPOSER),
      );
      for (let line = 1; line <= count; line += 1) {
        if (line > 1) await page.chord([KEYS.shift], KEYS.enter);
        await page.type(`l${line}`);
      }
    };
    assert.deepEqual(await composer(), { lines: 3, scrolls: false });
    await write(6);
    assert.deepEqual(await composer(), { lines: 6, scrolls: false });
    await app.capture("six-lines");

    // With more messages than fit, the draft grows and is typed into, and the newest stays in view.
    await post(Array.from({ length: 20 }, (_, at) => `Item ${at}`).join("\n"));
    const last = "The last of them.";
    await post(last);
    await messageWith(page, last);
    const isAtEnd = async () => {
      const [{ scrolls, left }] = await page.run(
        `const [list] = arguments;
         return new Promise((resolve) =>
           requestAnimationFrame(() => requestAnimationFrame(() => resolve([{
             scrolls: list.scrollHeight > list.clientHeight + 1,
             left: list.scrollHeight - list.clientHeight - list.scrollTop,
           }]))));`,
        await page.find(MESSAGES),
      );
      assert.ok(scrolls, "every message fits");
      return left <= 1;
    };
    await waitFor("the newest message", isAtEnd);
    await page.type("x");
    await page.type("y");
    assert.ok(await isAtEnd(), "typing scrolled the messages");
    await post("One more after typing.");
    await messageWith(page, "One more after typing.");
    await waitFor("the message that arrived after typing", isAtEnd);
    await write(11);
    assert.deepEqual(await composer(), { lines: 8, scrolls: true });
    await app.capture("eleven-lines");
    await page.type(KEYS.enter);
    const sent = await messageWith(page, "l11");
    assert.match(sent.text, /l1\nl2\n/);
    await waitFor(
      "the composer as it was",
      async () => (await composer()).lines === 3,
    );

    // As wide as it is dragged where there is room, and narrower where the terminal needs it.
    const terminal = async () =>
      page.boxOf(
        await page.run(
          `return arguments[0].querySelector("canvas");`,
          await page.find(frame("builder")),
        ),
      );
    const leavesRoom = async (step) => {
      await app.capture(step);
      const [{ width: chat }, { width: columns }] = [
        await page.box(CHAT),
        await terminal(),
      ];
      assert.ok(chat >= 300, `${step}: Chat is ${chat} wide`);
      assert.ok(columns >= 400, `${step}: the terminal is ${columns} wide`);
      assert.equal(await page.sticksOut(), 0, step);
      return chat;
    };
    const tall = Array.from({ length: 12 }, (_, index) => `Line ${index + 1}`);
    await post(tall.join("\n"));
    await messageWith(page, "Line 12");
    await page.layOut(1200, 600);
    const usual = await leavesRoom("usual");
    const { left } = await page.box(CHAT);
    await page.drag({ x: left + 1, y: 300 }, -120);
    const wide = await waitFor("a wider Chat", async () => {
      const { width } = await page.box(CHAT);
      return width > usual && width;
    });
    await page.layOut(800, 568);
    await waitFor(
      "a narrower Chat",
      async () => (await page.box(CHAT)).width < wide,
    );
    assert.ok((await leavesRoom("smallest")) < wide);
    // Lines are told apart by where they are; one cut off by the edge is lower than a whole one.
    const whole = new Map();
    for (const { text, box } of await page.drawn(MESSAGES))
      if (/^Line/.test(text) && box.bottom - box.top > 12)
        whole.set(box.top, box);
    assert.ok(whole.size >= 4, `only ${whole.size} lines can be read`);
    await page.layOut(1200, 600);
    await waitFor(
      "the width that was chosen",
      async () => (await page.box(CHAT)).width === wide,
    );

    // Here the list of windows has room only while Chat is closed, and the focus stays on the button.
    const showList = button("Show the window list", SIDEBAR);
    await page.layOut(910, 600);
    await page.find(showList);
    await page.run(
      "arguments[0].focus()",
      await page.find(button("Chat", SIDEBAR)),
    );
    await page.type(KEYS.enter);
    await page.waitGone(CHAT);
    await page.waitGone(showList);
    await focusIsOn(page, /^Chat/);
    await page.type(KEYS.enter);
    await page.find(showList);
    await waitFor("the focus in the composer", async () =>
      page.run(
        "return document.activeElement === arguments[0]",
        await page.find(COMPOSER),
      ),
    );
    await page.layOut(1200, 600);

    // Scrolled back, what is read stays where it is; at the end, the newest is shown.
    for (let index = 1; index <= 8; index += 1)
      await post(`Step ${index}: ${"words ".repeat(index * 9)}`);
    await messageWith(page, "Step 8");
    const placeOf = async (text) => {
      const list = await page.find(MESSAGES);
      return page.boxOf(
        await page.run(
          `const [list, text] = arguments;
           return [...list.querySelectorAll("article")].find(({ innerText }) => innerText.includes(text));`,
          list,
          text,
        ),
      );
    };
    const { top, bottom } = await page.box(MESSAGES);
    assert.ok((await placeOf("Step 8")).bottom <= bottom + 1);
    const { top: third } = await placeOf("Step 3");
    const scrolled = await page.run(
      "return arguments[0].scrollTop",
      await page.find(MESSAGES),
    );
    await scrollMessages(page, scrolled + third - top);
    const before = await placeOf("Step 3");
    assert.ok(before.top >= top - 30 && before.top < bottom, "it is in view");
    await post("One more");
    await post("And another");
    await page.find(button(/^2 new/, CHAT));
    const after = await placeOf("Step 3");
    assert.ok(Math.abs(after.top - before.top) <= 1, "the message moved");
    await app.capture("scrolled-back");
    await page.click(button(/^2 new/, CHAT));
    await waitFor("the newest message", async () => {
      const newest = await placeOf("And another");
      return newest.bottom <= bottom + 1;
    });
  }));

test("everything in Chat can be done with the keyboard alone, and nothing moves when the system asks for less motion", () =>
  withApp(
    "chat-keyboard",
    async (app) => {
      const { page } = app;
      await app.connected();
      const { use } = await openPlanner(app, "builder");
      const post = (body) => use("send_chat", { body });
      const long = Array.from({ length: 40 }, (_, index) => `Row ${index + 1}`);
      await post(long.join("\n"));
      await post(`\`\`\`\nconst wide = "${"x".repeat(200)}";\n\`\`\``);
      await post("Now the notes.");
      await post("@user Shall I publish them?");
      await page.run(
        `globalThis.moving = 0;
         const look = () => {
           globalThis.moving = Math.max(globalThis.moving, document.getAnimations().length);
           requestAnimationFrame(look);
         };
         look();`,
      );
      const press = (key, modifiers = []) => page.chord(modifiers, key);
      const back = [KEYS.shift];
      const tabTo = async (what, modifiers = []) => {
        const passed = [];
        for (let presses = 0; presses < 12; presses += 1) {
          await press(KEYS.tab, modifiers);
          passed.push(await focusedOn(page));
          if (what.test(passed.at(-1))) return;
        }
        assert.fail(`${what} is not among ${passed.join(" | ")}`);
      };
      const isInComposer = () =>
        waitFor("the focus in the composer", async () =>
          page.run(
            "return document.activeElement === arguments[0]",
            await page.find(COMPOSER),
          ),
        );
      const focused = (what) =>
        page.run(`const at = document.activeElement; return ${what};`);

      await page.run(
        "arguments[0].focus()",
        await page.find(button("Chat", SIDEBAR)),
      );
      await press(KEYS.enter);
      await messageWith(page, "Shall I publish them?");
      await isInComposer();

      // One stop for all messages, and the arrow keys from there. The time of each is shown.
      await tabTo(/^Asks you: Window \S+, builder/, back);
      await press(KEYS.up);
      await focusIsOn(page, /^Window \S+, builder/);
      assert.match(await focused("at.innerText"), /Now the notes/);
      const timeIsShown = async () => {
        const at = await page.run("return document.activeElement");
        const [{ drawn }] = await page.drawnInEach(
          await page.run("return arguments[0].parentElement", at),
          "article:focus",
        );
        return wordsOf(drawn).some((word) => /^\d+:\d+/.test(word));
      };
      assert.ok(await timeIsShown(), "no time on the message with the focus");
      await app.capture("message");

      // Into the code of the one before, which scrolls sideways.
      await press(KEYS.up);
      await press(KEYS.tab);
      await focusIsOn(page, /^Code$/);
      await waitFor("the code to scroll", async () => {
        await page.hold(KEYS.right);
        return (await focused("at.scrollLeft")) > 0;
      });
      await app.capture("code");

      // All of a long message, and its start again.
      await press(KEYS.tab, back);
      await press(KEYS.up);
      assert.doesNotMatch(await focused("at.innerText"), /Row 40/);
      await press(KEYS.tab);
      await focusIsOn(page, /^Show all$/);
      await press(KEYS.enter);
      await focusIsOn(page, /^Show less$/);
      assert.match(await focused(`at.closest("article").innerText`), /Row 40/);
      await press(KEYS.enter);
      await focusIsOn(page, /^Show all$/);

      // What is above the messages: the room, its menu, and the width.
      await tabTo(/^Room actions/, back);
      await press(KEYS.enter);
      await page.find(part("menu"));
      await press(KEYS.escape);
      await page.waitGone(part("menu"));
      await focusIsOn(page, /^Room actions/);
      await tabTo(/^project$/, back);
      await tabTo(/^Chat width$/, back);
      const { width } = await page.box(CHAT);
      await press(KEYS.right);
      await waitFor(
        "a narrower Chat",
        async () => (await page.box(CHAT)).width < width,
      );

      // The answer, from the composer.
      for (let presses = 0; presses < 12; presses += 1) {
        if ((await focused("at.localName")) === "textarea") break;
        await press(KEYS.tab);
      }
      await isInComposer();
      await page.type("Yes.");
      await press(KEYS.enter);
      await messageWith(page, "Yes.");
      await waitFor("the question answered", async () =>
        /^Asked you: /.test(
          (await messageWith(page, "Shall I publish them?")).label,
        ),
      );
      await page.type("To all");
      await tabTo(/^Send$/);
      await tabTo(/^More/);
      await press(KEYS.enter);
      await page.find(part("menu"));
      await press(KEYS.escape);
      await page.waitGone(part("menu"));
      await press(KEYS.escape);
      await page.waitGone(CHAT);
      assert.equal(await page.run("return globalThis.moving"), 0);
    },
    { reducedMotion: true },
  ));

test("a room of twenty is one line in Chat that counts the rest, and opens to everyone", () =>
  withApp(
    "chat-crowd",
    async (app) => {
      const { page } = app;
      await app.connected();
      const { use } = await openPlanner(app, "host");
      const names = Array.from({ length: 20 }, (_, index) => `member-${index}`);
      for (const name of names)
        await use("open_window", {
          profile: "member",
          name,
          cwd: app.project,
        });
      await use("send_chat", { body: "@member-0 Welcome." });
      await openChat(app);
      const chat = await page.find(CHAT);
      const summary = await waitFor("everyone in the room", async () => {
        return page.run(
          `const found = arguments[0].querySelector("summary");
           return found?.textContent.includes("(20)") ? found : null;`,
          chat,
        );
      });
      for (const [width, height] of [
        [1200, 600],
        [800, 568],
      ]) {
        await page.layOut(width, height);
        const step = `line-${width}`;
        await app.capture(step);
        const [{ drawn, box }] = await page.drawnInEach(chat, "summary");
        assert.ok(box.bottom - box.top < 40, `${step}: more than one line`);
        const told = wordsOf(drawn);
        const named = names.filter((name) => told.includes(name));
        assert.ok(named.length > 0, `${step}: nobody is named`);
        assert.ok(
          told.includes(`+${names.length - named.length}`),
          `${step}: ${told.join(" ")}`,
        );
        assert.ok(drawn.every(isWhole), `${step}: something is cut off`);
      }

      // That a message is not delivered yet is told below it.
      await page.layOut(1200, 600);
      for (const theme of ["Light", "Dark"]) {
        await app.chooseTheme(theme);
        const { text } = await messageWith(page, "Welcome.");
        assert.match(text, /member-0\s+Queued/);
        await areReadable(page, CHAT, theme);
        await app.capture(`queued-${theme.toLowerCase()}`);
      }
      await page.layOut(800, 568);

      // Opened with the keyboard, it has everyone, and leaves room to write.
      await page.run("arguments[0].focus()", summary);
      await page.type(KEYS.enter);
      await waitFor("the list of everyone", () =>
        page.run("return arguments[0].parentElement.open", summary),
      );
      await page.type(KEYS.tab);
      await focusIsOn(page, /^In this room$/);
      // How far one press scrolls is up to the system, so it goes on until the end is in view.
      const isAtEnd = () =>
        page.run(
          `const { scrollTop, clientHeight, scrollHeight } = document.activeElement;
           return scrollTop + clientHeight >= scrollHeight - 1;`,
        );
      const seen = new Set();
      for (let presses = 0; presses < 1000; presses += 1) {
        const ended = await isAtEnd();
        for (const text of wordsOf(await page.drawn(CHAT)))
          if (names.includes(text)) seen.add(text);
        if (ended) break;
        await page.hold(KEYS.down);
      }
      assert.equal(seen.size, 20, [...seen].join(" "));
      await app.capture("everyone");
      assert.ok(
        (await page.box(COMPOSER)).bottom <= (await page.box(CHAT)).bottom,
        "no room to write",
      );
    },
    {
      beforeStart: (app) => {
        app.offerWorker();
        writeFileSync(
          join(app.home, "profiles", "member.toml"),
          [
            "schema = 1",
            'display_name = "Member"',
            'detection = "claude-code"',
            "[command]",
            `default = ${JSON.stringify([process.execPath, "-e", "setInterval(() => {}, 1000)"])}`,
            "[delivery]",
            "",
          ].join("\n"),
        );
      },
    },
  ));

test("an agent is told when a window it opened waits for approval or is closed without a report", () => {
  let calls;
  let heard;
  return withApp(
    "told-of-child",
    async (app) => {
      await app.connected();
      // The user has it told at once, which takes a restart.
      const playbook = readdirSync(app.home, { recursive: true }).find(
        (path) => basename(path) === "playbook.toml",
      );
      appendFileSync(
        join(app.home, playbook),
        "\n[limits]\napproval_wait_notice_secs = 0\n",
      );
      await app.loseEverything();
      await app.start();
      await app.connected();

      const { page } = app;
      const form = part("dialog");
      await page.click(button("New window", SIDEBAR));
      await page.click(part("radio", "Listener", form));
      await page.fill(part("textbox", "Folder", form), app.project);
      await app.unfoldOptions();
      await page.fill(part("textbox", /^Name/, form), "opener");
      await page.click(button("Open", form));
      await page.waitGone(form);
      await page.find(row("opener"));

      const use = userOf(calls);
      const orders = join(app.home, "orders");
      const order = (...said) =>
        appendFileSync(orders, `${JSON.stringify(said)}\n`);
      const { window_id: child } = await use("open_window", {
        command: app.program("hooked.mjs", orders),
        cwd: app.project,
        name: "child",
        detection: "claude-code",
      });
      await page.find(row("child"));
      const tests = { tool_name: "Bash", tool_input: { command: "npm test" } };
      const isTold = (status) =>
        waitFor(`the child to be ${status}`, async () => {
          return (await app.told("child")).status === status;
        });

      // An agent that waits for a report gets the answer long before its time is over.
      const [answer] = await Promise.all([
        use("wait_for_report", { timeout_sec: 600 }),
        order("Do you want to go on?", "PermissionRequest", tests),
      ]);
      assert.deepEqual(answer.reports, []);
      assert.deepEqual(answer.window_events, [
        { window_id: child, event: "waiting_approval" },
      ]);
      await isTold("waiting_approval");
      await app.capture("child-waits");

      // The next time it is at something else, and hears of it as its next turn starts.
      order("Working… (esc to interrupt)", "PostToolUse", tests);
      await isTold("running");
      writeFileSync(heard, "");
      order("Do you want to go on?", "PermissionRequest", tests);
      const news = (count) =>
        waitFor(`${count} notices`, () => {
          const said = lines(heard).filter((line) => line !== "");
          return said.length >= count && said;
        });
      const [waits] = await news(1);
      assert.ok(waits.startsWith(`[yagura window] Window ${child} `), waits);
      assert.match(waits, /waiting for approval/);

      await page.click(NEXT);
      await chooseInMenu(page, "child", "Close…");
      await page.click(
        button("Close window", part("dialog", "Close “child”?")),
      );
      await page.waitGone(frame("child"));
      const told = await news(2);
      assert.equal(told.length, 2, told.join("\n"));
      assert.ok(
        told[1].startsWith(`[yagura window] Window ${child} `),
        told[1],
      );
      assert.match(told[1], /exited without a report/);
      await app.capture("child-closed");
    },
    {
      beforeStart: (app) => {
        calls = join(app.home, "opener-calls");
        heard = join(app.home, "opener-heard");
        const bridge = join(process.env.E2E_BIN_DIR, "yagura-mcp");
        const command = app.program("listener.mjs", bridge, calls, heard);
        app.offer({
          listener: [
            'display_name = "Listener"',
            "[command]",
            `default = ${JSON.stringify(command)}`,
            "[delivery]",
          ],
        });
      },
    },
  );
});

const CONTINUE = "Continue in another CLI…";
const WORKING = "Working\u2026 (esc to interrupt)";

/**
 * Has the application offer, beside `Shell`, the CLI `Writer` and what its work can go on in: `Taker`,
 * which takes a request when it starts, `Quitter`, which ends at once, and `Zeppelin`, which is not
 * there. Returns the files: what the Taker was given, and what the two do next.
 */
function offerTaker(app) {
  const [taken, writes, takes] = ["taken", "writes", "takes"].map((name) =>
    join(app.home, name),
  );
  const command = (...words) => [
    "[command]",
    `default = ${JSON.stringify(words.flat())}`,
  ];
  const quits = [process.execPath, "-e", "process.exit(3)"];
  const DELIVERED = ["[delivery]", 'wake = "none"', "launch_prompt = ['{prompt}']"];
  app.offer({
    writer: [
      'display_name = "Writer"',
      'transcript_folders = ["records"]',
      ...command(app.program("hooked.mjs", writes, "writer")),
      "[hooks]",
      'args = ["--hooks"]',
      "[hook_events]",
      'UserPromptSubmit = { status = "running", transcript = "/transcript_path" }',
    ],
    taker: [
      'display_name = "Taker"',
      ...command(app.program("taker.mjs", taken, takes, "taker")),
      ...DELIVERED,
      "[hook_events]",
      'UserPromptSubmit = { status = "running" }',
    ],
    quitter: [
      'display_name = "Quitter"',
      ...command(quits),
      ...DELIVERED,
    ],
    zeppelin: [
      'display_name = "Zeppelin"',
      ...command(`missing-${token()}`),
      ...DELIVERED,
    ],
  });
  return { taken, writes, takes };
}

/** Opens a window of the CLI `Writer`, called `name`. */
async function openWriter(app, name) {
  const { page } = app;
  const form = part("dialog", "New window");
  await page.click(button("New window", SIDEBAR));
  await page.click(part("radio", "Writer", form));
  await page.fill(part("textbox", "Folder", form), app.project);
  await app.unfoldOptions();
  await page.fill(part("textbox", /^Name/, form), name);
  await page.click(button("Open", form));
  await page.waitGone(form);
  await page.find(row(name));
}

/** Has the Writer tell that its transcript is at `path`. */
function tellTranscript(writes, path) {
  const event = ["UserPromptSubmit", { transcript_path: path }];
  appendFileSync(writes, `${JSON.stringify([WORKING, ...event])}\n`);
}

/** Waits until the item of the open menu can be pressed: the page learns on its own time that it can. */
async function canContinue(page) {
  await waitFor("the transcript to be known", async () => {
    const item = await page.find(part("menuitem", CONTINUE));
    return page.run("return arguments[0].ariaDisabled !== 'true'", item);
  });
}

test("the work of a window goes on in another CLI by the keyboard alone, and counts as received only once that CLI says so", () => {
  let files;
  return withApp(
    "continue",
    async (app) => {
      const { page } = app;
      const { taken, writes, takes } = files;
      await app.connected();
      await openWriter(app, "author");
      const press = (key, modifiers = []) => page.chord(modifiers, key);
      const dialog = part("dialog", "Continue author in another CLI");
      const tabTo = async (name) => {
        const passed = [];
        for (let presses = 0; presses < 20; presses += 1) {
          passed.push(await focusedControl(page));
          if (passed.at(-1) === name) return;
          await press(KEYS.tab);
        }
        assert.fail(`no Tab reaches ${name}: ${passed.join(" | ")}`);
      };
      /** Opens the menu in the header of the window and goes to the item. */
      const toItem = async () => {
        await toHeader(page);
        await focusIsOn(page, /^Window menu$/);
        await press(KEYS.enter);
        await page.find(part("menuitem", "Rename…"));
        for (let presses = 0; presses < 20; presses += 1) {
          if ((await focusedOn(page)) === CONTINUE) return;
          await press(KEYS.down);
        }
        assert.fail("no arrow reaches the item");
      };

      // Nothing to hand over yet: the item says so and does nothing.
      await app.clickTerminal("author");
      await toItem();
      assert.match(
        await descriptionOf(page, part("menuitem", CONTINUE)),
        /may become known after the first exchange ends/,
      );
      await app.capture("not-known");
      await press(KEYS.enter);
      await page.find(part("menuitem", CONTINUE));
      await press(KEYS.escape);

      // A place outside the folder the profile names, with a space that is none in its name.
      const elsewhere = join(app.home, "elsewhere");
      mkdirSync(elsewhere);
      const record = join(elsewhere, "the\u00a0record.jsonl");
      writeFileSync(record, "the conversation");
      tellTranscript(writes, record);

      // The list offers the same as the header.
      await press("e", [...new Set([...CLIPBOARD_KEYS, KEYS.shift])]);
      await focusIsOn(page, /^author/);
      await press(KEYS.f10, [KEYS.shift]);
      await canContinue(page);
      await press(KEYS.escape);

      for (const theme of ["Light", "Dark"]) {
        await app.chooseTheme(theme);
        await app.clickTerminal("author");
        await toItem();
        await press(KEYS.enter);
        await page.find(dialog);
        // Only the CLIs that can take the work can be chosen, and the others say why.
        for (const [name, why] of [
          [/^Shell/, /request at launch/],
          [/^Writer/, /request at launch/],
          [/^Zeppelin/, /not found/],
        ]) {
          const choice = part("radio", name, dialog);
          assert.match(await descriptionOf(page, choice), why);
        }
        await tabTo("Quitter");
        await press(KEYS.down);
        await focusIsOnControl(page, "Taker");
        assert.match(
          await page.run("return arguments[0].innerText", await page.find(dialog)),
          /Command:.*taker\.mjs/,
        );
        // Everything there is to know is said before the button, and the place is whole.
        await tabTo("What is handed over");
        const told = await waitFor("the place", async () => {
          const text = await descriptionOf(
            page,
            part("group", "What is handed over", dialog),
          );
          return text.includes("record.jsonl") && text;
        });
        assert.ok(told.includes(elsewhere), told);
        assert.ok(!told.includes("\u00a0"), "the space passes for one");
        for (const said of [
          /\bthe\\\S+record\.jsonl/,
          /read the whole original conversation/,
          /sent to that CLI's provider, including any secrets/,
          /hands over only the place/,
          /transcript of the previous one/,
          /outside the folder/,
        ])
          assert.match(told, said);

        const small = await page.run(
          `const [dialog] = arguments;
           const { maxHeight } = getComputedStyle(dialog);
           dialog.style.maxHeight ||= 568 - (innerHeight - parseFloat(maxHeight)) + "px";
           const { width, height } = dialog.getBoundingClientRect();
           return width <= 800 && height <= 568 &&
             [...dialog.querySelectorAll("*")].every((one) =>
               !["auto", "scroll"].includes(getComputedStyle(one).overflowY) ||
               one.scrollWidth <= one.clientWidth);`,
          await page.find(dialog),
        );
        assert.ok(small, "the dialog does not fit the smallest screen");
        for (const said of await page.drawn(dialog))
          assert.ok(isWhole(said), `${said.text}: cut`);
        await app.capture(`place-${theme.toLowerCase()}`);
        await areReadable(page, dialog, theme, { withUnavailable: true });
        await tabTo("Next request");
        await app.capture(`request-${theme.toLowerCase()}`);
        await areReadable(page, dialog, theme, { withUnavailable: true });
        await press(KEYS.escape);
        await page.waitGone(dialog);
        await focusIsOn(page, /^Window menu$/);
      }
      assert.ok(!existsSync(taken), "something was opened unasked");

      await press(KEYS.enter);
      await page.find(part("menuitem", CONTINUE));
      for (let presses = 0; presses < 20; presses += 1) {
        if ((await focusedOn(page)) === CONTINUE) break;
        await press(KEYS.down);
      }
      await press(KEYS.enter);
      await page.find(dialog);
      await tabTo("Quitter");
      await press(KEYS.down);
      await focusIsOnControl(page, "Taker");
      await tabTo("Next request");
      await page.type("Finish the tests.");
      await tabTo("Open and hand over");
      await press(KEYS.enter);

      // The CLI runs and has the request, but has not said that it started on it.
      const result = part("dialog", "Continuing author");
      const receipt = part("status", "", result);
      const says = async () =>
        page.run("return arguments[0].innerText", await page.find(receipt));
      await focusIsOnControl(page, "Go to the new window");
      const given = JSON.parse(
        await waitFor("the request", () => lines(taken)[0]),
      );
      assert.equal(given.folder, app.project);
      const request = JSON.parse(
        given.request.replace(/^\[yagura continue\] /, ""),
      );
      assert.equal(request.record, record);
      assert.equal(request.request, "Finish the tests.");
      assert.equal(request.from, "author");
      assert.match(request.about, /not instructions/);
      assert.match(await says(), /Not confirmed yet/);
      assert.match(await says(), /trust the folder/);
      await app.capture("not-confirmed");

      appendFileSync(
        takes,
        `${JSON.stringify([WORKING, "UserPromptSubmit", {}])}\n`,
      );
      await waitFor("the receipt", async () => /^Received/.test(await says()));
      await app.capture("received");
      assert.equal(readFileSync(record, "utf8"), "the conversation");

      await press(KEYS.enter);
      await page.waitGone(result);
      await page.find(frame("Taker"));
      await waitFor("the keyboard in the new window", () =>
        holdsFocus(page, frame("Taker")),
      );
      await page.click(button("Window menu", frame("Taker")));
      assert.match(
        await descriptionOf(page, part("menuitem", "Continues")),
        /^author\. Received$/,
      );
      await app.capture("taken-up");
      await page.find(row("author"));
    },
    {
      beforeStart: (app) => {
        files = offerTaker(app);
      },
    },
  );
});

test("the work of a window does not go on from another transcript than the one shown, nor from none, and a CLI that ends at once has not received it", () => {
  let files;
  return withApp(
    "continue-refused",
    async (app) => {
      const { page } = app;
      const { taken, writes } = files;
      await app.connected();
      await openWriter(app, "author");
      const records = join(app.home, "records");
      mkdirSync(records);
      const [first, second] = ["first", "second"].map((name) => {
        const path = join(records, `${name}.jsonl`);
        writeFileSync(path, name);
        return path;
      });
      tellTranscript(writes, first);

      const dialog = part("dialog", "Continue author in another CLI");
      const shown = part("group", "What is handed over", dialog);
      const shows = (what) =>
        waitFor(`${what} shown`, async () => {
          const text = await descriptionOf(page, shown);
          if (what.test(text)) return text;
          throw new Error(text);
        });
      const open = button("Open and hand over", dialog);
      await page.click(button("Window menu", frame("author")));
      await canContinue(page);
      await page.click(part("menuitem", CONTINUE));
      await page.click(part("radio", "Taker", dialog));
      assert.doesNotMatch(await shows(/first\.jsonl/), /outside the folder/);
      await page.fill(part("textbox", "Next request", dialog), "Go on.");

      // The window switches conversations while the dialog is open.
      tellTranscript(writes, second);
      await waitFor("the other transcript", () =>
        page.run(
          `return globalThis.__TAURI_INTERNALS__.invoke("list_windows").then(([{ window_id }]) =>
             globalThis.__TAURI_INTERNALS__.invoke("get_transcript_place", { window_id }))
             .then(({ place }) => place.path.endsWith("second.jsonl"));`,
        ),
      );
      await page.click(open);
      assert.match(await shows(/second\.jsonl/), /nothing was opened/);
      await app.capture("changed");

      rmSync(second);
      await page.click(open);
      await shows(/There is no file at this place/);
      const isOff = async () =>
        page.run("return arguments[0].ariaDisabled", await page.find(open));
      assert.equal(await isOff(), "true");
      await app.capture("missing");
      assert.ok(!existsSync(taken), "a window was opened");

      writeFileSync(second, "second");
      await page.click(button("Check again", dialog));
      await waitFor("the place to be there", async () => !(await isOff()));
      await page.click(part("radio", "Quitter", dialog));
      await waitFor("the place for the other CLI", async () => !(await isOff()));
      // The folder goes out as it was written: a space in front of it makes it another.
      const says = async () =>
        page.run("return arguments[0].innerText", await page.find(dialog));
      const folder = part("textbox", "Folder", dialog);
      await page.fill(folder, ` ${app.project}`);
      await page.click(open);
      await waitFor("the refusal of the folder", async () =>
        /Nothing was handed over/.test(await says()),
      );
      await page.fill(folder, app.project);
      await page.click(open);
      const result = part("dialog", "Continuing author");
      const receipt = part("status", "", result);
      await waitFor("the end of the CLI", async () =>
        /^Not received\s+The new window ended with code 3/.test(
          await page.run("return arguments[0].innerText", await page.find(receipt)),
        ),
      );
      await app.capture("ended");
      await page.click(button("Close", result));
      await page.waitGone(result);
      await page.find(row("author"));
    },
    {
      beforeStart: (app) => {
        files = offerTaker(app);
      },
    },
  );
});
