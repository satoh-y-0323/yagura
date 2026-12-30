// sample.mjs <profile> <bridge> <directory> ...: what stands for the CLI of <profile> in the pictures
// of the documentation. It is `worker.mjs`, but when yagura asks the CLI about its MCP servers it
// answers as Claude Code does that has yagura, and as the others do that have not.
const [profile, bridge, , ...asked] = process.argv.slice(2);
const [topic, verb, server] = asked;

if (topic !== "mcp") {
  process.argv.splice(2, 1);
  await import("./worker.mjs");
} else if (verb === "list") {
  console.log("[]");
} else if (profile === "claude-code") {
  console.log(`${server}:
  Scope: User config (available in all your projects)
  Type: stdio
  Command: ${bridge}
  Args: --for-instance ${server} --profile ${profile}`);
} else {
  // Each CLI has words of its own for this; the profiles look for these.
  console.error(`No MCP server named "${server}": not found`);
  process.exitCode = 1;
}
