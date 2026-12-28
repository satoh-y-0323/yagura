// asker.mjs <bridge> <window> <answers>: opens a window called <window> through the MCP bridge
// <bridge>, as an agent does. Then it uses the tool each line it is sent names -- `close_window` on
// that window, `broadcast_chat` on its room -- and adds each answer as a line to the file <answers>.
import { spawn } from "node:child_process";
import { appendFileSync } from "node:fs";
import { createInterface } from "node:readline";

const [bridge, window, answers] = process.argv.slice(2);
const { stdin, stdout } = spawn(bridge, { stdio: ["pipe", "pipe", "inherit"] });
const replies = createInterface({ input: stdout })[Symbol.asyncIterator]();
const send = (message) =>
  stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);

let id = 0;
async function request(method, params) {
  send({ id: (id += 1), method, params });
  const { value } = await replies.next();
  // Shown for the screenshot of a test that waits in vain for what was asked for.
  console.log(value);
  return JSON.parse(value);
}
const use = (name, args) => request("tools/call", { name, arguments: args });

await request("initialize", {
  protocolVersion: "2025-06-18",
  capabilities: {},
  clientInfo: { name: "asker", version: "0" },
});
send({ method: "notifications/initialized" });
const opened = await use("open_window", {
  command: [process.execPath, "-e", "setInterval(() => {}, 100_000)"],
  cwd: process.cwd(),
  name: window,
});
const { window_id } = JSON.parse(opened.result.content[0].text);
// Longer than what asks for it shows at once.
const post = ["A post to everyone", ..."123456789", "The end of the post"];
const argumentsOf = {
  broadcast_chat: { body: post.join("\n") },
  close_window: { window_id },
};
for await (const tool of createInterface({ input: process.stdin })) {
  const reply = await use(tool, argumentsOf[tool]);
  appendFileSync(answers, `${JSON.stringify(reply)}\n`);
}
