// Finds and ends the processes of one test directory. The daemon and the window holders detach from
// whatever started them, so no parent or process group leads to them.
import { readFileSync, readdirSync, readlinkSync } from "node:fs";

import { waitFor } from "./webdriver.mjs";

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
  const pids = new Set(
    running.filter(({ pid }) => uses(pid, directory)).map(({ pid }) => pid),
  );
  let before;
  do {
    before = pids.size;
    for (const { pid, parent } of running) {
      if (pids.has(parent)) pids.add(pid);
    }
  } while (pids.size > before);
  return running
    .filter(({ pid }) => pids.has(pid))
    .map(({ pid, name }) => ({ pid, name }));
}

/** Kills those processes, or only the ones called `only`, and waits until none is left. */
export async function endAtHome(directory, only) {
  await waitFor(`the processes of ${directory} to end`, () => {
    const left = processesAtHome(directory).filter(
      ({ name }) => only === undefined || name === only,
    );
    // Again on each look: one of them may have started another since the last.
    for (const { pid } of left) read(() => process.kill(pid, "SIGKILL"));
    return left.length === 0;
  });
}

export function isRunning(pid) {
  return status(pid) !== undefined;
}
