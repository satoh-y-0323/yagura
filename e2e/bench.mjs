#!/usr/bin/env node
// Measures what the GUI draws and uses under the same load in two builds, and tells whether the
// second is worse. A developer's tool, not a test: see README.md.
import {
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { parseArgs } from "node:util";

import { copyPrograms } from "./app.mjs";
import { buildApplication, buildBeside } from "./build.mjs";
import { platform } from "./platform.mjs";
import { runOnOwnScreen } from "./screen.mjs";

const USAGE = `Usage:
  node e2e/bench.mjs build [--source <directory>] --out <directory>
      builds the sources (default: these) and puts the programs into <directory>
  node e2e/bench.mjs run <base> <new> --out <result.json>
      [--reps 10] [--windows 4] [--pace 30] [--bursts 2] [--idle-seconds 4]
      measures the programs of two directories, then compares them
  node e2e/bench.mjs compare <result.json>
      compares again; exits with 1 when something is worse`;

const SCREENS = { one: "One window", all: "See all" };

/**
 * What is measured, all of it better when smaller. A difference counts as worse only beyond both
 * parts of its floor: a share of the base, and an amount in its own unit. Without a floor it is
 * shown and not judged.
 */
const METRICS = {
  frames: { floor: [0.03, 5] },
  draws: { floor: [0.03, 1000] },
  draw_ms: { floor: [0.1, 20] },
  page_changes: { floor: [0.05, 10] },
  gui_cpu_s: { floor: [0.1, 0.3] },
  gui_memory_mib: { floor: [0.05, 10] },
  idle_frames: { floor: [0, 1] },
  idle_page_changes: { floor: [0, 1] },
  idle_gui_cpu_pct: { floor: [0, 2] },
  daemon_cpu_s: {},
};
/** How many standard errors a difference must be beyond to count. */
const Z = 3;

function median(values) {
  const sorted = values.toSorted((a, b) => a - b);
  const middle = sorted.length >> 1;
  return sorted.length % 2
    ? sorted[middle]
    : (sorted[middle - 1] + sorted[middle]) / 2;
}

/** Judges one metric by the differences within each pair, which one drift of the system shares. */
function judge(base, next, floor) {
  if (base.length !== next.length || ![...base, ...next].every(Number.isFinite))
    throw new Error("the result lacks some of the numbers");
  const differences = next.map((value, rep) => value - base[rep]);
  const worseBy = median(differences);
  const spread =
    1.4826 * median(differences.map((each) => Math.abs(each - worseBy)));
  const noise = (Z * 1.2533 * spread) / Math.sqrt(differences.length);
  const from = median(base);
  const tolerance = floor && Math.max(floor[0] * from, floor[1], noise);
  return {
    base: from,
    new: median(next),
    worseBy,
    tolerance,
    isWorse: worseBy > tolerance,
  };
}

function compare({ builds, reps }) {
  let isWorse = false;
  console.log(
    `base = ${builds[0].label}, new = ${builds[1].label}, ${reps[0].length} pairs`,
  );
  for (const [screen, title] of Object.entries(SCREENS)) {
    console.log(
      `\n${title.padEnd(18)}${["base", "new", "worse by", "tolerance"].map((each) => each.padStart(12)).join("")}`,
    );
    for (const [name, { floor }] of Object.entries(METRICS)) {
      const [base, next] = reps.map((all) =>
        all.map((rep) => rep[screen][name]),
      );
      const found = judge(base, next, floor);
      isWorse ||= found.isWorse;
      const numbers = [
        found.base,
        found.new,
        found.worseBy,
        found.tolerance,
      ].map((each) => (each?.toFixed(2) ?? "-").padStart(12));
      let verdict = found.isWorse ? "WORSE" : "ok";
      if (floor === undefined) verdict = "not judged";
      // Less work, or output that was never shown.
      else if (name === "frames" && -found.worseBy > found.tolerance)
        verdict = "ok, but fewer";
      console.log(`${name.padEnd(18)}${numbers.join("")}  ${verdict}`);
    }
  }
  return isWorse ? 1 : 0;
}

/** Which build is measured when: each pair the other way round than the last, after one of each. */
function orderOf(reps) {
  const pairs = Array.from({ length: reps + 1 }, (_, pair) => pair - 1);
  return pairs.flatMap((rep) =>
    (rep % 2 === 0 ? [0, 1] : [1, 0]).map((build) => ({ build, rep })),
  );
}

async function run(directories, { out, ...options }) {
  const number = (name, least) => {
    const value = Number(options[name]);
    if (!(value >= least))
      throw new Error(`--${name} must be a number from ${least}`);
    return value;
  };
  const reps = Math.floor(number("reps", 1));
  const settings = {
    windows: Math.floor(number("windows", 1)),
    pace: number("pace", 1),
    bursts: Math.floor(number("bursts", 1)),
    idleSeconds: number("idle-seconds", 1),
  };
  const work = `${out.replace(/\.json$/, "")}-work`;
  // Or an old result would pass for this one if this one fails.
  rmSync(out, { force: true });
  rmSync(work, { recursive: true, force: true });
  mkdirSync(work, { recursive: true });
  const builds = directories.map((directory, n) => ({
    label: `${n === 0 ? "base" : "new"} (${basename(directory)})`,
    directory,
    // Copies beside each other, so where a build lies makes no difference.
    binDir: join(work, `bin-${n}`),
  }));
  try {
    for (const { directory, binDir } of builds) {
      if (!existsSync(join(directory, platform.GUI)))
        throw new Error(`${directory} has no ${platform.GUI}`);
      copyPrograms(directory, binDir);
      buildBeside(binDir);
    }
    const measured = join(work, "measured.jsonl");
    const plan = join(work, "plan.json");
    const order = orderOf(reps);
    writeFileSync(plan, JSON.stringify({ builds, settings, measured, order }));
    const code = await runOnOwnScreen(
      [join(import.meta.dirname, "bench-load.mjs"), plan],
      { binDir: builds[0].binDir, results: work, interrupted: 2 },
    );
    if (code !== 0) throw new Error("could not measure");
    const lines = readFileSync(measured, "utf8")
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line));
    const result = {
      platform: process.platform,
      settings,
      builds: builds.map(({ label, directory }) => ({ label, directory })),
      reps: builds.map((_, build) =>
        lines
          .filter((line) => line.build === build && line.rep >= 0)
          .map((line) => line.measured),
      ),
    };
    writeFileSync(out, `${JSON.stringify(result, null, 2)}\n`);
    return compare(result);
  } finally {
    for (const { binDir } of builds) {
      try {
        rmSync(binDir, { recursive: true, force: true, maxRetries: 5 });
      } catch (error) {
        // The judgement stands all the same.
        console.error(`bench: could not remove ${binDir}:`, error);
      }
    }
  }
}

async function main() {
  const { positionals, values } = parseArgs({
    allowPositionals: true,
    options: {
      source: { type: "string", default: join(import.meta.dirname, "..") },
      out: { type: "string" },
      reps: { type: "string", default: "10" },
      windows: { type: "string", default: "4" },
      pace: { type: "string", default: "30" },
      bursts: { type: "string", default: "2" },
      "idle-seconds": { type: "string", default: "4" },
    },
  });
  const [command, ...paths] = positionals;
  const out = values.out && resolve(values.out);
  if (platform === undefined) {
    throw new Error(`cannot run on ${process.platform} yet`);
  }
  if (command === "build" && paths.length === 0 && out) {
    if (existsSync(out)) throw new Error(`${out} is already there`);
    copyPrograms(buildApplication(resolve(values.source)), out);
    console.log(`bench: the programs are in ${out}`);
    return 0;
  }
  if (command === "run" && paths.length === 2 && out) {
    mkdirSync(dirname(out), { recursive: true });
    const directories = paths.map((path) => resolve(path));
    return run(directories, { ...values, out });
  }
  if (command === "compare" && paths.length === 1) {
    return compare(JSON.parse(readFileSync(paths[0], "utf8")));
  }
  console.error(USAGE);
  return 2;
}

try {
  process.exitCode = await main();
} catch (error) {
  // Not 1, which says that something is worse.
  console.error("bench:", error);
  process.exitCode = 2;
}
