// Drives the built yagura through its screen. Each test has an application and data of its own.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { appendFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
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

      await app.chooseTheme(theme);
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

test("the marks that ask for the user say how many wait and leave the icons in view", () =>
  withApp("marks", async (app) => {
    const { page } = app;
    await app.connected();
    const command = app.agent({
      plan: "Waiting plan",
      window: "asker",
      vendor: "claude-code",
      plans: 12,
    });
    await app.openWindow({ command, folder: app.project, name: "agent" });

    const rail = part("navigation", "");
    const board = part("region", "Board");
    const shown = (text) => [{ text, hides: false, fits: true }];
    for (const theme of ["Light", "Dark"]) {
      await app.chooseTheme(theme);
      await page.click(button("Board", rail));
      await page.find(
        part("img", "12 plans are waiting for your review", board),
      );
      for (const name of ["Windows", "Board", "Chat"]) {
        await waitFor(
          `the mark of ${name}`,
          async () => (await page.marks(button(name, rail))).length > 0,
        );
      }
      await app.capture(theme.toLowerCase());

      assert.deepEqual(await page.marks(button("Windows", rail)), shown("1"));
      assert.deepEqual(await page.marks(button("Board", rail)), shown("12"));
      assert.deepEqual(await page.marks(button("Chat", rail)), shown(""));
      for (const [where, numbers] of [
        [button("Windows", rail), ["1"]],
        [button("Board", rail), ["12"]],
        [part("img", undefined, board), ["12"]],
      ]) {
        const words = await page.contrasts(where);
        assert.deepEqual(
          words.map(({ text }) => text),
          numbers,
        );
        assert.ok(
          words.every(({ contrast }) => contrast >= 4.5),
          `too faint in the ${theme} theme`,
        );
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
    await page.click(row("asker"));

    const settings = part("region", "Settings");
    const fillOf = async (wanted) =>
      page.run(
        "return getComputedStyle(arguments[0]).backgroundColor",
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
    /** Has the agent use `tool`, checks the dialog that asks for it, and answers it with `decision`. */
    const decide = async (tool, headline, step, fill, decision) => {
      const answered = lines(answers).length;
      await app.clickTerminal("asker");
      await page.type(tool + KEYS.enter);
      const dialog = part("dialog", headline);
      await page.find(dialog);
      const shownAt = Date.now();
      await app.capture(step);
      assert.equal(await fillOf(button("Allow", dialog)), fill, step);
      assert.ok(
        await page.run(
          "return arguments[0] === document.activeElement",
          await page.find(button("Deny", dialog)),
        ),
        "the focus is not on Deny",
      );
      // The dialog itself takes no click until it has been up for half a second.
      await waitFor(
        "the dialog to take a click",
        () => Date.now() - shownAt > 500,
      );
      await page.click(button(decision, dialog));
      await page.waitGone(dialog);
      await waitFor("the answer", () => lines(answers).length > answered);
      return lines(answers).at(-1);
    };

    for (const theme of ["Light", "Dark"]) {
      await page.click(button("Settings", part("navigation", "")));
      await page.click(button("Appearance", settings));
      await page.click(
        part("radio", theme, part("radiogroup", "App theme", settings)),
      );
      await waitFor(
        `a screen in the ${theme} theme`,
        async () =>
          (await page.look()).brightness > 0.5 === (theme === "Light"),
      );
      await page.click(button("Close", settings));
      await page.waitGone(settings);

      const ordinary = await fillInDialog(
        "Rename window",
        "Rename",
        async () => {
          await page.click(button("Window menu", frame("asker")));
          await page.click(part("menuitem", "Rename…"));
        },
      );
      const warning = await fillInDialog("Close “asker”?", "Close window", () =>
        page.click(button("Close", frame("asker"))),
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
      await page.click(button("Close", settings));
      await page.waitGone(settings);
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
