// One isolated yagura: the built GUI and the daemon it starts, with every place they write to
// inside a directory of the test's own.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";

import { killAtHome, processesAtHome } from "./processes.mjs";
import { KEYS, Session, button, waitFor } from "./webdriver.mjs";

const { E2E_BIN_DIR, E2E_RUN_DIR, E2E_RESULTS_DIR, DISPLAY, XAUTHORITY } =
  process.env;

async function freePort() {
  const server = createServer();
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  await new Promise((resolve) => server.close(resolve));
  return port;
}

export class App {
  constructor(name) {
    this.name = name;
    this.home = mkdtempSync(join(E2E_RUN_DIR, "t-"));
    const directory = (path) => {
      const full = join(this.home, path);
      mkdirSync(full, { recursive: true, mode: 0o700 });
      return full;
    };
    this.data = directory("data");
    this.state = directory("state");
    this.runtime = directory("run");
    this.project = directory("project");
    // Built from nothing rather than from the caller's environment: a variable that leads to the
    // user's own yagura, session bus or CLIs cannot slip through.
    this.env = {
      HOME: this.home,
      XDG_CONFIG_HOME: directory("config"),
      XDG_DATA_HOME: this.data,
      XDG_STATE_HOME: this.state,
      XDG_CACHE_HOME: directory("cache"),
      XDG_RUNTIME_DIR: this.runtime,
      TMPDIR: directory("tmp"),
      DBUS_SESSION_BUS_ADDRESS: `unix:path=${join(this.runtime, "no-bus")}`,
      PATH: "/usr/bin:/bin",
      SHELL: "/bin/sh",
      LANG: "C.UTF-8",
      // With a terminal's TERM the daemon takes this environment as it is; without one it reads
      // the login shell's.
      TERM: "xterm-256color",
      DISPLAY,
      XAUTHORITY,
      GDK_BACKEND: "x11",
      NO_AT_BRIDGE: "1",
      TAURI_WEBVIEW_AUTOMATION: "true",
    };
  }

  /** Starts the GUI, which starts the daemon unless one of this home is running. */
  async start() {
    const port = await freePort();
    const base = `http://127.0.0.1:${port}`;
    this.driver = spawn(
      "WebKitWebDriver",
      ["--host=127.0.0.1", `--port=${port}`],
      {
        env: this.env,
        stdio: ["ignore", "inherit", "inherit"],
      },
    );
    await waitFor("WebKitWebDriver", () => Session.isReady(base));
    this.page = await Session.start(base, join(E2E_BIN_DIR, "yagura-gui"));
    await this.page.find('//nav[contains(@class, "app-rail")]');
  }

  /** Waits until the GUI is talking to a daemon, and that one is this test's own. */
  async connected() {
    await waitFor("the daemon of this test", () =>
      existsSync(join(this.runtime, "yagura.sock")),
    );
  }

  /** Quits the GUI and leaves the daemon, as closing the application does. */
  async quitGui() {
    await this.page.end();
    this.page = undefined;
    await waitFor(
      "the GUI to end",
      () =>
        !processesAtHome(this.home).some(({ name }) => name === "yagura-gui"),
    );
    this.driver.kill();
    this.driver = undefined;
  }

  /** Ends everything at once and unasked, as the machine going down does. */
  async loseEverything() {
    await this.quitGui();
    // The daemon first, so it cannot take note of its windows ending.
    killAtHome(this.home, "yagura-daemon");
    killAtHome(this.home);
    await waitFor(
      "every process to end",
      () => processesAtHome(this.home).length === 0,
    );
  }

  /** Writes a shell script a window can run, and returns its path. */
  script(name, body) {
    const path = join(this.home, name);
    writeFileSync(path, body);
    return path;
  }

  /** Opens a window from the New window form with a custom command. */
  async openWindow({ command, folder, name }) {
    const { page } = this;
    await page.click(button("New window", "//aside"));
    const dialog = "//dialog[@open]";
    // The profiles come from the daemon; the form picks one when they arrive.
    await page.find(`${dialog}//label[.//span[normalize-space(.)="Shell"]]`);
    await page.click(
      `${dialog}//label[.//span[normalize-space(.)="Custom command"]]`,
    );
    await page.fill(`${dialog}//textarea`, command.join(KEYS.enter));
    await page.fill(field("Folder"), folder);
    await page.fill(field("Name"), name);
    await page.click(button("Open", dialog));
    await page.waitGone(dialog);
    await page.find(row(name));
  }

  /** Saves what the screen shows as evidence. */
  async capture(step) {
    writeFileSync(
      join(E2E_RESULTS_DIR, `${this.name}-${step}.png`),
      await this.page.screenshot(),
    );
  }

  async dispose() {
    try {
      if (this.page !== undefined) await this.capture("end").catch(() => {});
      const logs = join(this.state, "yagura", "logs");
      if (existsSync(logs)) {
        cpSync(logs, join(E2E_RESULTS_DIR, `${this.name}-logs`), {
          recursive: true,
        });
      }
    } finally {
      this.driver?.kill();
      killAtHome(this.home);
    }
    await waitFor(
      "every process to end",
      () => processesAtHome(this.home).length === 0,
    );
  }
}

/** The input of the open dialog labelled `label`. */
export function field(label) {
  return `//dialog[@open]//input[@id=//label[starts-with(normalize-space(.), "${label}")]/@for]`;
}

/** The sidebar row of the window called `name`. */
export function row(name) {
  return `//aside//button[@data-window-id][.//span[contains(@class, "navigator-row__name") and normalize-space(.)="${name}"]]`;
}

/** The frame of the window whose header says `name`. */
export function frame(name) {
  return `//article[.//h2[normalize-space(.)="${name}"]]`;
}

/** Runs `body` with an App of its own, and ends everything it started however that goes. */
export async function withApp(name, body) {
  assert.ok(
    E2E_BIN_DIR && E2E_RUN_DIR && E2E_RESULTS_DIR && DISPLAY,
    "start with e2e/run.mjs",
  );
  const app = new App(name);
  try {
    await app.start();
    await body(app);
  } finally {
    await app.dispose();
  }
}
