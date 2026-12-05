# Results

What `README.md`'s six items showed, per CLI, version and OS. One row per measurement; add a row when
a version is measured again, and keep the old rows (a version's row is a fact about that version).

Values: `yes` / `no` / `partial` with the observation in a few words, or `not measured` with the
reason. A mark answered is judged from the answer and the record file, not from the screen.

| CLI | Version | OS | Measured on | 1 Start-up text | 2 Notice and tool | 3 After compaction | 4 Conflicting `AGENTS.md` | 5 Door fires again | 6 Other MCP off at launch |
|---|---|---|---|---|---|---|---|---|---|
| Claude Code | | | | not measured (see "Not measured") | not measured | not measured | not measured | not measured | not measured |
| Codex | 0.173.0 (model `gpt-6-luna`, the account default) | Linux (WSL2, Ubuntu) | 2026-12-06 | yes: the `SessionStart` hook's text is in the first turn's context and the mark is answered | yes: `tool_call` recorded, the server's mark answered | yes: `SessionStart` ran again and the mark is answered (run 3 below) | not measured (this version) | yes: a second `hook` line appears at `/compact`, `source` is `compact` | not measured (this version) |
| Copilot | 1.0.121 (`--model auto`, resolved to `mai-code-2-flash`) | Linux (WSL2, Ubuntu) | 2026-12-06 | yes: the `sessionStart` hook's `additionalContext` is answered | yes: `tool_call` recorded, the server's mark answered | yes, through the compaction summary (run 3 below) | not measured (this version) | no: the hook ran once; no second `hook` line after `/compact` or after two further prompts | not measured (this version) |
| Muse | | | | not measured (see "Not measured") | not measured | not measured | not measured | not measured | not measured |
| Grok | 1.0.104 (`-m grok-4.7-build-fast`) | Linux (WSL2, Ubuntu) | 2026-12-06 | yes: the text given with `--rules` is answered | yes: `tool_call` recorded, the server's mark answered | yes: the `--rules` text is still answered after `/compact` (run 3 below) | not measured (this version) | not applicable: there is no door; the `--rules` text itself survived (item 3) | not measured (this version) |

For Grok, item 1 is the text given with `--rules`, and item 5 is whether that text is still answered
after compaction (there is no door to fire).

Items 4 and 6 are written "not measured (this version)": they were not run, which is different from
not needed.

## How the rows above were taken

Each CLI was started interactively in an empty work folder, with the hook, the server or the
`--rules` text given at launch, and driven through a pseudo-terminal. Every request carried a closing
sentence asking the reply to end with a fixed sentinel word, so the end of an answer could be told
without a timer. Each CLI's own record of the conversation (Codex's rollout file, Copilot's
`events.jsonl`) was read together with the hook and server record files.

Runs, per CLI (a different record file for each; the marks mean nothing):

1. **Hook or `--rules` text and server together.** Item 1 (the first request), then item 2 (the
   `steps/2-notice-and-tool.txt` request).
2. **Negative control: no hook, no `--rules` text, no server.** The same requests. No mark appeared in
   any answer or record of Codex, Copilot or Grok, so a mark in the runs above comes from what was given.
   For Grok, the request of item 2 without the server made the model look for the tool on disk and
   ask to run a shell command; that request was not answered (it is the CLI's own confirmation).
3. **Hook or `--rules` text only, mark never mentioned before the compaction.** A neutral turn
   ("reply with the single word OK"), then `/compact`, then `steps/3-after-compaction.txt`, then the
   same request without the "without any tool" clause. This keeps the mark out of the conversation
   so that only the start-up text can carry it. Codex's hook record gained a second line at
   `/compact` (`source` `compact`) and the rollout shows the text added again after the compacted
   history; Copilot's hook ran once and its compaction summary contained the mark; Grok's rules text
   is part of the system prompt.
4. **Notice line and server only (no hook, no `--rules` mark).** A turn that tells the model
   "your role is `probe-role`; read it with the `probe_read_mark` tool when you need it" and asks for
   `OK`, then `/compact`, then "Answer with your role mark." (the request does not name the tool).
   Codex, Copilot and Grok each called the tool by themselves and answered with the server's mark
   (Grok was given the same notice sentence through `--rules`).

Observations that were not investigated: Grok started the probe server twice at launch in one of its
runs and once in another. For Codex, a request whose Enter followed the typed text at once was not
taken after the first turn, in two runs; with a pause of about a second and a half between the text
and Enter every request was taken (the README's remark that Codex treats a burst of typed
characters as a paste is the likely reason, not confirmed). The runs above kept that pause and
waited for the CLI's own completion record before typing the next request.

## Not measured

- **Claude Code** and **Muse** were not measured on 2026-12-06. Both ask, at the first start in a new
  folder, whether to trust the folder (Claude Code: "Do you trust the files in this folder?"; Muse:
  "Do you trust this workspace?"), and the measurement never answers a CLI's own confirmation.
  The record files of these two CLIs stay empty until the question is answered by a person.
- Items 4 and 6 for every CLI.

## What each CLI's documentation says (items 5 and 6)

Read 2026-12-06. A measured value that differs from the statement is worth a line in
`IMPOSSIBLE.md` or in the profile's comment.

| CLI | Item 5: a session-start hook after compaction | Source |
|---|---|---|
| Claude Code | `SessionStart` has the `source` value `compact`, and a matcher may name it; a `PostCompact` event exists but is for side effects only. | https://code.claude.com/docs/en/hooks |
| Codex | "After Codex compacts a root session, SessionStart hooks that match source: "compact" run before the next model request", also when compaction happens in the middle of a turn. `PostCompact` stdout is ignored. Measured 0.173.0: the same (a `SessionStart` line with `source` `compact`). | https://learn.chatgpt.com/docs/hooks |
| Copilot | `sessionStart`'s `source` is `startup`, `resume` or `new`; no `compact`, no post-compaction event; `preCompact` is a notification only. Not stated either way whether the hook runs again. Measured 1.0.121: it does not run again. | https://docs.github.com/en/copilot/reference/hooks-configuration |
| Muse | Not found in any documentation read. | (none) |
| Grok | "Compaction fires only PreCompact and PostCompact, never SessionStart." Whether `--rules` text survives compaction is not stated. Measured 1.0.104: it survives. | the `10-hooks.md` and `12-project-rules.md` pages of Grok's bundled user guide |

| CLI | Item 6: turning an MCP server off for one launch | Source |
|---|---|---|
| Claude Code | Not yet read for this item. The profile uses `deniedMcpServers` in the settings given with `--settings`. | to be filled when measured |
| Codex | Not yet read for this item. The profile uses `-c mcp_servers.<name>.enabled=false`. | to be filled when measured |
| Copilot | Not yet read for this item. The profile uses `--disable-mcp-server <name>`. | to be filled when measured |
| Muse | No per-launch form known. | (none) |
| Grok | The profile uses `--deny "MCPTool(<name>__*)"`, which refuses calls but does not stop the server from starting (observed with an earlier version). | to be filled when measured |
