// agent.mjs <bridge> <plan> <window> <vendor> [<question> [<plans>]]: does through the MCP bridge
// <bridge> what an agent does: makes a plan called <plan> and opens a window called <window> of the
// vendor <vendor>. With a <question>, that window shows it, and its state is told as that vendor's
// CLI's is. With <plans> it makes that many plans, and calls the user in the chat. Then it stays: a
// plan whose window is gone has no owner.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

const [bridge, plan, window, vendor, question, plans] = process.argv.slice(2);
const { stdin, stdout } = spawn(bridge, { stdio: ["pipe", "pipe", "inherit"] });
const replies = createInterface({ input: stdout })[Symbol.asyncIterator]();
const send = (message) =>
  stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);

async function request(id, method, params) {
  send({ id, method, params });
  // Shown for the screenshot of a test that waits in vain for what was asked for.
  console.log((await replies.next()).value);
}

await request(1, "initialize", {
  protocolVersion: "2025-06-18",
  capabilities: {},
  clientInfo: { name: "agent", version: "0" },
});
send({ method: "notifications/initialized" });
for (let made = 0; made < Number(plans ?? 1); made += 1) {
  await request(2, "tools/call", {
    name: "create_plan",
    arguments: {
      title: plan,
      tasks: [{ task_id: "task", title: "A task", depends_on: [], writes: [] }],
    },
  });
}
await request(3, "tools/call", {
  name: "open_window",
  arguments: {
    command: [
      process.execPath,
      "-e",
      "console.log(process.argv[1] ?? ''); setInterval(() => {}, 100_000)",
      ...(question === undefined ? [] : [question]),
    ],
    cwd: process.cwd(),
    name: window,
    vendor,
    ...(question === undefined ? {} : { detection: vendor }),
  },
});
if (plans !== undefined) {
  await request(4, "tools/call", {
    name: "send_chat",
    arguments: { room_id: "main", body: "@user Which one first?" },
  });
}
setInterval(() => {}, 100_000);
