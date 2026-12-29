// listener.mjs <bridge> <calls> <heard>: an agent CLI that uses yagura's tools as `caller.mjs` does
// with <bridge> and <calls>, and, once the file <heard> exists, takes what yagura has for it through
// the hook command of a turn's start, adding what each run prints to <heard> as lines.
import { spawn, spawnSync } from "node:child_process";
import { appendFileSync, existsSync } from "node:fs";
import { join } from "node:path";

const [bridge, calls, heard] = process.argv.slice(2);
const caller = join(import.meta.dirname, "caller.mjs");
spawn(process.execPath, [caller, bridge, calls], { stdio: "inherit" });
setInterval(() => {
  if (!existsSync(heard)) return;
  const { status, error, stdout, stderr } = spawnSync(
    "yagura-daemon",
    ["--deliver-take"],
    { input: "", encoding: "utf8" },
  );
  if (stdout) appendFileSync(heard, `${stdout}\n`);
  // Shown for the screenshot of a test that waits in vain for what yagura says.
  if (status !== 0) console.log(String(error ?? stderr));
}, 100);
