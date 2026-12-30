// Runs a program of this directory on a screen of its own, and ends all it started.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, realpathSync, rmSync } from "node:fs";
import { join } from "node:path";

import { platform } from "./platform.mjs";
import { endAtHome } from "./processes.mjs";
import { waitFor } from "./webdriver.mjs";

/**
 * Runs Node with `args` for the application in `binDir`, which puts its evidence in `results`, and
 * returns the exit code. However that goes, nothing it started or put in its directory is left. When
 * this process is told to end, it exits with `interrupted`.
 */
export async function runOnOwnScreen(
  args,
  { binDir, results, interrupted = 1 },
) {
  // Short, because the sockets below it must fit in a socket address.
  const runDir = realpathSync.native(
    mkdtempSync(join(platform.TEMPORARY, "yg-e2e-")),
  );
  let running;

  async function cleanUp() {
    try {
      // The program, and the screen it runs on.
      platform.signalAll(running, "SIGTERM");
      await waitFor(
        "the program to end",
        () => !platform.signalAll(running, 0),
        10_000,
      ).catch(() => platform.signalAll(running, "SIGKILL"));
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
      void cleanUp().finally(() => process.exit(interrupted));
    });
  }

  try {
    const [command, ...rest] = platform.onOwnScreen([
      process.execPath,
      ...args,
    ]);
    running = spawn(command, rest, {
      detached: true,
      env: {
        ...process.env,
        E2E_BIN_DIR: binDir,
        E2E_RUN_DIR: runDir,
        E2E_RESULTS_DIR: results,
      },
      stdio: "inherit",
    });
    const [status] = await once(running, "exit");
    return status ?? 1;
  } finally {
    await cleanUp();
  }
}
