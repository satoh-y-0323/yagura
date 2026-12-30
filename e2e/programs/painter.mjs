// painter.mjs <directory> <frames per second> <bursts> <round>...: for each <round> waits until the
// file go-<round> is in the directory, then redraws its whole screen at that pace for a while and
// rests, <bursts> times, as an agent's CLI does that works and waits; its window changes its status
// each time. Then it adds a line to the file done-<round>.
import { appendFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const [directory, pace, bursts, ...rounds] = process.argv.slice(2);
const BURST_MS = 2000;
/** Longer than a window without output takes to count as idle. */
const REST_MS = 3000;

function picture(frame) {
  const { rows, columns } = process.stdout;
  const lines = Array.from({ length: rows }, (_, line) => {
    const colour = 31 + ((line + frame) % 7);
    const text = `line ${line} frame ${frame} `.padEnd(columns, "abcdefghij");
    return `\x1b[${colour}m${text}\x1b[0m`;
  });
  // As one change, so a frame is never seen half written.
  return `\x1b[?2026h\x1b[H${lines.join("\r\n")}\x1b[?2026l`;
}

async function burst() {
  const from = performance.now();
  for (let frame = 0; frame < (pace * BURST_MS) / 1000; frame += 1) {
    const early = from + (frame * 1000) / pace - performance.now();
    if (early > 0) await sleep(early);
    process.stdout.write(picture(frame));
  }
}

for (const round of rounds) {
  while (!existsSync(join(directory, `go-${round}`))) await sleep(50);
  for (let left = Number(bursts); left > 0; left -= 1) {
    await burst();
    await sleep(REST_MS);
  }
  appendFileSync(join(directory, `done-${round}`), "done\n");
}
setInterval(() => {}, 100_000);
