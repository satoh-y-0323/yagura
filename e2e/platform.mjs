// The one place that chooses by operating system. To add one, write the module that exports what
// `linux.mjs` does and list it here; nothing else in this directory asks where it runs.
const MODULES = {
  darwin: "./macos.mjs",
  linux: "./linux.mjs",
  win32: "./windows.mjs",
};

const file = MODULES[process.platform];

/** This system's module, `undefined` where the tests cannot run yet. */
export const platform = file && (await import(file));
