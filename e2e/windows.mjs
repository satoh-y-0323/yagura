// What the E2E needs to know of Windows: how the application is started on a screen of its own,
// reached through its web view and kept to one directory, and how its processes are found.
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { DevTools } from "./devtools.mjs";
import { KEYS, waitFor } from "./webdriver.mjs";
import {
  NULL,
  address,
  check,
  kernel32,
  ntdll,
  user32,
  wide,
} from "./win32.mjs";

/** The executables beside each other in the build's directory, and their process names. */
export const GUI = "yagura-gui.exe";
export const DAEMON = "yagura-daemon.exe";
/** The process name of the web view, which draws the GUI. */
export const WEB_VIEW = /^msedgewebview2\.exe$/;

/** The keys held for copy (`c`) and paste (`v`) in a window. */
export const CLIPBOARD_KEYS = [KEYS.control, KEYS.shift];

const SYSTEM = join(process.env.SystemRoot ?? "C:\\Windows", "System32");
const PIPES = "\\\\.\\pipe\\";

/** Where the tests keep their files. */
export const TEMPORARY = tmpdir();

/** The commands that build what only the tests need, beside the application in `binDir`. */
export function builds() {
  return [];
}

/** The command that runs npm with `args`; npm is a script here, which only a shell starts. */
export function npm(args) {
  return [join(SYSTEM, "cmd.exe"), "/d", "/c", "npm", ...args];
}

const screen = (kind) => [
  process.execPath,
  join(import.meta.dirname, "windows-screen.mjs"),
  kind,
];

/** The command that runs `command` on a screen no monitor shows. */
export function onOwnScreen(command) {
  return [...screen("desktop"), ...command];
}

/** Whether this process has a screen from `onOwnScreen`. */
export function hasScreen() {
  return Boolean(process.env.E2E_OWN_SCREEN);
}

/**
 * Ends `child`, started from `onOwnScreen`, and all it started but the daemon; whether any of them
 * was left. The signal 0 only asks.
 */
export function signalAll(child, signal) {
  if (child?.pid === undefined || child.exitCode !== null) return false;
  // Its job ends the others with it.
  return child.kill(signal);
}

/**
 * The environment in which the application keeps to `home`, as `instance`, where it then puts its
 * logs, and how to tell that its daemon is there. It is built from nothing rather than from the
 * caller's: a variable that leads to the user's own yagura or CLIs cannot slip through.
 */
export function isolate(home, instance) {
  // As in a real profile. Without Local in it, WebView2 does not open its DevTools port.
  const local = join(home, "AppData", "Local");
  const roaming = join(home, "AppData", "Roaming");
  const temporary = join(local, "Temp");
  mkdirSync(temporary, { recursive: true });
  mkdirSync(roaming);
  const data = join(local, `io.github.satoh-y-0323.yagura-${instance}`);
  const system = Object.fromEntries(
    [
      "SystemRoot",
      "SystemDrive",
      "windir",
      "COMSPEC",
      "PATHEXT",
      "ProgramData",
      "ProgramFiles",
      "ProgramFiles(x86)",
      "NUMBER_OF_PROCESSORS",
      "PROCESSOR_ARCHITECTURE",
      "OS",
      "USERNAME",
    ].map((name) => [name, process.env[name]]),
  );
  return {
    // Looking for the pipe by its path would take one of the daemon's connections.
    hasDaemon: () =>
      readdirSync(PIPES).some((name) => name.startsWith(`yagura-${instance}-`)),
    logs: join(data, "logs"),
    portFile: join(data, "EBWebView", "DevToolsActivePort"),
    env: {
      ...system,
      YAGURA_INSTANCE: instance,
      USERPROFILE: home,
      LOCALAPPDATA: local,
      APPDATA: roaming,
      TEMP: temporary,
      TMP: temporary,
      PATH: SYSTEM,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=0",
    },
  };
}

const WM_CLOSE = 0x10;

/** The application's window, on the screen of this process, that belongs to the process `pid`. */
function mainWindow(pid) {
  const owner = Buffer.alloc(4);
  let window = NULL;
  do {
    window = check(
      `FindWindowEx for process ${pid}`,
      user32.FindWindowExW(NULL, window, address(wide("Tauri Window")), NULL),
    );
    user32.GetWindowThreadProcessId(window, address(owner));
  } while (owner.readUInt32LE() !== pid);
  return window;
}

/**
 * Starts the application in `binDir`, isolated as `isolate` answered, and connects to its page.
 * With `ownClipboard` it has one apart from the user's, and cannot be closed but only killed. With
 * `reducedMotion` the page is told that the system asks for less motion, else that it does not,
 * whatever this computer is set to.
 */
export async function open(
  binDir,
  { env, portFile },
  { ownClipboard, reducedMotion },
) {
  // The last start's port, if there was one.
  rmSync(portFile, { force: true });
  const [command, ...args] = [
    ...(ownClipboard ? screen("station") : []),
    join(binDir, GUI),
  ];
  const gui = spawn(command, args, {
    env,
    stdio: ["ignore", "inherit", "inherit"],
  });
  const page = await waitFor("the web view", () =>
    DevTools.connect(readFileSync(portFile, "utf8").split("\n")[0]),
  );
  const value = reducedMotion ? "reduce" : "no-preference";
  await page.call("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-motion", value }],
  });
  return {
    send: (method, path, body) => page.send(method, path, body),
    /** Sends a command of the DevTools protocol, for what only `screens-take.mjs` asks. */
    call: (method, params) => page.call(method, params),
    /** Closes the application's window, as its close button does. */
    end() {
      page.close();
      const close = user32.PostMessageW(mainWindow(gui.pid), WM_CLOSE, 0n, 0n);
      check("PostMessage", close);
    },
  };
}

const SNAPSHOT_PROCESSES = 0x2;
const QUERY = 0x1000;
const QUERY_READ_AND_WAIT = 0x100410;
const STILL_RUNNING = 0x102;

/** All processes of the system, as the snapshot has them. */
function snapshot() {
  const processes = [];
  const handle = kernel32.CreateToolhelp32Snapshot(SNAPSHOT_PROCESSES, 0);
  const entry = Buffer.alloc(568);
  entry.writeUInt32LE(entry.length, 0);
  let more = kernel32.Process32FirstW(handle, address(entry));
  while (more) {
    processes.push({
      pid: entry.readUInt32LE(8),
      parent: entry.readUInt32LE(32),
      name: entry.toString("utf16le", 44).split("\0", 1)[0],
    });
    more = kernel32.Process32NextW(handle, address(entry));
  }
  kernel32.CloseHandle(handle);
  return processes;
}

function readMemory(handle, from, length) {
  const into = Buffer.alloc(length);
  return kernel32.ReadProcessMemory(
    handle,
    from,
    address(into),
    BigInt(length),
    NULL,
  )
    ? into
    : undefined;
}

/** The command line and the environment a process was started with, as one text. */
function startedWith(handle) {
  const basic = Buffer.alloc(48);
  if (
    ntdll.NtQueryInformationProcess(handle, 0, address(basic), 48, NULL) !== 0
  ) {
    return "";
  }
  const peb = basic.readBigUInt64LE(8);
  const at = readMemory(handle, peb + 0x20n, 8)?.readBigUInt64LE();
  const parameters = at && readMemory(handle, at, 0x3f8);
  if (!parameters) return "";
  const command = readMemory(
    handle,
    parameters.readBigUInt64LE(0x78),
    parameters.readUInt16LE(0x70),
  );
  const environment = readMemory(
    handle,
    parameters.readBigUInt64LE(0x80),
    Number(parameters.readBigUInt64LE(0x3f0)),
  );
  return [command, environment]
    .map((text) => text?.toString("utf16le") ?? "")
    .join("\0");
}

/** Adds to an entry of the snapshot when it started and with what, `undefined` if it has ended. */
function opened(entry) {
  // It opens the user's own processes only, which all of the application's are.
  const handle = kernel32.OpenProcess(QUERY_READ_AND_WAIT, 0, entry.pid);
  if (handle === NULL) return undefined;
  try {
    if (kernel32.WaitForSingleObject(handle, 0) !== STILL_RUNNING) {
      return undefined;
    }
    const times = Buffer.alloc(32);
    const parts = [0, 8, 16, 24].map((start) => address(times) + BigInt(start));
    if (!kernel32.GetProcessTimes(handle, ...parts)) return undefined;
    return {
      ...entry,
      created: times.readBigUInt64LE(0),
      startedWith: startedWith(handle).toLowerCase(),
    };
  } finally {
    kernel32.CloseHandle(handle);
  }
}

/**
 * The running processes of `directory`, as `{ pid, name }`: those started with it in their
 * environment or command line, and the children of either. The environment alone misses what a
 * window runs, which gets the user's own.
 */
export function processesAtHome(directory) {
  const running = snapshot()
    .filter(({ pid }) => pid !== process.pid)
    .map(opened)
    .filter((found) => found !== undefined);
  const within = `${directory}\\`.toLowerCase();
  const found = new Map(
    running
      .filter(({ startedWith }) => startedWith.includes(within))
      .map((entry) => [entry.pid, entry]),
  );
  let before;
  do {
    before = found.size;
    for (const entry of running) {
      // Windows gives an ended parent's id to others, which then started after the child.
      const parent = found.get(entry.parent);
      if (parent !== undefined && parent.created <= entry.created) {
        found.set(entry.pid, entry);
      }
    }
  } while (found.size > before);
  return [...found.values()].map(({ pid, name }) => ({ pid, name }));
}

/** The CPU time the process has used, in ms, and the memory that is its alone, in bytes. */
export function usageOf(pid) {
  const handle = kernel32.OpenProcess(QUERY, 0, pid);
  if (handle === NULL) return undefined;
  try {
    const times = Buffer.alloc(32);
    const parts = [0, 8, 16, 24].map((start) => address(times) + BigInt(start));
    check("GetProcessTimes", kernel32.GetProcessTimes(handle, ...parts));
    const memory = Buffer.alloc(80);
    memory.writeUInt32LE(memory.length, 0);
    const asked = [handle, address(memory), memory.length];
    check("GetProcessMemoryInfo", kernel32.K32GetProcessMemoryInfo(...asked));
    const used = times.readBigUInt64LE(16) + times.readBigUInt64LE(24);
    return {
      cpu: Number(used) / 10_000,
      memory: Number(memory.readBigUInt64LE(72)),
    };
  } finally {
    kernel32.CloseHandle(handle);
  }
}

export function isRunning(pid) {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
}
