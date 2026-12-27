#!/usr/bin/env node
// Builds yagura from the current sources, then drives it on a screen of its own. Exits with the
// tests' own exit code.
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { join } from "node:path";

import { platform } from "./platform.mjs";
import { endAtHome } from "./processes.mjs";
import { waitFor } from "./webdriver.mjs";

const E2E_DIR = import.meta.dirname;
const ROOT = join(E2E_DIR, "..");
const GUI = join(ROOT, "gui");
const RESULTS = join(E2E_DIR, "results");

if (platform === undefined) {
  console.error(
    `e2e: cannot run on ${process.platform} yet: platform.mjs has no module for it.`,
  );
  process.exit(1);
}

function build([command, ...args], cwd) {
  // The checks build without debug information too, so both share one set of artifacts.
  const env = { ...process.env, CARGO_PROFILE_DEV_DEBUG: "0" };
  const { status, error } = spawnSync(command, args, {
    cwd,
    env,
    stdio: "inherit",
  });
  if (status !== 0) {
    console.error(
      `e2e: ${command} ${args.join(" ")} failed${error ? `: ${error.message}` : ""}`,
    );
    process.exit(status || 1);
  }
}

build(platform.npm(["run", "build:web"]), GUI);
const beside = ["yagura-daemon", "yagura-holder", "yagura-mcp"].flatMap(
  (name) => ["-p", name],
);
build(["cargo", "build", "--locked", ...beside], ROOT);
// The usual pre-build step type-checks and stages release sidecars, which only a bundle needs.
const config = JSON.stringify({ build: { beforeBuildCommand: "" } });
const tauri = join(GUI, "node_modules", "@tauri-apps", "cli", "tauri.js");
const tauriArgs = [
  "build",
  "--debug",
  "--no-bundle",
  "--config",
  config,
  "--",
  "--locked",
];
build([process.execPath, tauri, ...tauriArgs], GUI);
const metadata = spawnSync(
  "cargo",
  ["metadata", "--format-version", "1", "--no-deps"],
  {
    cwd: ROOT,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  },
);
const binDir = join(JSON.parse(metadata.stdout).target_directory, "debug");
for (const command of platform.builds(binDir)) build(command, E2E_DIR);

rmSync(RESULTS, { recursive: true, force: true });
mkdirSync(RESULTS, { recursive: true });
// Short, because the sockets below it must fit in a socket address.
const runDir = realpathSync.native(
  mkdtempSync(join(platform.TEMPORARY, "yg-e2e-")),
);
let tests;

async function cleanUp() {
  try {
    // The tests, and the screen they run on.
    platform.signalAll(tests, "SIGTERM");
    await waitFor(
      "the tests to end",
      () => !platform.signalAll(tests, 0),
      10_000,
    ).catch(() => platform.signalAll(tests, "SIGKILL"));
    await endAtHome(runDir);
  } finally {
    rmSync(runDir, {
      recursive: true,
      force: true,
      maxRetries: 5,
      retryDelay: 100,
    });
  }
}
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(signal, () => {
    void cleanUp().finally(() => process.exit(1));
  });
}

let code = 1;
try {
  const reporter = (name, destination) => [
    `--test-reporter=${name}`,
    `--test-reporter-destination=${destination}`,
  ];
  const [command, ...args] = platform.onOwnScreen([
    process.execPath,
    "--test",
    "--test-timeout=300000",
    ...reporter("spec", "stdout"),
    ...reporter("junit", join(RESULTS, "junit.xml")),
    join(E2E_DIR, "yagura.test.mjs"),
  ]);
  tests = spawn(command, args, {
    detached: true,
    env: {
      ...process.env,
      E2E_BIN_DIR: binDir,
      E2E_RUN_DIR: runDir,
      E2E_RESULTS_DIR: RESULTS,
    },
    stdio: "inherit",
  });
  const [status] = await once(tests, "exit");
  code = status ?? 1;
} finally {
  await cleanUp();
}
process.exit(code);
