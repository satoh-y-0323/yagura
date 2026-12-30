#!/usr/bin/env node
// Builds yagura from the current sources, then drives it on a screen of its own. Exits with the
// tests' own exit code.
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";

import { buildApplication, buildBeside } from "./build.mjs";
import { platform } from "./platform.mjs";
import { runOnOwnScreen } from "./screen.mjs";

const E2E_DIR = import.meta.dirname;
const RESULTS = join(E2E_DIR, "results");

if (platform === undefined) {
  console.error(
    `e2e: cannot run on ${process.platform} yet: platform.mjs has no module for it.`,
  );
  process.exit(1);
}

let binDir;
try {
  binDir = buildApplication(join(E2E_DIR, ".."));
  buildBeside(binDir);
} catch (error) {
  console.error("e2e:", error);
  process.exit(1);
}

rmSync(RESULTS, { recursive: true, force: true });
mkdirSync(RESULTS, { recursive: true });

const reporter = (name, destination) => [
  `--test-reporter=${name}`,
  `--test-reporter-destination=${destination}`,
];
const code = await runOnOwnScreen(
  [
    "--test",
    "--test-timeout=300000",
    ...reporter("spec", "stdout"),
    ...reporter("junit", join(RESULTS, "junit.xml")),
    join(E2E_DIR, "yagura.test.mjs"),
  ],
  { binDir, results: RESULTS },
);
process.exit(code);
