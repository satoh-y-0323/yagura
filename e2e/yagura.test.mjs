// Drives the built yagura through its screen. Each test has an application and data of its own.
import assert from "node:assert/strict";
import { randomBytes, randomInt } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { frame, row, withApp } from "./app.mjs";
import { isRunning } from "./processes.mjs";
import { KEYS, button, waitFor } from "./webdriver.mjs";

const token = () => `t${randomBytes(6).toString("hex")}`;

function lines(path) {
  return existsSync(path)
    ? readFileSync(path, "utf8").split("\n").slice(0, -1)
    : [];
}

/** Records each start with its folder, shows `text`, then records every line it is sent. */
function recorder(app, text) {
  const starts = join(app.home, "starts");
  const received = join(app.home, "received");
  const script = app.script(
    "recorder.sh",
    `echo "$$ $PWD" >> '${starts}'
printf '%s\\n' '${text}'
while IFS= read -r line; do printf '%s\\n' "$line" >> '${received}'; done
`,
  );
  return { command: ["/bin/sh", script], starts, received };
}

/** Where the terminal of the window called `name` is on the page. */
function terminalOf(page, name) {
  return page.run(
    `for (const frame of document.querySelectorAll('article')) {
       if (frame.querySelector('h2').textContent.trim() !== arguments[0]) continue;
       const { x, y, width, height } = frame.querySelector('canvas').getBoundingClientRect();
       return { x, y, width, height };
     }
     return null;`,
    name,
  );
}

/** How many pixels of that terminal have exactly the colour `rgb`. */
function pixelsOf(page, name, rgb) {
  return page.run(
    `for (const frame of document.querySelectorAll('article')) {
       if (frame.querySelector('h2').textContent.trim() !== arguments[0]) continue;
       const canvas = frame.querySelector('canvas');
       const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
       const [r, g, b] = arguments[1];
       let count = 0;
       for (let i = 0; i < data.length; i += 4) {
         if (data[i] === r && data[i + 1] === g && data[i + 2] === b) count += 1;
       }
       return count;
     }
     return 0;`,
    name,
    rgb,
  );
}

test("the application starts and shows its main window", () =>
  withApp("startup", async ({ page }) => {
    assert.equal(await page.run("return document.readyState"), "complete");
    assert.equal(
      await page.run("return document.querySelector('nav').checkVisibility()"),
      true,
    );
  }));

test("a new window runs its command in the chosen folder and draws what it prints", () =>
  withApp("open", async (app) => {
    const { page } = app;
    await app.connected();
    const colour = [randomInt(200, 256), randomInt(0, 40), randomInt(120, 256)];
    const ranIn = join(app.home, "ran-in");
    // Ten cells of a colour nothing else on the page uses.
    const script = app.script(
      "colour.sh",
      `pwd > '${ranIn}'
printf '\\033[48;2;${colour.join(";")}m          \\033[0m\\n'
read -r line
`,
    );

    await app.openWindow({
      command: ["/bin/sh", script],
      folder: app.project,
      name: "painter",
    });

    await page.find(frame("painter"));
    await waitFor(
      "the folder the command ran in",
      () => lines(ranIn).length === 1,
    );
    assert.deepEqual(lines(ranIn), [app.project]);
    await waitFor(
      "the printed colour on screen",
      async () => (await pixelsOf(page, "painter", colour)) > 500,
    );
    await app.capture("drawn");
  }));

test("text typed into a window and text copied from it reach its program", () =>
  withApp("input", async (app) => {
    const { page } = app;
    await app.connected();
    const shownText = token();
    const typed = `typed ${token()}`;
    const { command, starts, received } = recorder(app, shownText);
    await app.openWindow({ command, folder: app.project, name: "listener" });
    await waitFor("the program", () => lines(starts).length === 1);
    const terminal = await waitFor("the terminal", () =>
      terminalOf(page, "listener"),
    );
    const firstLine = [terminal.x + 30, terminal.y + 10];

    await page.clickAt(...firstLine);
    await page.type(typed + KEYS.enter);
    await waitFor("the typed line", () => lines(received).length === 1);
    assert.deepEqual(lines(received), [typed]);

    await page.clickAt(...firstLine, 2);
    await app.capture("selected");
    await page.chord([KEYS.control, KEYS.shift], "c");
    await page.chord([KEYS.control, KEYS.shift], "v");
    await page.type(KEYS.enter);
    await waitFor("the pasted line", () => lines(received).length === 2);
    assert.deepEqual(lines(received), [typed, shownText]);
  }));

test("a renamed window keeps its name and keeps running while the application is closed", () =>
  withApp("rename", async (app) => {
    await app.connected();
    const { command, starts, received } = recorder(app, "ready");
    await app.openWindow({ command, folder: app.project, name: "before" });
    await waitFor("the program", () => lines(starts).length === 1);

    await app.page.click(button("Window menu", frame("before")));
    await app.page.click(
      '//button[@role="menuitem"][normalize-space(.)="Rename…"]',
    );
    await app.page.fill("//dialog[@open]//input", "after");
    await app.page.click(button("Rename", "//dialog[@open]"));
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
    const terminal = await waitFor("the terminal", () =>
      terminalOf(app.page, "after"),
    );
    await app.page.clickAt(terminal.x + 30, terminal.y + 10);
    const typed = token();
    await app.page.type(typed + KEYS.enter);
    await waitFor(
      "the line typed after the restart",
      () => lines(received).length === 1,
    );
    assert.deepEqual(lines(received), [typed]);
    assert.equal(lines(starts).length, 1, "the program was started again");
  }));

test("closing a window asks first, then ends the window and every process it started", () =>
  withApp("close", async (app) => {
    const { page } = app;
    await app.connected();
    const pids = join(app.home, "pids");
    const script = app.script(
      "family.sh",
      `sleep 100000 &
echo "$!" >> '${pids}'
echo "$$" >> '${pids}'
wait
`,
    );
    await app.openWindow({
      command: ["/bin/sh", script],
      folder: app.project,
      name: "family",
    });
    await waitFor("both processes", () => lines(pids).length === 2);
    const family = lines(pids).map(Number);
    const dialog =
      '//dialog[@open][.//h2[normalize-space(.)="Close “family”?"]]';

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
    await page.find('//h2[normalize-space(.)="No windows open"]');
    await waitFor("both processes to end", () => !family.some(isRunning));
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
      '//dialog[@open]//label[.//span[normalize-space(.)="keeper"]]',
    );
    await app.capture("offered");
    await app.page.click(button("Reopen 1 window"));

    await app.page.find(row("keeper"));
    await waitFor("the program to run again", () => lines(starts).length === 2);
    const again = lines(starts)[1].split(" ");
    assert.equal(again[1], app.project);
    assert.ok(isRunning(Number(again[0])));
  }));
