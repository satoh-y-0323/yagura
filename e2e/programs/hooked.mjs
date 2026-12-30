// hooked.mjs <orders> [profile]: what an agent CLI does with its hooks. Each line added to the file
// <orders> is an array of a text, an event and that event's input: it clears the screen, shows the
// text, and runs the hook of the profile (Claude Code's, unless one is given) for the event with the
// input, as that CLI would. A line with the text alone runs no hook.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";

const [orders, profile = "claude-code"] = process.argv.slice(2);
let done = 0;
setInterval(() => {
  if (!existsSync(orders)) return;
  const lines = readFileSync(orders, "utf8").split("\n").slice(0, -1);
  for (const line of lines.slice(done)) {
    done += 1;
    const [text, event, input] = JSON.parse(line);
    console.log(`\x1b[2J\x1b[H${text}`);
    if (event === undefined) continue;
    const door = ["--hook", profile, event];
    const { status, error, stderr } = spawnSync("yagura-daemon", door, {
      input: JSON.stringify(input),
      encoding: "utf8",
    });
    // Shown for the screenshot of a test that waits in vain for what the hook says.
    if (status !== 0) console.log(String(error ?? stderr));
  }
}, 100);
