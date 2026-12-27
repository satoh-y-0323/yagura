// What Linux and macOS have in common.

/** The command that runs npm with `args`. */
export function npm(args) {
  return ["npm", ...args];
}

/** Sends `signal` to `child`, started detached, and all it started; whether any of them is left. */
export function signalAll(child, signal) {
  try {
    if (child?.pid === undefined) return false;
    process.kill(-child.pid, signal);
    return true;
  } catch {
    return false;
  }
}

/** Those of `running`, given as `{ pid, parent, name }`, that `belongs` picks, and their children. */
export function withChildren(running, belongs) {
  const pids = new Set(running.filter(belongs).map(({ pid }) => pid));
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
