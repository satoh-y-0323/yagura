// family.mjs <pids>: starts a child process, adds the ids of both to the file <pids>, and stays.
import { spawn } from "node:child_process";
import { appendFileSync } from "node:fs";

const stay = "setInterval(() => {}, 100_000)";
const child = spawn(process.execPath, ["-e", stay], { stdio: "inherit" });
appendFileSync(process.argv[2], `${child.pid}\n${process.pid}\n`);
setInterval(() => {}, 100_000);
