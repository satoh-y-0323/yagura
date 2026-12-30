// What the E2E needs to know of Linux: how the application is started on a screen of its own, reached
// by a WebDriver and kept to one directory, and how its processes are found.
import { spawn } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { withChildren } from "./unix.mjs";
import { KEYS, request, waitFor } from "./webdriver.mjs";

export { npm, signalAll } from "./unix.mjs";

/** The executables beside each other in the build's directory, and their process names. */
export const GUI = "yagura-gui";
export const DAEMON = "yagura-daemon";
/** The process names of the web view, which draws the GUI, as far as the system keeps them. */
export const WEB_VIEW = /^WebKit(Web|Network|GPU)Pr/;

/** The keys held for copy (`c`) and paste (`v`) in a window. */
export const CLIPBOARD_KEYS = [KEYS.control, KEYS.shift];

/** Where the tests keep their files. */
export const TEMPORARY = tmpdir();

/** The commands that build what only the tests need, beside the application in `binDir`. */
export function builds() {
  return [];
}

/** The command that runs `command` on a virtual screen. */
export function onOwnScreen(command) {
  // Without -noreset the screen resets whenever its last client leaves, which the next start of
  // the application can run into.
  const screen = "--server-args=-screen 0 1280x1024x24 -noreset";
  return ["xvfb-run", "-a", screen, ...command];
}

/** Whether this process has a screen from `onOwnScreen`. */
export function hasScreen() {
  return Boolean(process.env.DISPLAY);
}

/**
 * The environment in which the application keeps to `home`, as `instance`, where it then puts its
 * logs, and how to tell that its daemon is there. It is built from nothing rather than from the
 * caller's: a variable that leads to the user's own yagura, session bus or CLIs cannot slip through.
 */
export function isolate(home, instance) {
  const directory = (name) => {
    const path = join(home, name);
    mkdirSync(path, { mode: 0o700 });
    return path;
  };
  const runtime = directory("run");
  const state = directory("state");
  return {
    hasDaemon: () => existsSync(join(runtime, `yagura-${instance}.sock`)),
    logs: join(state, `yagura-${instance}`, "logs"),
    env: {
      YAGURA_INSTANCE: instance,
      HOME: home,
      XDG_CONFIG_HOME: directory("config"),
      XDG_DATA_HOME: directory("data"),
      XDG_STATE_HOME: state,
      XDG_CACHE_HOME: directory("cache"),
      XDG_RUNTIME_DIR: runtime,
      TMPDIR: directory("tmp"),
      DBUS_SESSION_BUS_ADDRESS: `unix:path=${join(runtime, "no-bus")}`,
      PATH: "/usr/bin:/bin",
      SHELL: "/bin/sh",
      LANG: "C.UTF-8",
      // With a terminal's TERM the daemon takes this environment as it is; without one it reads
      // the login shell's.
      TERM: "xterm-256color",
      DISPLAY: process.env.DISPLAY,
      XAUTHORITY: process.env.XAUTHORITY,
      GDK_BACKEND: "x11",
      NO_AT_BRIDGE: "1",
      TAURI_WEBVIEW_AUTOMATION: "true",
    },
  };
}

async function freePort() {
  const server = createServer();
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  await new Promise((resolve) => server.close(resolve));
  return port;
}

/**
 * Starts the application in `binDir`, isolated as `isolate` answered, and connects to its page. The
 * screen from `onOwnScreen` has a clipboard of its own. With `reducedMotion` the desktop asks for no
 * animations.
 */
export async function open(binDir, { env }, { reducedMotion }) {
  if (reducedMotion) {
    const settings = join(env.XDG_CONFIG_HOME, "gtk-3.0");
    mkdirSync(settings, { recursive: true });
    writeFileSync(
      join(settings, "settings.ini"),
      "[Settings]\ngtk-enable-animations=0\n",
    );
  }
  const port = await freePort();
  const base = `http://127.0.0.1:${port}`;
  // The application it starts inherits its environment.
  const driver = spawn(
    "WebKitWebDriver",
    ["--host=127.0.0.1", `--port=${port}`],
    { env, stdio: ["ignore", "inherit", "inherit"] },
  );
  await waitFor(
    "the WebDriver server",
    async () => (await request(base, "GET", "/status")).ready,
  );
  const { sessionId } = await request(base, "POST", "/session", {
    capabilities: {
      alwaysMatch: {
        "webkitgtk:browserOptions": { binary: join(binDir, GUI), args: [] },
      },
    },
  });
  const session = `/session/${sessionId}`;
  return {
    send: (method, path, body) =>
      request(base, method, `${session}${path}`, body),
    /** Closes the application. */
    async end() {
      await request(base, "DELETE", session);
      driver.kill();
    },
  };
}

function read(probe) {
  try {
    return probe();
  } catch {
    // The process is gone meanwhile, or another user's.
    return undefined;
  }
}

function status(pid) {
  const text = read(() => readFileSync(`/proc/${pid}/status`, "utf8"));
  // A zombie has ended; only its parent has not collected it yet.
  if (text === undefined || /^State:\s+Z/m.test(text)) return undefined;
  return {
    pid,
    name: /^Name:\s+(.*)$/m.exec(text)[1],
    parent: Number(/^PPid:\s+(\d+)$/m.exec(text)[1]),
  };
}

function uses(pid, directory) {
  const within = (path) =>
    path === directory || path?.startsWith(`${directory}/`);
  const home = read(() => readFileSync(`/proc/${pid}/environ`, "utf8"))
    ?.split("\0")
    .find((variable) => variable.startsWith("HOME="))
    ?.slice("HOME=".length);
  if (within(home)) return true;
  const open = read(() => readdirSync(`/proc/${pid}/fd`)) ?? [];
  return open.some((fd) =>
    within(read(() => readlinkSync(`/proc/${pid}/fd/${fd}`))),
  );
}

/**
 * The running processes of `directory`, as `{ pid, name }`: those whose HOME is in it, those that
 * hold a file in it open, and the children of either. HOME alone misses a window's watcher, which
 * the holder starts with an empty environment and which outlives the holder to end the window.
 */
export function processesAtHome(directory) {
  const running = readdirSync("/proc")
    .filter((entry) => /^\d+$/.test(entry) && Number(entry) !== process.pid)
    .map((entry) => status(Number(entry)))
    .filter((found) => found !== undefined);
  return withChildren(running, ({ pid }) => uses(pid, directory));
}

/** The CPU time the process has used, in ms, and the memory that is its alone, in bytes. */
export function usageOf(pid) {
  const stat = read(() => readFileSync(`/proc/${pid}/stat`, "utf8"));
  const memory = read(() => readFileSync(`/proc/${pid}/smaps_rollup`, "utf8"));
  if (!stat || !memory) {
    if (isRunning(pid)) throw new Error(`cannot read what ${pid} uses`);
    return undefined;
  }
  // The name before it may hold anything, a parenthesis too.
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
  const ticks = Number(fields[11]) + Number(fields[12]);
  const own = memory.matchAll(/^Private_(?:Clean|Dirty):\s+(\d+) kB$/gm);
  return {
    // Linux tells a program 100 ticks a second, whatever the kernel counts in.
    cpu: ticks * 10,
    memory: [...own].reduce((sum, [, size]) => sum + Number(size) * 1024, 0),
  };
}

export function isRunning(pid) {
  return status(pid) !== undefined;
}
