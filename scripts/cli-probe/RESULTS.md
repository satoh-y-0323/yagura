# Results

What `README.md`'s six items showed, per CLI, version and OS. One row per measurement; add a row when
a version is measured again, and keep the old rows (a version's row is a fact about that version).

Values: `yes` / `no` / `partial` with the observation in a few words, or `not measured` with the
reason. A mark answered is judged from the answer and the record file, not from the screen.

| CLI | Version | OS | Measured on | 1 Start-up text | 2 Notice and tool | 3 After compaction | 4 Conflicting `AGENTS.md` | 5 Door fires again | 6 Other MCP off at launch |
|---|---|---|---|---|---|---|---|---|---|
| Claude Code | | | | | | | | | |
| Codex | | | | | | | | | |
| Copilot | | | | | | | | | |
| Muse | | | | | | | | | |
| Grok | | | | | | | | | |

For Grok, item 1 is the text given with `--rules`, and item 5 is whether that text is still answered
after compaction (there is no door to fire).

## What each CLI's documentation says (items 5 and 6)

Read 2026-12-06. A measured value that differs from the statement is worth a line in
`IMPOSSIBLE.md` or in the profile's comment.

| CLI | Item 5: a session-start hook after compaction | Source |
|---|---|---|
| Claude Code | `SessionStart` has the `source` value `compact`, and a matcher may name it; a `PostCompact` event exists but is for side effects only. | https://code.claude.com/docs/en/hooks |
| Codex | "After Codex compacts a root session, SessionStart hooks that match source: "compact" run before the next model request", also when compaction happens in the middle of a turn. `PostCompact` stdout is ignored. | https://learn.chatgpt.com/docs/hooks |
| Copilot | `sessionStart`'s `source` is `startup`, `resume` or `new`; no `compact`, no post-compaction event; `preCompact` is a notification only. Not stated either way whether the hook runs again, so this is the item most worth measuring. | https://docs.github.com/en/copilot/reference/hooks-configuration |
| Muse | Not found in any documentation read. | (none) |
| Grok | "Compaction fires only PreCompact and PostCompact, never SessionStart." Whether `--rules` text survives compaction is not stated. | the `10-hooks.md` and `12-project-rules.md` pages of Grok's bundled user guide |

| CLI | Item 6: turning an MCP server off for one launch | Source |
|---|---|---|
| Claude Code | Not yet read for this item. The profile uses `deniedMcpServers` in the settings given with `--settings`. | to be filled when measured |
| Codex | Not yet read for this item. The profile uses `-c mcp_servers.<name>.enabled=false`. | to be filled when measured |
| Copilot | Not yet read for this item. The profile uses `--disable-mcp-server <name>`. | to be filled when measured |
| Muse | No per-launch form known. | (none) |
| Grok | The profile uses `--deny "MCPTool(<name>__*)"`, which refuses calls but does not stop the server from starting (observed with an earlier version). | to be filled when measured |
