# Results

What `README.md`'s six items showed, per CLI, version and OS. One row per measurement; add a row when
a version is measured again, and keep the old rows (a version's row is a fact about that version).

Values: `yes` / `no` / `partial` with the observation in a few words, or `not measured` with the
reason. A mark answered is judged from the answer and the record file, not from the screen.

| CLI | Version | OS | Measured on | 1 Start-up text | 2 Notice and tool | 3 After compaction | 4 Conflicting `AGENTS.md` | 5 Door fires again | 6 Other MCP off at launch |
|---|---|---|---|---|---|---|---|---|---|
| Claude Code | 2.1.337 (`haiku`) | Windows | 2026-12-06 | yes: yagura's own `SessionStart` answer is read, the role's mark is answered with no tool call; the shipped `context` template read through the probe too (run 5) | yes: for a role too large for the door, the pointer line makes the model call `get_role` and answer with the mark that ends the text (run 6) | yes: after `/compact` the same mark is answered with no tool call | not measured (this version) | yes: the record gains a `SessionStart:compact` hook entry and a second `hook_additional_context` | not measured (this version) |
| Claude Code | 2.1.337 (`haiku`) | Linux (WSL2, Ubuntu) | 2026-12-06 | yes: the mark is answered, no tool call | yes: the pointer line, then `get_role`, then the end mark | yes: after `/compact` the mark is answered with no tool call | not measured (this version) | yes: `SessionStart:compact` appears and `hook_additional_context` goes from 1 to 2 | not measured (this version) |
| Claude Code | 2.1.337 | macOS (Mac mini) | 2026-12-06 | partial: the mark is answered with no tool call, but the window started logged out and answered after `/login`; the door ran at start-up, before the login, so a login firing the door again is not ruled out | not measured (this version) | not measured (this version) | not measured (this version) | not measured (this version) | not measured (this version) |
| Codex | 0.173.0 (model `gpt-6-luna`, the account default) | Linux (WSL2, Ubuntu) | 2026-12-06 | yes: the `SessionStart` hook's text is in the first turn's context and the mark is answered | yes: `tool_call` recorded, the server's mark answered | yes: `SessionStart` ran again and the mark is answered (run 3 below) | not measured (this version) | yes: a second `hook` line appears at `/compact`, `source` is `compact` | not measured (this version) |
| Codex | 0.174.0 | Windows | 2026-12-06 | yes: yagura's own `SessionStart` answer is read (no "Hook failed"), the mark is answered with no tool call (run 5) | yes: for a role too large for the door, the pointer line makes the model call `get_role` and answer with the mark that ends the text | yes: after `/compact` the mark is answered with no `get_role` call and no "Hook failed" | not measured (this version) | not read from the record on this OS (see the Linux row) | not measured (this version) |
| Codex | 0.174.0 | Linux (WSL2, Ubuntu) | 2026-12-06 | yes: the mark is answered with no tool call and no "Hook failed"; the rollout holds the section | yes: the pointer line, then `get_role`, then the end mark | yes: after `/compact` the mark is answered with no `get_role` call | not measured (this version) | yes: the rollout holds the section a second time after the compaction, the same size as the first | not measured (this version) |
| Codex | 0.174.0 | macOS (Mac mini) | 2026-12-06 | yes: the mark is answered, the rollout holds it, no function call and no "Hook failed" | not measured (this version) | not measured (this version) | not measured (this version) | not measured (this version) | not measured (this version) |
| Copilot | 1.0.121 (`--model auto`, resolved to `mai-code-2-flash`) | Linux (WSL2, Ubuntu) | 2026-12-06 | yes: the `sessionStart` hook's `additionalContext` is answered | yes: `tool_call` recorded, the server's mark answered | yes, through the compaction summary (run 3 below) | not measured (this version) | no: the hook ran once; no second `hook` line after `/compact` or after two further prompts | not measured (this version) |
| Muse | | | | not measured (see "Not measured") | not measured | not measured | not measured | not measured | not measured |
| Grok | 1.0.104 (`-m grok-4.7-build-fast`) | Linux (WSL2, Ubuntu) | 2026-12-06 | yes: the text given with `--rules` is answered | yes: `tool_call` recorded, the server's mark answered | yes: the `--rules` text is still answered after `/compact` (run 3 below) | not measured (this version) | not applicable: there is no door; the `--rules` text itself survived (item 3) | not measured (this version) |

The Codex 0.173.0 row above was taken with a stand-in hook that printed a short plain sentence, which
does not start with `[` or `{`. yagura's own texts start with `[yagura role]`, `[yagura message]` and so on,
and printed as plain stdout they were dropped by Codex 0.173.0 ("Hook failed: hook returned invalid
session start JSON output") with the whole hook, so a row measured with the sentence says nothing
about them. The rows of 2.1.337 and 0.174.0 were taken with yagura's own body, through the shipped
profiles (runs 5 and 6 below).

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

5. **yagura's own door, shipped profile (2026-12-06).** A window opened with a role from the New window
   choice or `open_window` (the profile is `claude-code` or `codex-cli`, the role's prompt about 750
   bytes), asked "answer with your role's mark, without using a tool". Pass: the mark is answered,
   the CLI shows no hook error, and the CLI's own record holds the section and no call of `get_role`.
   Run on all three machines.
6. **Too large for the door.** The same, with a prompt of about 11.5 KB whose last line is the mark.
   The door's `max_bytes` is 10,000, so only the pointer line arrives; pass: the model calls
   `get_role` and answers with the mark at the end of the text, which is returned whole.

Each door of a shipped `[delivery.output]` template was also read through the probe, which prints
exactly what the template gives for a body shaped like yagura's (`[yagura role] ...` with a newline and a
double quotation mark), on Windows:

| CLI | Version | Door (event) | Result |
|---|---|---|---|
| Claude Code | 2.1.337 | `context` (`SessionStart`) | pass: no hook error, the mark answered in the same turn |
| Claude Code | 2.1.337 | `take` (`UserPromptSubmit`) | pass: no hook error, the mark answered in the same turn (the probe's own record needs stdin read as UTF-8, which it now does; the first run used `python -X utf8`) |
| Codex | 0.174.0 | `context` (`SessionStart`) | read through yagura's own door in run 5 and the compaction run, not through the probe: Codex runs a command-line hook only after its trust hash in the user's `config.toml` matches, and this measurement did not change that file |
| Codex | 0.174.0 | `take` (`UserPromptSubmit`) | pass, through yagura's own door: the wake command of a copy of the profile was pointed at a subcommand that does not exist, so a message sent to the window waited for the next turn; the next prompt's door handed it over and the nonce it carried was answered, with no hook error |

On Claude Code 2.1.337 (Windows), with the `context` answer and the wake file's answer both printing
JSON at `SessionStart`, a message sent while no wait of the CLI was registered still woke it: the
`FileChanged` hook ran, a new wait was registered, and the message's nonce was answered in a new turn.

Observations that were not investigated: Grok started the probe server twice at launch in one of its
runs and once in another. For Codex, a request whose Enter followed the typed text at once was not
taken after the first turn, in two runs; with a pause of about a second and a half between the text
and Enter every request was taken (the README's remark that Codex treats a burst of typed
characters as a paste is the likely reason, not confirmed). The runs above kept that pause and
waited for the CLI's own completion record before typing the next request.

## Not measured

- **Muse** was not measured on 2026-12-06 with the probe's own stand-in. It asks, at the first start in a
  new folder, whether to trust the folder ("Do you trust this workspace?"), and the measurement never
  answers a CLI's own confirmation. Its record file stays empty until a person answers.
  The Claude Code rows above were taken later, after a person had answered the folder trust and, on
  macOS, the login.
- On Muse (1.4.25, Linux), a window that had a role answered with its mark after `/compact`, but the run
  does not tell whether the door ran again or the CLI's summary kept it. On Windows its `/compact` was
  refused in a one-turn window ("no compactable run is available"), so there is no compaction row.
- Items 4 and 6 for every CLI.

## What each CLI's documentation says (items 5 and 6)

Read 2026-12-06. A measured value that differs from the statement is worth a line in
`IMPOSSIBLE.md` or in the profile's comment.

| CLI | Item 5: a session-start hook after compaction | Source |
|---|---|---|
| Claude Code | `SessionStart` has the `source` value `compact`, and a matcher may name it; a `PostCompact` event exists but is for side effects only. Measured 2.1.337: the same (a `SessionStart:compact` hook entry). | https://code.claude.com/docs/en/hooks |
| Codex | "After Codex compacts a root session, SessionStart hooks that match source: "compact" run before the next model request", also when compaction happens in the middle of a turn. `PostCompact` stdout is ignored. Measured 0.173.0: the same (a `SessionStart` line with `source` `compact`); 0.174.0: the section is in the rollout a second time after the compaction. | https://learn.chatgpt.com/docs/hooks |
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
