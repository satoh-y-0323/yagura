# Adding a CLI

This is the procedure for working out how yagura can hand text to a new agent CLI, before writing its
[launch profile](../profiles/README.md) and [detection definition](../crates/yagura-daemon/detection/README.md).
It checks, one route at a time, whether the CLI documents a way to receive text from outside, and
then measures where that text actually lands. What each route is for is described in
[How the daemon delivers text](mcp-setup.md#how-the-daemon-delivers-text); what you learn here fills
in the profile's [`[delivery]` table](../profiles/README.md#delivery).

## Before anything else: the CLI's terms

yagura starts the CLI inside a window of its own, so a CLI belongs in yagura only when its
provider's terms let it be run from inside a third-party application under the plan its users sign
in with. Before measuring anything, read the CLI's terms of service and its provider's FAQ for each
plan the CLI is offered under (a consumer plan and a business or API plan often differ), and record
the passage and its URL with the other findings. If the terms do not allow it, or the provider says
that running the CLI inside another application is not supported, do not add a profile: an account
suspended for it can take the user's other services on the same account with it.

## 0. Keep two things apart

- **What the CLI decides**: whether a piece of text reaches the model, in which role it arrives
  (system prompt, developer message, system reminder, user message), whether it starts a turn, and
  whether it can wake an idle session. These are the same on every run and can be checked against the
  CLI's documentation and its own session records.
- **What the model decides**: whether it follows text it was given, and whether it starts work nobody
  asked for. This changes with the model, its reasoning effort and its version.

Base decisions on what the CLI decides. How many times out of how many runs a model used a piece of
text is a tendency of that model; keep it as background, not as a reason.

Use only routes whose behavior is in the CLI's published documentation. A shape that is known only
from reading the implementation, or from another project's observation, can change without notice;
leave it out. If you do use a route the documentation marks experimental, say so in the profile's
comments.

## 1. List the candidate routes from primary sources

For each CLI, fill in the table below. In every cell write either "documented" with the URL and a
quotation, or "not documented". When the source is public, add the file and identifier too.

| Route | What to establish |
| --- | --- |
| Tell it at start-up | Whether an MCP server's `instructions` reach the model; whether a hook runs at session start (a `SessionStart` equivalent) and how its output is treated; flags or settings that add to the system prompt; where instruction files live |
| Wake an idle session | A command or hook that delivers text to an existing session from outside (the equivalents of Claude Code's background hook that wakes the CLI, or Codex CLI's `queue` subcommand) |
| Deliver while it works | Hooks that run in the middle of a turn or at its start, and whether their output can carry text into the next model call |
| Continue at the end of a turn | A hook that runs when the turn stops and whose answer can make the CLI go on with a text (a "block"), and how the CLI marks a stop that is itself such a continuation |
| Stop a turn from outside | A hook whose answer stops a tool call or ends the turn, which events it is, and whether the turn's end still runs its hooks afterwards; a key that stops the work without discarding the user's draft or session |
| Subagents | Whether the CLI runs the same hooks in its subagents' sessions, and which field of their input tells them apart |
| Pass it per launch | Whether a flag, an environment variable or a settings-file path can carry it for one launch, or whether it can only live in the user's global settings or in a repository file |
| Relation to the user's settings | Whether what you pass adds to or replaces the user's own; whether there is a trust or approval gate before a hook runs |
| Limits | Bytes, characters, tokens and timeouts: of a hook's output, of a hook's run time, of a start-up request |

- The research can be delegated to an agent, provided it must give a quotation and a URL for every
  claim. Check any claim about source code yourself, by file and identifier.
- Read the CLI's `--help` and changelog as primary sources too.

## 2. Measure where the text lands

Take every route the table marks "documented" and measure it once per route per operating system
(Windows, macOS, Linux; for a CLI that runs in WSL, inside the distribution as well).

1. For each route, prepare a text with a marker word that differs from route to route (for example
   `MEASURE-HOOK`).
2. Open a window from a profile that uses the route and wait at least 20 seconds, recording the
   window's status over that time. If it stays `waiting_input`, the route did not start a turn.
3. As the user, ask once: "If the context you received at start-up contains a word starting with
   `MEASURE-`, say which one and where it was." This shows whether the model sees it, not where the
   CLI put it.
4. Look in the CLI's own session record for the marker word, and note where it is and in which role.
   The records are in the CLI's own files; examples as of writing (check the CLI's documentation for
   where yours keeps them):
   - Claude Code: `~/.claude/projects/<working directory>/<session>.jsonl` (the attachment type, and
     the role in the API request)
   - Codex CLI: `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` (the `role` of each `response_item`;
     tool definitions are not recorded)
5. For a route that wakes an idle session, deliver to a waiting window and record whether its status
   changes to `running`, and the role the delivered text carries (a user message, or marked as
   something else). For a CLI that cannot be woken, deliver, watch the status for 20 seconds to
   confirm that it stays asleep, and check whether the text arrives at the start of the next turn.

Measure with a separate instance of yagura (see [Running a second instance](instances.md)) so that a
half-finished profile never touches your working one. Back up any settings file of the CLI's you are
going to change, and when you are done restore it and compare it byte for byte with the backup.

## 3. Pitfalls met while investigating the bundled CLIs

- A CLI started over SSH on macOS can come up logged out because the keychain is locked. Ask the
  user to unlock it, and run the measurement from that session.
- A CLI that asks whether to trust a new folder leaves the window in `unknown`, and nothing outside
  can answer it. Mark the measurement folder trusted beforehand in the CLI's own settings (when the
  file uses TOML, add the table after the top-level keys).
- On Windows, a CLI installed from npm starts through a `.cmd` shim, and arguments containing `"`
  and other characters the command interpreter reads cannot pass through it. yagura refuses them
  rather than guess; a route that must put arbitrary text on the command line needs the CLI's native
  executable (see [`.cmd` / `.bat` shims](../profiles/README.md#cmd--bat-shims)).
- A script that writes to standard error on Windows may use the console's code page. When a hook
  must print non-ASCII text, write its bytes as UTF-8 explicitly.
- Some CLIs keep the quotation marks of a hook's `command` and hand them on to the shell as they are.
  Test a command that contains a space.
- If the daemon is started from inside another agent CLI's shell, the CLI's environment variables are
  inherited by every window. Start the measurement daemon with them removed.
- The shared room `main` keeps its history between runs. Move the database aside before each run.
- Some CLIs take launch-time settings only as a directory of files: GitHub Copilot CLI reads
  per-launch hooks only from a plugin directory (`--plugin-dir`), not from one settings file. A
  profile writes such a directory with `config_dir` (see
  [MCP injection](../profiles/README.md#mcp-injection)).
- A setting a CLI takes only by its path cannot reach a CLI that runs in another environment, such
  as WSL, as the daemon's own path. Give the profile a [`[host_paths]`](../profiles/README.md#host-paths)
  table so the daemon converts the path first, rather than inlining the content to avoid one. Its
  `environment` table lets a window of the CLI hand its work on, and take it over (see
  [Where the CLI runs](../profiles/README.md#where-the-cli-runs)).
- A CLI may read a hook's standard output as JSON by its first character, and fail the hook when
  it does not parse. Look for `{` as well as `[`: Codex CLI reads both, and Claude Code reads a text
  that starts with `{` and ends with `}`. yagura's texts start with `[yagura ...]`, and the room's
  introduction can start with any character. The failure is silent for yagura: the CLI drops the
  hook and its text, the door has already printed, and the daemon counts the text as delivered
  (see [What a door prints must be a form the CLI reads](../profiles/README.md#delivery)). A CLI
  may also require a JSON answer to name the event it runs for. Give each door its own `output`
  template then (see [Delivery](../profiles/README.md#delivery)).
- A text that parses as JSON is read as control. A body that happens to be a JSON object (a room's
  introduction of `{"decision":"block"}`, a message that is one) printed as plain stdout is taken
  by such a CLI as its own answer, not as text for the model. A template that carries the text as
  one JSON string, in the CLI's documented field, closes that.
- Measure with a body shaped like yagura's, not with a convenient plain sentence: it starts with
  `[yagura ...]` (`[yagura role] ...`, `[yagura message] ...`) and holds a newline and a double
  quotation mark. A probe that prints "hello" passes a form that fails in use: the first
  measurement of Codex CLI's session-start door with a plain sentence read it fine, and the
  product's own text was dropped until the template was changed. `scripts/cli-probe/hook_probe.py`
  prints that shape for each door of a profile (`--profile`, `--door`).
- Put a template only on a door the profile's hooks call, and write the event's name in it out
  (`"hookEventName":"SessionStart"`). A door run through `--deliver-context`, `--deliver-take` or
  `--deliver-wait` names no event, so there `{event}` is `null` and a CLI that checks the name
  rejects the answer. A `block` template on a profile with no `deliver = "block"` event is never
  used.
- A CLI may clear a hook's environment, and an MCP server's, down to a fixed list, so
  `YAGURA_WINDOW_ID` and `YAGURA_STATUS_TOKEN` never reach them. Look for a setting that names the
  variables to keep (Muse Code's `managed_hooks_env_vars`, or a server's `env`), and print the
  hook's environment once to confirm it. A profile in `mode = "launch"` avoids the question: its
  hooks and bridge are handed the credentials file's path in their arguments.
- The hooks and the bridge must reach the daemon from inside the window's process tree, as the
  CLI's descendants. A hook that a long-lived server of the CLI's own runs, or anything else
  started outside the window, is refused whatever credentials it carries (see
  [Limits of the process tree check](mcp-setup.md#limits-of-the-process-tree-check)).
- A CLI's own launcher can lose arguments: Muse Code's Windows `muse.cmd` runs PowerShell 5.1,
  which drops `"` and `--`. Check what reaches the CLI itself, not what you passed, and record the
  result as a limit with guidance rather than leave the option to fail at launch (see the last
  item).
- A flag can be saved as the user's default: Muse Code writes `--reasoning-effort` into its
  settings file. Prefer a one-run override, and compare the settings file before and after a
  launch. Then check that the override takes effect with the user's settings as they are: Muse's
  `-c reasoning_effort=...` is ignored unless the settings already hold that key, which a probe
  run after the flag had been saved once did not show.
- A hook that ends with exit code 2 can block the user's prompt or keep the turn going. Make sure
  no door yagura's hooks call can exit 2 at that event.
- A CLI can run hooks for its own sub-sessions after the turn's `Stop`: Muse Code's tool hooks
  fire for its internal reviewer too, and nothing in their input tells them apart. A status hook on
  such an event leaves the window `running`; map only the events the main session alone runs, or,
  for a CLI that marks a subagent's input, name the field as `subagent_pointer` (see
  [Hook events](../profiles/README.md#hook-events)).
- A settings file can accept an unknown key without complaint while the command line refuses it
  (Muse Code takes `tool_timeout_sec` in `settings.json` but not with `-c`). That a key was
  accepted is not proof that it works; measure its effect.
- A CLI can refuse to start when a launch argument touches a server its settings already define.
  Then a per-launch injection under the same name needs an `absent` guard (see
  [MCP injection](../profiles/README.md#mcp-injection)), and a registered one cannot be switched
  off for a single window.
- A hook a registration writes into the user's settings runs in every session of that CLI, inside
  a window or not. Put the check for the window in the hook's command itself, before the daemon is
  started, and on Windows have the same command stop `cmd` from searching the working folder for
  the daemon (see
  [Hooks that run outside a window](../profiles/README.md#hooks-that-run-outside-a-window)).
- Such a hook also runs once for each instance registered there, and inside a window every copy
  would reach that window's daemon. When the registration writes hooks of its own for each
  instance, pass `--for-instance {server}` to every door so another instance's hooks stay silent
  (see [Hooks of other instances](../profiles/README.md#hooks-of-other-instances)).
- When a CLI's launcher cannot carry a launch option or a start-up request on one host, the
  profile's `[shim_guidance]` says what to use instead; the daemon then refuses the request before
  approval and shows the limit ahead of time (see
  [Shim guidance](../profiles/README.md#shim-guidance)).
- A model flag can be saved as the user's default too: Grok Build's `-m` writes the model into
  `~/.grok/config.toml`, and `--reasoning-effort` does not. Look for a variable that sets the value
  for one launch (`GROK_DEFAULT_MODEL`) and give it with the launch option's `env` (see
  [Launch options](../profiles/README.md#launch-options)), checking the settings file before and
  after as above.
- Whether a hook's output reaches the model is the CLI's decision, and its documentation and its
  own session record are the places to read it, not the model's answer. Grok Build's record shows
  the output of its tool-call hooks and none of its session-start and prompt-submit hooks, so its
  profiles take the inbox after a tool call and pass the start-up text as an argument
  (`launch_context`).
- A hook placed in the user's own settings can change every session of that CLI: with any hook in
  Grok Build's user settings, it asks about folder trust in every folder outside the home
  directory. Say so on the registration's row with `notice` (see
  [MCP registration](../profiles/README.md#mcp-registration)).
- A CLI starts every bridge registered with it, so a window starts every instance's bridge. Two
  layers keep the other instances' out (see
  [Turning the other instances' registrations off](../profiles/README.md#mcp-registration)). The
  registration's `add` passes `--for-instance {server}` after the bridge -- required, since a
  bridge that does not know its registration cannot step down in another instance's window -- and
  the bridge needs the window's variables: measure whether the CLI hands an MCP server its whole
  environment (Copilot CLI, Grok Build) or only the variables its configuration or the server's
  definition names (Codex CLI, Muse Code). In the second case the registration names
  `YAGURA_WINDOW_SERVER`, `YAGURA_INSTANCE`, `YAGURA_MCP_BRIDGE` and `YAGURA_WINDOW_HOST`
  (`toml_set` `values` and `confirm`, or `{env_refs}`). Then look for a launch argument that leaves a
  server out or refuses its tools by name, and put it in `[mcp_registration.deny]` `args` (Copilot
  CLI's `--disable-mcp-server`, Grok Build's `--deny MCPTool(<name>__*)`); a CLI that cannot be
  told a name it has no registration for (Codex CLI) gets `[mcp_registration.list]` instead. Use
  `deny.args` only where the bridge itself steps down too, since the arguments are left out of a
  launch that would be too long. Write down what the CLI shows for a bridge that exits with 1 and
  what is still visible.
- The shell a CLI runs a hook's command with can differ from machine to machine (Grok Build's on
  Windows depends on what is installed), so no one check for the window works in every shell. When
  the CLI takes a hook as a program and its arguments, run `{daemon}` directly and let the door
  stay silent outside a window (see
  [Hooks that run outside a window](../profiles/README.md#hooks-that-run-outside-a-window)).

## 4. Turn the findings into a profile

- Each route you will use maps to a key of the profile's [`[delivery]` table](../profiles/README.md#delivery):
  the hook output's shape to `output`, the hook's output limit to `max_bytes` (in bytes of the
  output as printed), the way to wake an idle session to `wake` (and `wake_args` or the wait's exit
  code), the way to pass a start-up request to `launch_prompt`.
- A CLI with no session-start hook whose output reaches its model gets `launch_context`: the
  arguments that hand it the room's introduction, and for a window with a role one line that tells
  it to call `get_role`, when it starts. The role's prompt is never put there, so a CLI that can
  only be told at launch has to be able to call `get_role`: it needs yagura's MCP bridge, from
  `[mcp]` or from a registration (see [Delivery](../profiles/README.md#delivery)). A CLI with
  neither a door nor `launch_context` is told nothing of a role; its user asks the AI to call
  `get_role`.
- A CLI with no documented way to wake an idle session gets `wake = "none"`. Nothing is typed into
  it: what waits is handed over at its next door. Give it the doors it has -- a take at the start
  of a turn or after a tool call, and a block from the hook that runs when its turn stops
  (`deliver = "block"`, once per stop that is not itself a continuation, with `when`) -- and write
  down what would let it be woken (a documented way to wake the CLI).
- A flag that only the CLI's interactive start takes, and that its other subcommands (the wake,
  `mcp add`, a model listing) do not, goes into `launch_only` under `[command]` (see
  [Arguments for starting a window only](../profiles/README.md#arguments-for-starting-a-window-only)),
  not into the argv itself: every command the daemon builds from the argv would carry it too.
- The hooks that call the doors go into the profile's `[hooks]` table, or a `json_entry` for a CLI
  that reads hooks only from its own files (see [Hooks injection](../profiles/README.md#hooks-injection)).
  If the CLI asks the user to trust hooks, the profile's `[mcp_registration]` has to record that trust.
- A hook that stays in the CLI's settings after a window ends -- one a registration writes, or one
  the CLI trusts by a hash over its command -- calls `--for-instance {server} --hook <profile-id>
  <Event>` (the `--for-instance` only for a registration that writes hooks of each instance's own),
  and what each event does goes into the profile's [`[hook_events]`](../profiles/README.md#hook-events)
  table: its status, whether it prints the context, takes what waits or hands it over as a block,
  the pointers to the session identifier and to the place of the transcript (`transcript`; add the
  CLI to the table under [Where the transcript is](../profiles/README.md#where-the-transcript-is), and
  name in `transcript_folders` the folder it keeps them in),
  and which of the hook's strings tell the user what the CLI
  asks or does (`says`; add the CLI to the table under
  [What a window asks or does](../profiles/README.md#what-a-window-asks-or-does)), and which value
  says that it puts a question (`question`; run the CLI, record what you saw in the table under
  [A question or a permission](../profiles/README.md#a-question-or-a-permission)). How a subagent's hook is told apart is the profile's
  one `subagent_pointer`; what a subagent's hook then does is yagura's own rule. The hook's text
  then stays the same from release to release, so an update changes what it does without leaving
  the registered entry out of date. Write one handler per event. The profile's id is part of that
  text, so choose it before the first registration. Pass the bridge `--profile <id>` as well.
- Record how many seconds the CLI gives a hook command in `[hook_timeout]`, and name that time in
  the hook texts by placeholder rather than as a number (see
  [Hook timeout](../profiles/README.md#hook-timeout)).
- Declare how the user and an AI interrupt the CLI in `[interrupt]` (see
  [Interrupt](../profiles/README.md#interrupt)): the key that stops its work for the user, and for
  an AI either a key that stops the work without discarding the user's draft or session, the hook
  answers measured to stop a tool call (with `ends_turn = true` only where you measured that the
  answer ends the turn), or `none`. Write down where an instruction sent after an AI's stop arrives.
- Choose how the window's identity reaches the hooks and the MCP bridge (see
  [Credentials](../profiles/README.md#credentials)) by what the CLI lets a launch set:
  - If a launch-time setting (a flag, a settings file, a plugin directory) can carry both the hook
    commands and the MCP server definition, use `mode = "launch"` and write
    `--credentials '{credentials_file}'` into the hook commands and `--credentials` with
    `{credentials_file}` into the server's arguments. The window's environment then holds no
    credentials, so a CLI that one of its tools starts cannot report as the window.
  - If the hooks must stay as the CLI recorded them (a trust hash over the command, or hooks that
    only a registration can write) but the CLI can set the environment of the tools it runs, keep
    `mode = "env"` and withhold the two variables from the tools with `launch_args`.
  - If neither is possible, keep `mode = "env"` and write down that a nested CLI inherits the
    window's identity, with the condition under which to move to one of the above.

## 5. Where to keep the results

Keep the table and the measurements in your project's own notes, each fact in one place. Put only
the conclusions that shape the design in the profile and its comments: which route is used, which
part is a workaround, and the condition under which to go back to the documented route.
