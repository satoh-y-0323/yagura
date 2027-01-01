// taker.mjs <taken> <orders> <profile> <request>: an agent CLI that is given its first request when it
// starts. It writes <request> and the folder it runs in to the file <taken>, then does what is added
// to <orders> as `hooked.mjs` does, with the hooks of <profile>.
import { writeFileSync } from "node:fs";

const [taken] = process.argv.splice(2, 1);
writeFileSync(
  taken,
  `${JSON.stringify({ request: process.argv.at(-1), folder: process.cwd() })}\n`,
);
await import("./hooked.mjs");
