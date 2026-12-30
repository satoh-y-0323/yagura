// Builds yagura from the sources in a directory, as the tests run it. What cannot be built throws.
import { spawnSync } from "node:child_process";
import { join } from "node:path";

import { platform } from "./platform.mjs";

function build([command, ...args], cwd) {
  // The checks build without debug information too, so both share one set of artifacts.
  const env = { ...process.env, CARGO_PROFILE_DEV_DEBUG: "0" };
  const { status, error } = spawnSync(command, args, {
    cwd,
    env,
    stdio: "inherit",
  });
  if (status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed`, { cause: error });
  }
}

/** Builds what only the tests need, beside the application in `binDir`. */
export function buildBeside(binDir) {
  for (const command of platform.builds(binDir))
    build(command, import.meta.dirname);
}

/** Builds the application from the sources in `root`, and returns the directory of its programs. */
export function buildApplication(root) {
  const gui = join(root, "gui");
  build(platform.npm(["run", "build:web"]), gui);
  const beside = ["yagura-daemon", "yagura-holder", "yagura-mcp"].flatMap(
    (name) => ["-p", name],
  );
  build(["cargo", "build", "--locked", ...beside], root);
  // The usual pre-build step type-checks and stages release sidecars, which only a bundle needs.
  const config = JSON.stringify({ build: { beforeBuildCommand: "" } });
  const tauri = join(gui, "node_modules", "@tauri-apps", "cli", "tauri.js");
  const tauriArgs = [
    "build",
    "--debug",
    "--no-bundle",
    "--config",
    config,
    "--",
    "--locked",
  ];
  build([process.execPath, tauri, ...tauriArgs], gui);
  const metadata = spawnSync(
    "cargo",
    ["metadata", "--format-version", "1", "--no-deps"],
    { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  return join(JSON.parse(metadata.stdout).target_directory, "debug");
}
