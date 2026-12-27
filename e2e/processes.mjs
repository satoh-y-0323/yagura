// Ends the processes of one test directory. The daemon and the window holders detach from whatever
// started them, so no parent or process group leads to them.
import { platform } from "./platform.mjs";
import { waitFor } from "./webdriver.mjs";

/** Kills the processes of `directory`, or only those called `only`, and waits until none is left. */
export async function endAtHome(directory, only) {
  await waitFor(`the processes of ${directory} to end`, () => {
    const left = platform
      .processesAtHome(directory)
      .filter(({ name }) => only === undefined || name === only);
    // Again on each look: one of them may have started another since the last.
    for (const { pid } of left) {
      try {
        process.kill(pid, "SIGKILL");
      } catch {
        // It ended meanwhile.
      }
    }
    return left.length === 0;
  });
}
