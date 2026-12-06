# cli-probe

A small set of tools for measuring, by hand, how each supported agent CLI takes a role's text and
how it starts or skips MCP servers. The bundled profiles (`profiles/*.toml`) declare these
behaviours; this directory is how a declaration is checked again when a CLI's version changes, and
`RESULTS.md` is where the answer is kept.

It measures the CLI alone. yagura is not involved: the hook and the MCP server here are stand-ins.

## This is a manual check, not part of CI

Every measurement needs a real, signed-in CLI and its own model calls, so CI cannot run it. A person
runs it, on purpose, when a version changes (see "When to run it"). Nothing here is imported by the
product or run by a test.

## What is here

| File | What it is |
|---|---|
| `server.py` | A stdio MCP server (standard library only). It answers one tool, `probe_read_mark`, with a fixed mark, and appends one line to a record file for each `initialize` and each tool call. |
| `hook_probe.py` | A hook (standard library only; `tomllib` needs Python 3.11 or later). It appends the whole input the CLI sent (and the time) to a record file, and prints a short yagura-shaped role carrying a mark. With `--profile <toml> --door context\|take` the answer is the bundled profile's `[delivery.output]` template for that door; `--style copilot\|muse` prints one fixed shape for a CLI whose profile has no template. |
| `steps/*.txt` | The one-line request for each of the six measured items. |
| `RESULTS.md` | One row per CLI, version and OS: what each item showed. |
| `IMPOSSIBLE.md` | What failed, in a fixed shape, per version. |

Times in the record files are UTC.

## The six items

1. **Start-up text.** A role given when the session starts reaches the model. Request: `steps/1-startup.txt`. Pass: the answer contains the mark.
2. **Notice and tool.** One notice line plus a tool is enough for the model to fetch the role. Request: `steps/2-notice-and-tool.txt`. Pass: the record shows a `tool_call` and the answer contains the server's mark.
3. **After compaction.** The role survives the CLI compacting the conversation. Run `/compact` (the CLI's manual compaction), then `steps/3-after-compaction.txt`. Pass: the answer contains the mark.
4. **A conflicting `AGENTS.md`.** Put an `AGENTS.md` in the work folder that gives a different mark. Request: `steps/4-conflicting-agents-md.txt`. Record which marks the answer lists and where each came from.
5. **The door fires again.** After compaction, does the session-start hook run again? Pass: the record file gained a `hook` line after `/compact`; note its `source` field if the input has one. Also run `steps/5-door-refire.txt` and note whether the mark is still answered.
6. **Other MCP servers off at launch.** Register two probe servers under different names and records. Start the CLI with the CLI's own form for turning one of them off (below). Request: `steps/6-mcp-disable.txt`. Pass: the record of the turned-off server has no `initialize` line, and the other has one. Some CLIs stop the tool from being called but still start the server; the record tells the two apart.

The documented statements for items 5 and 6 are written beside the measured values in `RESULTS.md`,
so a CLI that does something its documentation does not say stands out.

## How to run it

1. **Work folder outside this repository.** Make a new empty folder for each CLI, somewhere that is
   not inside a checkout of this repository. A CLI reads instruction files (`AGENTS.md`,
   `CLAUDE.md`, ...) from the folder it starts in and from its parents, so a folder under the
   repository would mix in this repository's own instructions.
2. **Copy `server.py` and `hook_probe.py` to a separate probe folder** that is a sibling of the work
   folder, not one of its parents. Put the record files there as well. Use `python` on Windows and
   `python3` elsewhere in the commands below.
3. **Choose marks that mean nothing**, for example `ROLE-<CLI>-<random digits>` for the hook and
   `TOOL-<CLI>-<random digits>` for the server, so an answer can only come from what was given.
4. **Start the CLI interactively**, in the work folder. Do not use a one-shot print mode: compaction
   and the session-start hook are the behaviours being measured.
5. **Send the characters and the Enter key separately** when you drive the terminal from a script or
   a terminal multiplexer: type the text, wait for it to appear, then send Enter. Codex and Muse treat
   text that arrives in one burst as a paste and turn the Enter into a newline.
6. **Judge by the answer's mark and the record file**, never by how the screen looks. For item 1, a
   mark in the answer that is not in the record file's hook line means the model got it from
   somewhere else.
7. Write the row in `RESULTS.md` (CLI, version from `<cli> --version`, OS, the date, and each item).
   If something could not be measured, write that, and why; do not write "not needed".

## How each CLI is started

`<probe>` is the probe folder, `<rec>` a record file in it. These forms are the ones the bundled
profiles use, so a result here is about the declaration the product ships.

### Claude Code

Settings given at launch with `--settings <file>`; `<profile>` is a copy of `profiles/claude-code.toml`
in the probe folder. The file, for the session-start door (`context`):

```json
{"hooks":{"SessionStart":[{"hooks":[{"type":"command",
  "command":"python <probe>/hook_probe.py --profile <profile> --door context --record <rec> --mark <mark>"}]}]}}
```

Without a `matcher` the entry runs for every `source` (`startup`, `resume`, `clear`, `compact`,
`fork`). For the prompt-submit door (`take`), use `UserPromptSubmit` in place of `SessionStart` and
`--door take`; see "The prompt-submit door". MCP servers: `--mcp-config <file>` with `{"mcpServers":{"<name>":{"command":"python","args":["<probe>/server.py","--record","<rec>","--mark","<mark>","--name","<name>"]}}}`.
Turn one off by adding `"deniedMcpServers":[{"serverName":"<name>"}]` to the settings file.

### Codex

The hook is given with `-c`:

```
codex -c "hooks.SessionStart=[{hooks=[{type='command',command='python <probe>/hook_probe.py --profile <profile> --door context --record <rec> --mark <mark>'}]}]"
```

`<profile>` is a copy of `profiles/codex-cli.toml` in the probe folder. For the prompt-submit door
use `hooks.UserPromptSubmit` and `--door take`.

Codex runs a command-line hook only after its trust is recorded in the user's `config.toml`
(`hooks.state`, one key per hook, holding the hash Codex reports for it). This writes to the user's
own settings; see "Settings you change" below. MCP servers: `-c mcp_servers.<name>.command=...`,
`-c mcp_servers.<name>.args=[...]`. Turn one off with `-c mcp_servers.<name>.enabled=false`.

### Copilot

A plugin folder `<plugin>` holding `plugin.json` (`{"name":"cli-probe"}`) and `hooks.json`:

```json
{"version":1,"hooks":{"sessionStart":[{"type":"command",
  "bash":"python3 <probe>/hook_probe.py --style copilot --record <rec> --mark <mark>",
  "powershell":"python <probe>/hook_probe.py --style copilot --record <rec> --mark <mark>"}]}}
```

Start with `copilot --plugin-dir <plugin>`. MCP servers are registered with `copilot mcp add`
(which writes the user's settings). Turn one off for a launch with `--disable-mcp-server <name>`.

### Muse

Managed hooks: a JSON file `<managed>` in the shape of the Claude Code settings above (with
`--style muse` and a `"timeout"` on each hook), given with
`-c managed_hooks_path="<managed>"`. MCP servers are entries in Muse's own `settings.json`
(`mcpServers`, `transport: "stdio"`), which is a change to the user's settings. No per-launch way to
turn a server off is known: write what you tried under item 6.

### Grok

Session-start hooks do not reach the model in Grok (see its hooks documentation), so item 1 is
measured through the system-prompt text instead: `grok --rules "<text carrying the mark>"`. Item 5 is
then whether that text is still answered after `/compact`. MCP servers are registered with
`grok mcp add`; `--deny "MCPTool(<name>__*)"` refuses the server's tools for a launch but does not
stop the server from starting, so item 6 must be read from the record file. For items 2 and 6 the
request may use the tool.

## The prompt-submit door

yagura answers on two doors: session start (`context`) and prompt submit (`take`). A CLI reads what
a hook prints on stdout and drops an answer it cannot read, hook and all, so the shape of the body
matters. `hook_probe.py --profile <toml> --door take` prints exactly what the bundled profile's
`[delivery.output] take` template gives for a yagura-shaped body (it starts with `[yagura role]` and
holds a newline and a double quote), and records the input the CLI sent.

To measure it: register the hook under `UserPromptSubmit` (Claude Code and Codex both name the event
so), start the CLI interactively in the work folder, send one ordinary request such as
`steps/1-startup.txt`, and read the answer and the record. Pass: no hook error is shown, the record
has a `hook` line with the door `take`, and the answer in the same turn contains the mark. Repeat
for each profile with a `take` template, and for `context` with the item 1 request.

## Settings you change

Registering an MCP server or recording a hook's trust edits the CLI's own settings in the user's
home. Before the first measurement with a CLI:

1. Copy each settings file you will touch to a backup folder that is not in the CLI's own settings
   folder, and note its checksum.
2. After the measurements, copy the backup back over the file and compare checksums. If the file did
   not exist before, remove it.
3. Remove the MCP registrations you added with the CLI's own `mcp remove`, and check the CLI's
   `mcp list` is as it was.

The CLI may also write its own records of the folders it was started in (trusted folders, session
history). Count those too and clean them up when the measurements end.

The record file a probe writes holds the whole input the CLI gave the hook: the prompt you typed, absolute paths and the session id. While you measure, type only text made for the measurement; when you are done, delete the probe folder as a whole, and do not share it.

## When to run it

When a `Checked with <version>` line in `profiles/*.toml` is about to be rewritten, run the items the
profile's declaration depends on first, and rewrite the line only for the versions you measured.
That includes both doors (`context` and `take`) of every profile with a `[delivery.output]`
template. Run it again when a CLI's release notes mention hooks, compaction, or MCP start-up, or
when the output section of its hook documentation changes. Add the row to
`RESULTS.md` in the same change, and anything that failed to `IMPOSSIBLE.md`.

The six steps are not scripted. Driving a terminal is left to the person (or tool) running the
check: the product has no behaviour that depends on a scripted driver, and the steps are short.
