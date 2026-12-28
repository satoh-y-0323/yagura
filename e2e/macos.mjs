// What the E2E needs to know of macOS: how the application is started out of sight, operated from
// within and kept to one directory, and how its processes are found.
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";

import { Inspector } from "./inspector.mjs";
import { withChildren } from "./unix.mjs";
import { KEYS, waitFor } from "./webdriver.mjs";

export { npm, signalAll } from "./unix.mjs";

/** The executables beside each other in the build's directory, and their process names. */
export const GUI = "yagura-gui";
export const DAEMON = "yagura-daemon";
/** `macos.m`, built. */
const LIBRARY = "yagura-e2e.dylib";

/** The keys held for copy (`c`) and paste (`v`) in a window. */
export const CLIPBOARD_KEYS = [KEYS.meta];

/** The keys held for Tab to stop at every control: without Option it leaves the buttons out. */
export const TAB_KEYS = [KEYS.alt];

/** Where the tests keep their files: the user's own temporary directory is too long for a socket. */
export const TEMPORARY = "/private/tmp";

/** The commands that build what only the tests need, beside the application in `binDir`. */
export function builds(binDir) {
  const frameworks = ["Cocoa", "WebKit"].flatMap((name) => [
    "-framework",
    name,
  ]);
  return [
    [
      "clang",
      "-fobjc-arc",
      "-Wall",
      "-dynamiclib",
      ...frameworks,
      "-o",
      join(binDir, LIBRARY),
      join(import.meta.dirname, "macos.m"),
    ],
  ];
}

/** The command that runs `command`; it is the application that stays off the screen here. */
export function onOwnScreen(command) {
  return command;
}

export function hasScreen() {
  return true;
}

/**
 * The environment in which the application keeps to `home`, as `instance`, where it then puts its
 * logs, and how to tell that its daemon is there. It is built from nothing rather than from the
 * caller's: a variable that leads to the user's own yagura or CLIs cannot slip through.
 */
export function isolate(home, instance) {
  const directory = (name) => {
    const path = join(home, name);
    mkdirSync(path, { mode: 0o700, recursive: true });
    return path;
  };
  const runtime = directory("run");
  const support = directory("Library/Application Support");
  return {
    hasDaemon: () => existsSync(join(runtime, `yagura-${instance}.sock`)),
    logs: join(support, `yagura-${instance}`, "logs"),
    env: {
      YAGURA_INSTANCE: instance,
      HOME: home,
      // The system's frameworks ask the user's account for the home, not HOME.
      CFFIXED_USER_HOME: home,
      // Preferences go to that home only when the application writes them itself.
      CFPREFERENCES_AVOID_DAEMON: "1",
      XDG_CONFIG_HOME: directory("config"),
      XDG_DATA_HOME: directory("data"),
      XDG_STATE_HOME: directory("state"),
      XDG_CACHE_HOME: directory("cache"),
      XDG_RUNTIME_DIR: runtime,
      TMPDIR: directory("tmp"),
      PATH: "/usr/bin:/bin",
      SHELL: "/bin/sh",
      LANG: "en_US.UTF-8",
      // With a terminal's TERM the daemon takes this environment as it is; without one it reads
      // the login shell's.
      TERM: "xterm-256color",
    },
  };
}

/**
 * Starts the application in `binDir`, isolated as `isolate` answered, and connects to its page. It
 * always has a clipboard of its own. With `reducedMotion` the page is told that the system asks for
 * less motion.
 */
export async function open(binDir, { env }, { reducedMotion }) {
  const gui = spawn(join(binDir, GUI), {
    env: { ...env, DYLD_INSERT_LIBRARIES: join(binDir, LIBRARY) },
    // The last one is the way in: no other process can reach it.
    stdio: ["ignore", "inherit", "inherit", "pipe"],
  });
  const page = new Inspector(gui.stdio[3]);
  await waitFor("the web view", () => page.connect());
  if (reducedMotion) {
    await page.call("Page.overrideUserPreference", {
      name: "PrefersReducedMotion",
      value: "Reduce",
    });
  }
  return {
    send: (method, path, body) => page.send(method, path, body),
    /** Closes the application's window, as its close button does. */
    end: () => page.close(),
  };
}

/** The running processes, each as `{ pid, parent, name, startedWith }`. */
function snapshot(...which) {
  const fields = ["pid=", "ppid=", "stat=", "ucomm=", "command="];
  const { stdout } = spawnSync(
    "/bin/ps",
    ["-E", "-ww", ...which, ...fields.flatMap((field) => ["-o", field])],
    { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  return stdout
    .split("\n")
    .map((line) => /^\s*(\d+)\s+(\d+)\s+(\S+)\s+(\S+)\s+(.*)$/.exec(line))
    .filter((found) => found !== null && !found[3].startsWith("Z"))
    .map(([, pid, parent, , name, startedWith]) => ({
      pid: Number(pid),
      parent: Number(parent),
      name,
      startedWith,
    }));
}

/**
 * The running processes of `directory`, as `{ pid, name }`: those started with it as their home, and
 * the children of either.
 */
export function processesAtHome(directory) {
  return withChildren(
    snapshot("-ax").filter(({ pid }) => pid !== process.pid),
    ({ startedWith }) =>
      [`HOME=${directory}/`, `HOME=${directory} `].some((home) =>
        `${startedWith} `.includes(home),
      ),
  );
}

export function isRunning(pid) {
  return snapshot("-p", String(pid)).length > 0;
}
