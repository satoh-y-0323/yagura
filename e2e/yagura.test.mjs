// Drives the built yagura through its screen. Each test has an application and data of its own.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { frame, row, withApp } from "./app.mjs";
import { platform } from "./platform.mjs";
import { KEYS, button, part, randomColour, waitFor } from "./webdriver.mjs";

const { CLIPBOARD_KEYS, isRunning } = platform;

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

/** Whether nothing around what `drawn` found cuts it off sideways. */
function isWhole({ box, width }) {
  return box.right - box.left > width - 1;
}

const paint = (colour) => `paint ${colour.join(";")}`;

test("the application starts and shows its main window", () =>
  withApp("startup", async ({ page }) => {
    assert.equal(await page.run("return document.readyState"), "complete");
    await page.find(button("Windows", part("navigation")));
  }));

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

    await page.click(button("Close", frame("family")));
    await page.find(dialog);
    await app.capture("asked");
    await page.click(button("Cancel", dialog));
    await page.waitGone(dialog);
    assert.deepEqual(family.map(isRunning), [true, true]);
    await page.find(row("family"));

    await page.click(button("Close", frame("family")));
    await page.click(button("Close window", dialog));
    await page.waitGone(row("family"));
    await page.find(part("heading", "No windows open"));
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

test("the theme chosen in Settings changes how the application looks", () =>
  withApp("theme", async (app) => {
    const { page } = app;
    const settings = part("region", "Settings");
    const isBright = async () => (await page.look()).brightness > 0.5;

    await page.click(button("Settings", part("navigation")));
    await page.find(part("heading", "Appearance", settings));
    await app.capture("settings");
    // Back again as well: whichever theme it starts with, one of the choices changes it.
    for (const [theme, bright] of [
      ["Dark", false],
      ["Light", true],
      ["Dark", false],
    ]) {
      await page.click(
        part("radio", theme, part("radiogroup", "App theme", settings)),
      );
      await waitFor(
        `a screen in the ${theme} theme`,
        async () => (await isBright()) === bright,
      );
      await app.capture(theme.toLowerCase());
    }

    await page.click(button("Close", settings));
    await page.waitGone(settings);
    assert.equal(await isBright(), false, "leaving Settings undid the theme");
  }));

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

    for (const theme of ["Light", "Dark"]) {
      const areReadable = async (place, where, expected) => {
        await app.capture(`${theme.toLowerCase()}-${place}`);
        const words = await page.contrasts(where);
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

      await page.click(button("Settings", rail));
      await page.click(button("Appearance", settings));
      await page.click(
        part("radio", theme, part("radiogroup", "App theme", settings)),
      );
      await waitFor(
        `a screen in the ${theme} theme`,
        async () =>
          (await page.look()).brightness > 0.5 === (theme === "Light"),
      );
      await page.click(button("Permissions", settings));
      await areReadable("permissions", settings, [
        /^An agent can run any command/,
      ]);

      await page.click(button(/^Board/, rail));
      await page.find(button(/^Readable plan/, board));
      await areReadable("board", board, [/^Needs review$/]);

      await page.click(row("helper"));
      await page.find(frame("helper"));
      await areReadable("sidebar", part("complementary", ""), [
        /^claude-code$/,
      ]);
      await areReadable("window", frame("helper"), [/^w[0-9a-z]{8}$/]);
      await areReadable("chat", chat, [/^\d+:\d+/, /^Write a message first$/]);
    }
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
    const waiting = "release-notes-writer-for-the-documentation-site";
    const vendor = "claude-code";
    const asks = async (plan, window, name) => {
      const question = "Do you want to proceed?";
      const command = app.agent({ plan, window, vendor, question });
      await app.openWindow({ command, folder: app.project, name });
      await page.find(row(window));
    };

    const widthBefore = (await page.box(sidebar)).width;
    await asks("A plan", waiting, "agent");
    await page.find(card);
    assert.equal(
      (await page.box(sidebar)).width,
      widthBefore,
      "a long name changed the width of the list",
    );
    // A second one, for which there is only a count beside the first one's card.
    await asks("Another plan", "helper", "other agent");

    await page.click(button("Chat", rail));
    await page.fill(part("textbox", undefined, chat), "A post");
    await page.click(button("Send", chat));

    for (const theme of ["Light", "Dark"]) {
      await page.layOut(1200, 600);
      await page.click(button("Settings", rail));
      await page.click(button("Appearance", settings));
      await page.click(
        part("radio", theme, part("radiogroup", "App theme", settings)),
      );
      await page.click(button("Close", settings));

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

        await page.find(button("+1 waiting for you"));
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
        const name = sentence.find(({ text }) => text === waiting);
        assert.ok(
          name !== undefined && name.box.right - name.box.left > 80,
          `${step}: too little of the name is left`,
        );
        assert.ok(
          sentence.every((one) => one === name || isWhole(one)),
          `${step}: more than the name is cut short`,
        );

        await page.click(button(/^Board/, rail));
        await page.find(button(/^A plan/, board));
        await nothingSticksOut("board");
        await page.click(button("Settings", rail));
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
      const { right, width: before } = await page.box(sidebar);
      await page.drag({ x: right + 2, y: 300 }, width - before);
      await waitFor(
        `a list ${width} wide`,
        async () => (await page.box(sidebar)).width === width,
      );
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
