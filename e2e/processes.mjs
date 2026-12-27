// Finds and ends processes by the home directory they were started with. The daemon and the window
// holders detach from whatever started them, so no parent or process group leads to them.
import { readFileSync, readdirSync } from "node:fs";

/** The processes whose HOME is `directory` or below it: `{ pid, name }`. */
export function processesAtHome(directory) {
  const found = [];
  for (const entry of readdirSync("/proc")) {
    if (!/^\d+$/.test(entry)) continue;
    try {
      const home = readFileSync(`/proc/${entry}/environ`, "utf8")
        .split("\0")
        .find((variable) => variable.startsWith("HOME="))
        ?.slice("HOME=".length);
      if (home === directory || home?.startsWith(`${directory}/`)) {
        const name = readFileSync(`/proc/${entry}/comm`, "utf8").trim();
        found.push({ pid: Number(entry), name });
      }
    } catch {
      // Gone meanwhile, or another user's.
    }
  }
  return found;
}

/** Kills those processes, or only the ones called `only`. */
export function killAtHome(directory, only) {
  for (const { pid, name } of processesAtHome(directory)) {
    if (only !== undefined && name !== only) continue;
    try {
      process.kill(pid, "SIGKILL");
    } catch {
      // Gone meanwhile.
    }
  }
}

export function isRunning(pid) {
  try {
    // A zombie has ended; only its parent has not collected it yet.
    return !/^State:\s+Z/m.test(readFileSync(`/proc/${pid}/status`, "utf8"));
  } catch {
    return false;
  }
}
