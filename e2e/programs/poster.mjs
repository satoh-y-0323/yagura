// poster.mjs <bridge> <posts>: posts every line added to the file <posts> to the chat room of its
// window, through the MCP bridge <bridge>, as an agent does.
import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";

const [bridge, posts] = process.argv.slice(2);
const { stdin, stdout } = spawn(bridge, { stdio: ["pipe", "pipe", "inherit"] });
const replies = createInterface({ input: stdout })[Symbol.asyncIterator]();
const send = (message) =>
  stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);

async function request(id, method, params) {
  send({ id, method, params });
  // Shown for the screenshot of a test that waits in vain for a post.
  console.log((await replies.next()).value);
}

await request(0, "initialize", {
  protocolVersion: "2025-06-18",
  capabilities: {},
  clientInfo: { name: "poster", version: "0" },
});
send({ method: "notifications/initialized" });
for (let posted = 0; ;) {
  const written = existsSync(posts) ? readFileSync(posts, "utf8") : "";
  const next = written.split("\n").slice(0, -1)[posted];
  if (next === undefined) {
    await delay(50);
    continue;
  }
  posted += 1;
  await request(posted, "tools/call", {
    name: "send_chat",
    arguments: { body: next },
  });
}
