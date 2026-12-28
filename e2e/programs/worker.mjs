// worker.mjs <bridge> <directory>: an agent CLI at work on a task of a plan. It is `hooked.mjs` and
// `caller.mjs` in one window: they take their lines from the files <window>-orders and <window>-calls
// in <directory>, where <window> is the id yagura gave the window.
import { spawn } from "node:child_process";
import { join } from "node:path";

const [bridge, directory] = process.argv.slice(2);
const mine = join(directory, process.env.YAGURA_WINDOW_ID);
for (const [program, ...args] of [
  ["hooked.mjs", `${mine}-orders`],
  ["caller.mjs", bridge, `${mine}-calls`],
]) {
  const file = join(import.meta.dirname, program);
  spawn(process.execPath, [file, ...args], { stdio: "inherit" });
}
