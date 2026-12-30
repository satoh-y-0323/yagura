#!/usr/bin/env node
// Takes the pictures of yagura in README.md and docs/ again. A developer's tool, not a test: see
// "Retaking the Pictures" in docs/building.md.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";

import { buildApplication } from "./build.mjs";
import { runOnOwnScreen } from "./screen.mjs";

const ROOT = join(import.meta.dirname, "..");
/** As an image that GitHub plays: few colors, and in each frame only what changed. */
const MOVING = [
  "fps=10,scale=960:-1:flags=lanczos,split[a][b]",
  "[a]palettegen=max_colors=160:stats_mode=diff[colors]",
  "[b][colors]paletteuse=dither=none:diff_mode=rectangle",
].join(";");

function ffmpeg(args, options) {
  const { status, error } = spawnSync("ffmpeg", args, options);
  if (status !== 0) throw new Error("ffmpeg failed", { cause: error });
}

const { values } = parseArgs({
  options: {
    out: { type: "string", default: join(ROOT, "docs", "images") },
    // A build that is there already, as `bench.mjs build` makes one.
    programs: { type: "string" },
    only: { type: "string" },
  },
});
if (process.platform !== "win32") {
  // One system for all, so the letters look alike in them, and one whose web view draws a page
  // larger and sharper than the screen it is on.
  throw new Error("the pictures are taken on Windows");
}
const scenes = values.only?.split(",") ?? [];
if (scenes.length === 0 || scenes.includes("moving"))
  ffmpeg(["-version"], { stdio: "ignore" });

const out = resolve(values.out);
// What to look at when it fails, as for the tests.
const results = join(import.meta.dirname, "results");
rmSync(results, { recursive: true, force: true });
for (const each of [results, out]) mkdirSync(each, { recursive: true });
const binDir = values.programs
  ? resolve(values.programs)
  : buildApplication(ROOT);
process.exitCode = await runOnOwnScreen(
  [join(import.meta.dirname, "screens-take.mjs"), out, ...scenes],
  { binDir, results },
);
const frames = join(results, "frames", "frames.txt");
if (process.exitCode === 0 && existsSync(frames)) {
  const image = join(out, "yagura.gif");
  ffmpeg(
    ["-v", "error", "-y", "-f", "concat", "-i", frames, "-vf", MOVING, image],
    { stdio: "inherit" },
  );
  console.log("screens: yagura.gif");
}
