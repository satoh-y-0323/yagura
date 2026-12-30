// bench-load.mjs <plan>: measures the builds of the plan `bench.mjs` wrote, one after the other, on
// the screen it was started on, and adds a line of JSON to the plan's file for each time.
import {
  appendFileSync,
  existsSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

import { frame, withApp } from "./app.mjs";
import { button, part, waitFor } from "./webdriver.mjs";

/** The calls that put something on a canvas, which the terminals are. */
const DRAWS = ["drawImage", "fillRect", "fillText", "putImageData", "stroke"];
const MIB = 1024 * 1024;

/** Counts from now on what the page draws. The application itself has nothing for this. */
const COUNT = `
  const seen = { frames: 0, draws: 0, ms: 0, changes: 0 };
  globalThis[Symbol.for("bench")] = seen;
  new MutationObserver((changes) => {
    seen.changes += changes.length;
  }).observe(document, {
    subtree: true, childList: true, attributes: true, characterData: true,
  });
  const request = globalThis.requestAnimationFrame;
  globalThis.requestAnimationFrame = (draw) =>
    request((now) => {
      const from = performance.now();
      try {
        draw(now);
      } finally {
        seen.frames += 1;
        seen.ms += performance.now() - from;
      }
    });
  for (const kind of [CanvasRenderingContext2D, globalThis.OffscreenCanvasRenderingContext2D])
    for (const name of arguments[0]) {
      const draw = kind?.prototype[name];
      if (draw === undefined) continue;
      kind.prototype[name] = function (...of) {
        seen.draws += 1;
        return draw.apply(this, of);
      };
    }`;

/** What was drawn and used so far. */
async function look(app) {
  const drawn = await app.page.run(
    `return { ...globalThis[Symbol.for("bench")] };`,
  );
  return { at: performance.now(), drawn, ...(await app.usage()) };
}

/** The CPU time in ms that the processes of `after` used since `before`. */
function cpuBetween(before, after) {
  for (const pid of before.keys()) {
    // What it used at the end is gone with it, and without that a worse build looks better.
    if (!after.has(pid)) throw new Error(`process ${pid} ended meanwhile`);
  }
  return [...after]
    .map(([pid, { cpu }]) => cpu - (before.get(pid)?.cpu ?? 0))
    .reduce((sum, each) => sum + each, 0);
}

/** How long the page may take to come to rest. */
const REST_MS = 5000;

/**
 * Waits until no window works and the page has shown all there is to show. A page that never rests
 * is measured as it is, for that is what the numbers at rest are there to tell.
 */
async function atRest(app) {
  await waitFor("the windows to rest", async () => {
    const windows = await app.page.run(
      `return globalThis.__TAURI_INTERNALS__.invoke("list_windows");`,
    );
    return windows.every(({ status }) => status === "idle");
  });
  const until = performance.now() + REST_MS;
  let before;
  let last;
  do {
    before = last;
    await sleep(500);
    last = JSON.stringify((await look(app)).drawn);
  } while (last !== before && performance.now() < until);
}

/** What the application did on the screen it shows: at rest, then while every window redraws. */
async function measure(app, round, { bursts, idleSeconds, windows }) {
  await atRest(app);
  const before = await look(app);
  await sleep(idleSeconds * 1000);
  const rested = await look(app);
  writeFileSync(join(app.home, `go-${round}`), "");
  const done = join(app.home, `done-${round}`);
  await waitFor(
    "the windows to finish",
    () =>
      existsSync(done) &&
      readFileSync(done, "utf8").split("\n").length > windows,
    // Each burst takes 5 seconds with its rest.
    60_000 + bursts * 10_000,
  );
  await atRest(app);
  const after = await look(app);
  return {
    idle_frames: rested.drawn.frames - before.drawn.frames,
    idle_page_changes: rested.drawn.changes - before.drawn.changes,
    idle_gui_cpu_pct:
      (100 * cpuBetween(before.gui, rested.gui)) / (rested.at - before.at),
    frames: after.drawn.frames - rested.drawn.frames,
    draws: after.drawn.draws - rested.drawn.draws,
    draw_ms: after.drawn.ms - rested.drawn.ms,
    page_changes: after.drawn.changes - rested.drawn.changes,
    gui_cpu_s: cpuBetween(rested.gui, after.gui) / 1000,
    gui_memory_mib:
      [...after.gui.values()].reduce((sum, { memory }) => sum + memory, 0) /
      MIB,
    daemon_cpu_s: cpuBetween(rested.daemon, after.daemon) / 1000,
  };
}

async function once(name, binDir, settings) {
  const { windows, pace, bursts } = settings;
  const measured = {};
  await withApp(
    name,
    async (app) => {
      const names = Array.from(
        { length: windows },
        (_, n) => `window ${n + 1}`,
      );
      for (const each of names) {
        await app.openWindow({
          command: app.program(
            "painter.mjs",
            app.home,
            pace,
            bursts,
            "one",
            "all",
          ),
          folder: app.project,
          name: each,
        });
      }
      await app.page.run(COUNT, DRAWS);
      measured.one = await measure(app, "one", settings);
      await app.capture("one");
      await app.page.click(button("See all windows", frame(names.at(-1))));
      await app.page.find(part("region", "All windows"));
      measured.all = await measure(app, "all", settings);
      await app.capture("all");
    },
    { binDir },
  );
  return measured;
}

const plan = JSON.parse(readFileSync(process.argv[2], "utf8"));
for (const [n, { build, rep }] of plan.order.entries()) {
  const { label, binDir } = plan.builds[build];
  const measured = await once(`${n}-${build}`, binDir, plan.settings);
  appendFileSync(
    plan.measured,
    `${JSON.stringify({ build, rep, measured })}\n`,
  );
  console.log(
    `${n + 1}/${plan.order.length} ${label}${rep < 0 ? " (warm-up)" : ""}: ` +
      `${measured.one.gui_cpu_s.toFixed(2)} s and ${measured.all.gui_cpu_s.toFixed(2)} s of CPU`,
  );
}
