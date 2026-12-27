// The one place that chooses by operating system. To add one, write the module that exports what
// `linux.mjs` does and list it here; nothing else in this directory asks where it runs.
import * as linux from "./linux.mjs";

const PLATFORMS = { linux };

/** This system's module, `undefined` where the tests cannot run yet. */
export const platform = PLATFORMS[process.platform];
