// caller.mjs <bridge> <calls>: uses yagura's tools through the MCP bridge <bridge>, as an agent does.
// Each line added to the file <calls> is an array of a tool's name and its arguments; each answer is
// added as a line to the file <calls>-answers.
import { spawn } from "node:child_process";
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";

const [bridge, calls] = process.argv.slice(2);
const { stdin, stdout } = spawn(bridge, { stdio: ["pipe", "pipe", "inherit"] });
const replies = createInterface({ input: stdout })[Symbol.asyncIterator]();
const send = (message) =>
  stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);

async function request(id, method, params) {
  send({ id, method, params });
  return (await replies.next()).value;
}

await request(0, "initialize", {
  protocolVersion: "2025-06-18",
  capabilities: {},
  clientInfo: { name: "caller", version: "0" },
});
send({ method: "notifications/initialized" });
for (let done = 0; ;) {
  const written = existsSync(calls) ? readFileSync(calls, "utf8") : "";
  const next = written.split("\n").slice(0, -1)[done];
  if (next === undefined) {
    await delay(50);
    continue;
  }
  done += 1;
  const [name, args] = JSON.parse(next);
  const answer = await request(done, "tools/call", { name, arguments: args });
  appendFileSync(`${calls}-answers`, `${answer}\n`);
}
