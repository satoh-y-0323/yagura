// What the distribution staging (prepare-sidecar.mjs), the entry points (dev.mjs, build-bundle.mjs)
// and the dev preparation (prepare-dev.mjs) share: the packages built beside the GUI, the cargo
// target directory, the dev run's own target directory and how a script runs its tools.
import { execFileSync, spawnSync } from 'node:child_process';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const WORKSPACE_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
export const GUI_DIR = join(WORKSPACE_ROOT, 'gui');
const TAURI_CLI = join(GUI_DIR, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');

/** The packages whose binaries run beside the GUI; the holder's package builds the watcher too. */
const BIN_PACKAGES = ['yagura-daemon', 'yagura-holder', 'yagura-mcp'];

// The dev run builds only here, so the default target's builds and tests never replace the
// binaries a dev run's daemon is running from. Cargo puts no directory of this name in a target.
const DEV_RUN_DIR_NAME = 'dev-run';

export function exitWith(tool, message, code = 1) {
  console.error(`${tool}: ${message}`);
  process.exit(code);
}

/** Exits non-zero, naming what was given and `reason`, if the script was given any arguments. */
export function refuseArguments(tool, reason) {
  if (process.argv.length > 2) {
    exitWith(tool, `takes no arguments (got: ${process.argv.slice(2).join(' ')}); ${reason}`);
  }
}

/**
 * Runs `command` without a shell, inheriting stdio, and returns the finished result; exits
 * non-zero naming `stage` if it could not start.
 */
export function runOrExit(tool, stage, command, args, { cwd, env = process.env }) {
  const result = spawnSync(command, args, { cwd, env, stdio: 'inherit' });
  if (result.error) {
    exitWith(tool, `${stage} could not start: ${result.error.message}`);
  }
  return result;
}

/**
 * Runs the GUI's tauri CLI with `args` from the GUI directory and returns if it exits 0. Otherwise
 * exits with its code (1 for a signal), first naming `stage` and how it ended if `reportFailure`.
 */
export function runTauri(tool, stage, args, { env = process.env, reportFailure }) {
  const result = runOrExit(tool, stage, process.execPath, [TAURI_CLI, ...args], {
    cwd: GUI_DIR,
    env,
  });
  if (result.status === 0) {
    return;
  }
  const code = result.status ?? 1;
  if (reportFailure) {
    const how = result.status === null ? `signal ${result.signal}` : `exit code ${result.status}`;
    exitWith(tool, `${stage} failed with ${how}.`, code);
  }
  process.exit(code);
}

/** `target_directory` from `cargo metadata`, honouring CARGO_TARGET_DIR and `.cargo/config.toml`. */
export function cargoTargetDirectory(tool) {
  try {
    const metadata = execFileSync('cargo', ['metadata', '--format-version', '1', '--no-deps'], {
      cwd: WORKSPACE_ROOT,
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
    });
    return JSON.parse(metadata).target_directory;
  } catch {
    exitWith(
      tool,
      'cargo metadata --format-version 1 failed; cannot locate the cargo target directory.'
    );
  }
}

export function isDevRunTargetDirectory(targetDirectory) {
  return basename(resolve(targetDirectory)) === DEV_RUN_DIR_NAME;
}

/** The dev run's target directory under `targetDirectory`, or `targetDirectory` if it is one. */
export function devRunTargetDirectory(targetDirectory) {
  return isDevRunTargetDirectory(targetDirectory)
    ? targetDirectory
    : join(targetDirectory, DEV_RUN_DIR_NAME);
}

/** Builds `BIN_PACKAGES` into the current target directory, or exits non-zero with the likely causes. */
export function buildBinPackages(tool, { release }) {
  const args = [
    'build',
    ...(release ? ['--release'] : []),
    ...BIN_PACKAGES.flatMap((name) => ['-p', name]),
  ];
  try {
    execFileSync('cargo', args, { cwd: WORKSPACE_ROOT, stdio: 'inherit' });
  } catch {
    exitWith(
      tool,
      `cargo ${args.join(' ')} failed; see the cargo output above for the reason. If a running ` +
        'yagura-daemon holds one of these executables (os error 5 or 32 on Windows), first close ' +
        'any yagura GUI of that instance (an open GUI starts the daemon again; for the dev run, ' +
        'stop `npm run dev`), then stop the daemon with `yagura-daemon --shutdown` and re-run. ' +
        'scripts/stash-rebuild rebuilds in place only into the default target, never a dev run.'
    );
  }
}

/** The spellings that start the dev run with a named instance, one per shell. */
const NAMED_DEV_RUN_SPELLINGS = [
  "PowerShell: $env:YAGURA_INSTANCE = 'dev'; npm run dev",
  'cmd.exe: set "YAGURA_INSTANCE=dev" && npm run dev',
  'bash: YAGURA_INSTANCE=dev npm run dev',
];

/**
 * The instance a registration name (`yagura` or `yagura-<id>`) belongs to: `{ id: null }` for the
 * default instance, `{ id }` for a named one, or `null` when `name` has neither shape. The id is
 * taken as written, not validated: the GUI and the daemon judge whether an id is valid.
 */
function registrationInstance(name) {
  if (name === 'yagura') {
    return { id: null };
  }
  const id = name.startsWith('yagura-') ? name.slice('yagura-'.length) : '';
  return id !== '' ? { id } : null;
}

/** The side mark a daemon of this side gives its windows. */
function ownSideMark() {
  return process.platform === 'win32' ? 'windows' : 'unix';
}

/**
 * Why `npm run dev` must not start from `env`, or `null` if it may. Inside a yagura window it would
 * start the instance that window belongs to: `YAGURA_WINDOW_SERVER` names that instance's
 * registration, and `YAGURA_MCP_BRIDGE` without it or `YAGURA_INSTANCE` marks a default instance's
 * window from a daemon that sets no mark. A mark whose id is the same string as `YAGURA_INSTANCE`
 * is refused whether or not that id is valid, since the GUI and the daemon judge the id. A mark of
 * neither registration shape (`yagura`, `yagura-<id>`), or no mark beside `YAGURA_INSTANCE`,
 * cannot tell the window's instance, so it is not judged: `YAGURA_INSTANCE` is the instance the
 * dev run would start, not the window's. A window whose `YAGURA_WINDOW_HOST` names the other side's
 * daemon (Windows against WSL's Linux), or neither side, is not judged either: its instance is not
 * one this side's dev run can start. The side spellings (`windows`, `unix`) are the ones the doc of
 * yagura-protocol's `WINDOW_HOST_ENV` names. An empty value counts as unset. Pass `process.env`
 * itself, not a spread copy: on Windows only `process.env` looks names up case-insensitively.
 */
export function devRunRefusal(env) {
  const side = env.YAGURA_WINDOW_HOST || null;
  if (side !== null && side !== ownSideMark()) {
    return null;
  }
  const mark = env.YAGURA_WINDOW_SERVER || null;
  const instance = env.YAGURA_INSTANCE || null;
  let windowDescription;
  if (mark !== null) {
    const marked = registrationInstance(mark);
    if (marked === null || marked.id !== instance) {
      return null;
    }
    windowDescription = marked.id === null ? 'default instance' : `instance ${marked.id}`;
  } else if (env.YAGURA_MCP_BRIDGE && instance === null) {
    windowDescription = 'default instance';
  } else {
    return null;
  }
  // A reminder against a forgotten instance name, not a gate: the window's user can edit both.
  return (
    `this runs inside a yagura window of the ${windowDescription}, and the dev run would start ` +
    'that same instance. Start it again with a different instance name in YAGURA_INSTANCE: ' +
    `${NAMED_DEV_RUN_SPELLINGS.join(' / ')}.`
  );
}
