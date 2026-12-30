// One isolated yagura: the built GUI and the daemon it starts, with every place they write to
// inside a directory of the test's own.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { extname, join } from "node:path";

import { platform } from "./platform.mjs";
import { endAtHome } from "./processes.mjs";
import { KEYS, Session, button, part, waitFor } from "./webdriver.mjs";

const { E2E_BIN_DIR, E2E_RUN_DIR, E2E_RESULTS_DIR } = process.env;
const DIALOG = part("dialog");
const SIDEBAR = part("complementary");
/** What a build leaves beside the programs that none of them reads. */
const BUILD_ONLY = [".d", ".pdb", ".rlib"];

/** Copies the programs of the build in `from`, but not the one called `except`, to `to`. */
export function copyPrograms(from, to, except) {
  mkdirSync(to, { recursive: true });
  for (const entry of readdirSync(from, { withFileTypes: true })) {
    const { name } = entry;
    if (!entry.isFile() || name === except) continue;
    if (BUILD_ONLY.includes(extname(name))) continue;
    copyFileSync(join(from, name), join(to, name));
  }
}

export class App {
  constructor(name, options = {}) {
    this.name = name;
    this.options = options;
    this.home = mkdtempSync(join(E2E_RUN_DIR, "t-"));
    this.project = join(this.home, "project");
    mkdirSync(this.project);
    // An instance of its own as well as a home of its own, so not even a name is shared.
    const instance = `tmp-e2e-${randomBytes(4).toString("hex")}`;
    this.isolated = platform.isolate(this.home, instance);
    this.binDir = options.binDir ?? E2E_BIN_DIR;
    if (options.ownPrograms) {
      this.binDir = join(this.home, "bin");
      copyPrograms(E2E_BIN_DIR, this.binDir, platform.DAEMON);
    }
  }

  /** Puts `program` of the build where this test's copy of the application looks for its daemon. */
  installDaemon(program = platform.DAEMON) {
    copyFileSync(
      join(E2E_BIN_DIR, program),
      join(this.binDir, platform.DAEMON),
    );
  }

  /** Starts the GUI, which starts the daemon unless one of this home is running. */
  async start() {
    this.page = new Session(
      await platform.open(this.binDir, this.isolated, this.options),
    );
    await this.page.find(part("navigation"));
  }

  /** Waits until the GUI is talking to a daemon, and that one is this test's own. */
  async connected() {
    await waitFor("the daemon of this test", this.isolated.hasDaemon);
  }

  /**
   * What each process that draws the GUI, and each behind it, has used since it started, as the
   * platform's `usageOf` answers, by its id.
   */
  async usage() {
    const running = platform.processesAtHome(this.home);
    running.push(...((await this.page.connection.webViews?.()) ?? []));
    const used = (processes) =>
      new Map(
        processes
          .map(({ pid }) => [pid, platform.usageOf(pid)])
          .filter(([, usage]) => usage !== undefined),
      );
    const isWebView = ({ name }) => platform.WEB_VIEW.test(name);
    const isGui = (each) => each.name === platform.GUI || isWebView(each);
    assert.ok(running.some(isWebView), "no process of the web view was found");
    return {
      gui: used(running.filter(isGui)),
      daemon: used(
        running.filter((each) => !isGui(each) && /^yagura-/.test(each.name)),
      ),
    };
  }

  /** Quits the GUI and leaves the daemon, as closing the application does. */
  async quitGui() {
    await this.page.end();
    this.page = undefined;
    await waitFor(
      "the GUI to end",
      () =>
        !platform
          .processesAtHome(this.home)
          .some(({ name }) => name === platform.GUI),
    );
  }

  /** Ends everything at once and unasked, as the machine going down does. */
  async loseEverything() {
    await this.quitGui();
    // The daemon first, so it cannot take note of its windows ending.
    await endAtHome(this.home, platform.DAEMON);
    await endAtHome(this.home);
  }

  /** The command that runs `file` of the test programs in a window. */
  program(file, ...args) {
    return [
      process.execPath,
      join(import.meta.dirname, "programs", file),
      ...args,
    ];
  }

  /**
   * The command that makes the plan `plan` and opens the window `window` of `vendor`, as an agent does.
   * That window asks `question`, if there is one, as the vendor's CLI would. With `plans` the agent makes
   * that many, and calls the user in the chat.
   */
  agent({ plan, window, vendor, question, plans }) {
    const bridge = join(E2E_BIN_DIR, "yagura-mcp");
    const asked = [question, plans].filter((asks) => asks !== undefined);
    return this.program("agent.mjs", bridge, plan, window, vendor, ...asked);
  }

  /** The command that posts each line added to the file `posts` to its window's chat room. */
  poster(posts) {
    return this.program("poster.mjs", join(E2E_BIN_DIR, "yagura-mcp"), posts);
  }

  /** The command that uses the tools each line added to the file `calls` names, as an agent does. */
  caller(calls) {
    return this.program("caller.mjs", join(E2E_BIN_DIR, "yagura-mcp"), calls);
  }

  /**
   * Has the application offer only the profiles `Shell` and `Worker`. A task with the profile
   * `worker` opens a window that does what is added to its files in the directory this returns, as
   * `worker.mjs` says. For `beforeStart`: the daemon looks for its profiles as it starts.
   */
  offerWorker() {
    const orders = join(this.home, "work");
    mkdirSync(orders);
    const command = this.program(
      "worker.mjs",
      join(E2E_BIN_DIR, "yagura-mcp"),
      orders,
    );
    this.offer({
      worker: [
        'display_name = "Worker"',
        'detection = "claude-code"',
        "[command]",
        `default = ${JSON.stringify(command)}`,
      ],
    });
    return orders;
  }

  /**
   * Has the application offer only the profile `Shell` and `others`, the lines of each profile's file
   * by its id. For `beforeStart`: the daemon looks for its profiles as it starts.
   */
  offer(others) {
    const profiles = join(this.home, "profiles");
    mkdirSync(profiles);
    const all = { shell: ['display_name = "Shell"'], ...others };
    for (const [id, lines] of Object.entries(all))
      writeFileSync(
        join(profiles, `${id}.toml`),
        `${["schema = 1", ...lines].join("\n")}\n`,
      );
    this.isolated.env.YAGURA_PROFILES_DIR = profiles;
  }

  /** Chooses the application's theme in Settings and goes back to the windows. */
  async chooseTheme(theme) {
    const { page } = this;
    const settings = part("region", "Settings");
    await page.click(button(/^Settings/, SIDEBAR));
    await page.click(button("Appearance", settings));
    await page.click(
      part("radio", theme, part("radiogroup", "App theme", settings)),
    );
    await waitFor(
      `a screen in the ${theme} theme`,
      async () => (await page.look()).brightness > 0.5 === (theme === "Light"),
    );
    await page.click(button("Close", settings));
    await page.waitGone(settings);
  }

  /**
   * Opens a window from the New window form with a custom command. With `detection` its state is told
   * as that definition says.
   */
  async openWindow({ command, folder, name, detection }) {
    const { page } = this;
    await page.click(button("New window", SIDEBAR));
    // The profiles come from the daemon; the form picks one when they arrive.
    await page.find(part("radio", "Shell", DIALOG));
    await page.click(part("radio", "Custom command", DIALOG));
    await page.fill(
      part("textbox", /^Command/, DIALOG),
      command.join(KEYS.enter),
    );
    await page.fill(part("textbox", "Folder", DIALOG), folder);
    await this.unfoldOptions();
    await page.fill(part("textbox", /^Name/, DIALOG), name);
    if (detection !== undefined) await this.chooseDetection(detection);
    await page.click(button("Open", DIALOG));
    await page.waitGone(DIALOG);
    await page.find(row(name));
  }

  /** Clicks More options in the New window form unless it is open: no driver gives it a role alike. */
  async unfoldOptions() {
    const { page } = this;
    const heading = await page.run(
      `const details = arguments[0].querySelector("details");
       if (details.open) return null;
       const heading = details.querySelector("summary");
       heading.scrollIntoView({ block: "nearest" });
       return heading;`,
      await page.find(DIALOG),
    );
    if (heading === null) return;
    const { left, top, right, bottom } = await page.boxOf(heading);
    await page.clickAt((left + right) / 2, (top + bottom) / 2);
    await page.find(part("textbox", /^Name/, DIALOG));
  }

  /** Chooses the detection definition in the New window form, whose list no driver opens alike. */
  async chooseDetection(name) {
    await waitFor(`the definition ${name}`, async () =>
      this.page.run(
        `const [dialog, name] = arguments;
         const select = dialog.querySelector("details select");
         select.closest("details").open = true;
         if (![...select.options].some(({ value }) => value === name)) {
           select.dispatchEvent(new FocusEvent("focus"));
           return false;
         }
         select.value = name;
         select.dispatchEvent(new Event("change", { bubbles: true }));
         return true;`,
        await this.page.find(DIALOG),
        name,
      ),
    );
  }

  /**
   * What the page is told about the window called `name`: when its state began and what its program
   * said about it. Nothing on the screen shows these yet, so this asks as the page itself does.
   */
  async told(name) {
    const windows = await this.page.run(
      `return globalThis.__TAURI_INTERNALS__.invoke("list_windows");`,
    );
    const found = windows.find((window) => window.name === name);
    const { status, status_at_ms: since, status_detail: detail } = found;
    const { kind, text, at_ms: asked } = detail;
    return { status, since, kind, text, asked };
  }

  /** A spot in the first line of the terminal of the window called `name`. */
  async firstLine(name) {
    // The terminal is a drawing, which has no role; its window has.
    const terminal = await this.page.run(
      `return arguments[0].querySelector("canvas");`,
      await this.page.find(frame(name)),
    );
    const { left, top } = await this.page.boxOf(terminal);
    return { x: left + 30, y: top + 10 };
  }

  /** Clicks in the first line of the terminal of the window called `name`, `count` times. */
  async clickTerminal(name, count = 1) {
    const { x, y } = await this.firstLine(name);
    await this.page.clickAt(x, y, count);
  }

  /** The pixels of a piece of that line, which are others while its text is selected. */
  async pictureOfFirstLine(name) {
    const spot = await this.firstLine(name);
    return this.page.picture({ ...spot, width: 40, height: 4 });
  }

  /** Waits until the screen shows a bar of the colour `rgb`, as the test programs paint one. */
  async painted(rgb) {
    await waitFor(
      `the colour ${rgb} on screen`,
      async () => (await this.page.look(rgb)).pixels > 500,
    );
  }

  /**
   * Saves what the screen shows as evidence. What a window's program prints arrives on its own time:
   * wait for it with `painted` first.
   */
  async capture(step) {
    writeFileSync(
      join(E2E_RESULTS_DIR, `${this.name}-${step}.png`),
      await this.page.screenshot(),
    );
  }

  async dispose() {
    try {
      if (this.page !== undefined) await this.capture("end").catch(() => {});
      const { logs } = this.isolated;
      if (existsSync(logs)) {
        cpSync(logs, join(E2E_RESULTS_DIR, `${this.name}-logs`), {
          recursive: true,
        });
      }
    } finally {
      await endAtHome(this.home);
      // Kept until the last test, the homes of all of them could fill a small temporary directory.
      // What the system still holds on to goes with the directory of the run.
      try {
        rmSync(this.home, { recursive: true, force: true, maxRetries: 5 });
      } catch (error) {
        console.error(`e2e: ${this.home} stays until the end: ${error}`);
      }
    }
  }
}

/** The sidebar row of the window called `name`; its name goes on with the window's status. */
export function row(name) {
  return button(new RegExp(`^${RegExp.escape(name)}, `), SIDEBAR);
}

/** The frame of the window called `name`. */
export function frame(name) {
  return part("article", name);
}

/**
 * Runs `body` with an App of its own, and ends everything it started however that goes. A test that
 * copies takes `{ ownClipboard: true }`, or it could write to the clipboard of the user; such an App
 * cannot quit. With `{ reducedMotion: true }` the system asks for less motion. With
 * `{ ownPrograms: true }` it runs a copy of the application that has no daemon until `installDaemon`.
 * `beforeStart` gets the App before the application starts.
 */
export async function withApp(name, body, options) {
  assert.ok(
    E2E_BIN_DIR && E2E_RUN_DIR && E2E_RESULTS_DIR && platform?.hasScreen(),
    "start with e2e/run.mjs",
  );
  const app = new App(name, options);
  try {
    options?.beforeStart?.(app);
    await app.start();
    await body(app);
  } finally {
    await app.dispose();
  }
}
