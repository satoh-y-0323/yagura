# Launch profiles

A launch profile is a saved way to open a child window: what to run, which
detection definition to match its output against, and where to start it. Each
profile is one TOML file, named `<id>.toml`. The files next to this document
are the profiles shipped with the application; your changes to them, and
profiles of your own, live in the daemon's profiles directory (see
[Where profiles live](#where-profiles-live)).

## Where profiles live

The profiles in this directory are built into the daemon and are the base
layer. Your own changes live in a separate directory, resolved in three
stages, in order:

1. `--profiles-dir <path>` (command-line flag)
2. the `YAGURA_PROFILES_DIR` environment variable (an empty value counts as
   unset)
3. `<config root>/profiles`

The config root is the same one `playbook.toml` lives in:

- Windows: `%LOCALAPPDATA%\io.github.satoh-y-0323.yagura`
- macOS: `~/Library/Application Support/yagura`
- other Unix: `$XDG_CONFIG_HOME/yagura`, falling back to `~/.config/yagura`

**`<config root>/profiles` holds only what you changed.** A file there named
after a shipped profile (`codex-cli.toml`) is laid over that profile: it
carries the keys you changed and nothing else, and everything it does not
mention keeps the shipped value -- including whatever a later version of
yagura changes. A file whose id yagura does not ship is a profile of your
own and is read alone. The directory does not have to exist: in the GUI's
Settings > Profiles, a profile's switch and the **Save** of its details
create it, and the file, the first time you change something.

How a file is laid over the shipped profile:

- A table is merged key by key, at every depth: `[model.aliases]` with one
  line changes that one alias and keeps the others, in the shipped order.
- Any other value replaces the shipped one whole: an `args` array you write
  is the whole array, not added to the shipped one.
- `[command]` is a table too, so a key you set does not hide the shipped
  profile's other keys. On Windows a shipped `windows` key still wins over a
  `default` you write (see
  [OS-specific `[command]` selection](#os-specific-command-selection)): set
  the key for your operating system.
- Your file cannot take a table away from the shipped profile. To run
  without one of its tables, disable the shipped profile (see
  [Disabling a profile](#disabling-a-profile)) and write a profile of your
  own under a new id.

The result is checked as one profile. When it does not parse, the profile
is left out of the listing with a warning naming your file; the shipped
profile is not used in its place, since it is not what you asked for.

**A directory given by stage 1 or 2 answers alone**: the shipped profiles
are not laid under it, so it has to hold whole profiles. It is taken as
given -- a directory that does not exist, or a path that turns out to be a
file, leaves the listing empty with a warning rather than falling back to a
different location. This is for running a daemon against a fixed set of
profiles, such as a test fixture.

A shipped profile with nothing to launch on this operating system is never
listed here (see [Availability](#availability)).

A running daemon does not need to be restarted to see a profile change: the
directory is read fresh on every listing request and every launch attempt,
so adding, editing or removing a `.toml` file there takes effect on the next
request.

## Seeing and changing a profile in the GUI

Settings > Profiles opens the details of each profile: every value it uses,
each marked **Shipped** or **Changed**, with the shipped value shown beside
one you changed. Environment values stay hidden until you press **Show**.
What yagura hands the CLI (the MCP server, the status hooks, the model list)
is listed but not edited there.

The command for the operating system you are on is edited one argument per
field, so a space or a quote inside an argument needs no escaping. **Save**
writes it into your file for that profile under this system's own
`[command]` key (`windows`, `macos` or `linux`), so it applies here whatever
`default` the shipped profile has. **Reset to shipped** removes your file's
whole `[command]` table. Model aliases are edited in the same details,
under **Model aliases** (see
[Editing aliases in the GUI](#editing-aliases-in-the-gui)). An edit you have
not saved there stays until you save or discard it, even when Settings is
closed (see
[Unsaved Changes in Settings](../docs/keymap.md#unsaved-changes-in-settings)).

## Upgrading

A new version's shipped profiles take effect as soon as you run it: new
tables, new aliases and changed defaults all arrive, except the values your
own file sets.

An older daemon does not know the keys a later release adds. A profile of
your own that uses one -- for example `env` under `[model]` or `[effort]`,
`launch_context` under `[delivery]`, `notice` under `[mcp_registration]`,
`items` and `name` under `[mcp_registration.status]`, the `[credentials]`
table, the `[hook_events]` table, `retired` under
`[mcp_registration.toml_set.entries]`, `launch_only` under `[command]`, the
top-level `subagent_pointer`, the `[hook_timeout]`, `[interrupt]` and
`[launch_overlay]` tables, `says`, `question`, `transcript`, `when` (also in an
event without `deliver`) or `deliver = "block"` in a `[hook_events]` event,
`max_bytes` or a `block` output under
`[delivery]`, `answers` under `[hooks]`, `state_base`, `home` or `environment` under `[host_paths]`,
top-level `transcript_folders`,
`args_line` under `[mcp_registration.status]`, `deny` under `[mcp_registration]`,
`owned_file` in a `json_entry`, `{action}` in a `replace` tool, an array in
`[mcp_registration.toml_set]` `values`, or a `[credentials]`, `[mcp]`
or `[hooks]` table written per operating system -- is left out of its
listing with a
warning. A `{server}` in a `json_entry` `file` is no placeholder to such a
daemon: it is taken as part of the file's name.

A profile's id -- its file name without `.toml` -- is part of every hook
that calls `--hook` for it (see [Hook events](#hook-events)), and those
hooks can outlive a launch in the CLI's own settings. Renaming the file
leaves them naming an id the daemon no longer finds, so they do nothing
until the CLI is registered again.

An earlier per-event `skip_if` in `[hook_events]` is read as
`subagent_pointer` when every event that writes it writes the same pointer,
with a warning naming the new key; pointers that differ fail the table, and a
file of yours that lays such a table over a bundled profile then takes that
profile out of the listing too, so its windows stop reporting their status and
taking part in delivery until the file is fixed (see
[Hook events](#hook-events)). `max_chars` under `[delivery]` is read as
`max_bytes`, with a warning.

## Schema

```toml
schema = 1                     # required; must be 1
enabled = true                 # optional; defaults to true when omitted. Must
                                # be written before the file's first `[table]`
                                # heading -- inside a table it is a key that
                                # table does not take, and excludes the whole
                                # profile. See "Disabling a profile" below
display_name = "Codex CLI"     # required; becomes the window's default name,
                                # so it must satisfy the window-label rule
                                # (non-empty, at most 128 UTF-8 bytes, no
                                # control or bidi-override characters)
detection = "codex-cli"        # optional; a detection definition name the
                                # daemon serves (see
                                # crates/yagura-daemon/detection/README.md).
                                # [a-z0-9_-], at most 64 bytes, and not a
                                # name that opens a Windows device (con,
                                # prn, aux, nul, com0-com9, lpt0-lpt9) on any
                                # operating system. Omitted selects the
                                # daemon's own default definition
subagent_pointer = "/agent_id" # optional; where a subagent's hook input has
                                # a value. See "Hook events" below
# transcript_folders = [".codex/sessions"]
                                # optional; where the CLI usually keeps its
                                # transcripts. See "Where the transcript is"
                                # below
# cwd = "C:\\work"              # optional; must be an absolute path. A
                                # relative path or one starting with "~" is
                                # ignored with a warning, not resolved against
                                # anything

[command]                      # optional table; see "[command] omitted" below
default = ["codex"]            # argv used when no operating-system-specific
                                # key below applies
# windows = ["codex"]          # overrides `default` on Windows
# macos = ["codex"]            # overrides `default` on macOS
# linux = ["codex"]            # overrides `default` on any other Unix
# launch_only = ["--flag"]     # argv added to a window's spawn only; see
                                # "Arguments for starting a window only"

[env]                          # optional table; extra environment variables
# API_KEY = ""                 # for the launched process

[model]                        # optional table; a launch option this profile
args = ["-m", "{value}"]       # accepts. `args`, `env` or both; "{value}"
                                # must appear in one of them, and is replaced
                                # by the value a caller asked for. See "Launch
                                # options" below
# env = { CLI_MODEL = "{value}" }
                                # optional; variables set for the launch
[model.aliases]                # optional; short name -> the value actually
# fast = "gpt-5.6-luna"        # passed, kept in this file's own order

# [model.choices]              # optional; only under [model]. Where the
# args = ["models"]            # models offered for the aliases come from: a
# format = "lines"             # fixed `values` list, or `args` + `format` to
# separator = "\t"             # ask the CLI itself. See "Model choices" below

[effort]                       # optional; the same shape as [model]
# args = ["-c", "model_reasoning_effort={value}"]

[mcp]                          # optional table; how the launched CLI is
                                # pointed at yagura's MCP bridge. See "MCP
                                # injection" below
args = ["-c", "mcp_servers.{server}.command={bridge_toml}"]
                                # required inside it; appended to the launch
# config_file = '...'          # optional; content of a settings file the
                                # daemon writes for `{mcp_config_file}`
# config_dir = { "a.json" = '...' }
                                # optional; files of a settings directory the
                                # daemon writes for `{mcp_config_dir}`

[hooks]                        # optional table; how the launched CLI is made
                                # to report its turns. See "Hooks injection"
                                # below
# args = ["--settings", "{hooks_config_file}"]
# config_file = '...'          # optional; content of a settings file the
                                # daemon writes for `{hooks_config_file}`
# config_dir = { "hooks.json" = '...' }
                                # optional; files of a settings directory the
                                # daemon writes for `{hooks_config_dir}`

[credentials]                  # optional table; how the window's identity
                                # reaches the CLI's hooks and MCP bridge.
                                # See "Credentials" below
# mode = "launch"              # "env" (the default) or "launch"
# launch_args = ["-c", "..."]  # argv added to the spawn only

[delivery]                     # optional table; how the CLI takes what a
                                # window is sent. See "Delivery" below
# output = "plain"
# max_bytes = 10000
# wake = "none"
# launch_context = ["--rules", "{context}"]
# launch_prompt = ["{prompt}"]

[host_paths]                   # optional table; how a path the daemon hands
                                # the CLI becomes the path the CLI's own
                                # environment sees, and how the CLI's own
                                # files are read there. See "Host paths" below
# convert = ["wsl", "-e", "wslpath", "-u", "{path}"]

[hook_events]                  # optional table; what each `--hook` event
                                # does. See "Hook events" below
# Stop = { status = "waiting_input" }

[hook_timeout]                 # optional table; the seconds the CLI gives a
                                # hook. See "Hook timeout" below
# default = 10

[interrupt]                    # optional table; how the user and an AI
                                # interrupt the CLI. See "Interrupt" below
# user_keys = ["ctrl_c"]
# ai = "none"

[launch_overlay]               # optional table; a settings layer that keeps
                                # the credentials from the CLI's tools. See
                                # "Launch overlay" below

[shim_guidance]                # optional table; what to tell a user when
                                # the program is a Windows .cmd / .bat file
                                # that something cannot pass. See "Shim
                                # guidance" below
# text = "Use the WSL profile for that."
```

The identifier is the file name without its `.toml` extension, and must
match `[a-z0-9_-]{1,64}`. A file whose name does not match this pattern, or
whose content fails validation, is left out of the listing entirely, with
one warning line naming it -- it never stops the rest of the directory from
being read.

A profile document fails validation outright (and is excluded) when: it
has a top-level key or a `[command]` key not listed here; `schema`
is not `1`; `display_name` is missing or violates the window-label rule; any
argv element under `[command]` is empty or contains a NUL byte; a
`[model]` / `[effort]` table breaks one of the rules under
[Launch options](#launch-options); an `[mcp]` or `[hooks]` table breaks
one of the rules under [MCP injection](#mcp-injection) and
[Hooks injection](#hooks-injection); a `[delivery]` table breaks a rule
under [Delivery](#delivery); `subagent_pointer`, a `[hook_events]`,
`[hook_timeout]` or `[interrupt]` table breaks a rule under
[Hook events](#hook-events), [Hook timeout](#hook-timeout) or
[Interrupt](#interrupt); a `[launch_overlay]` table breaks a rule under [Launch overlay](#launch-overlay); a `[host_paths]` table breaks a rule under
[Host paths](#host-paths); `transcript_folders` breaks the rule under
[Where the transcript is](#where-the-transcript-is); or a `[shim_guidance]` table breaks a rule under
[Shim guidance](#shim-guidance). A profile stays valid, with the offending
value dropped and a warning attached, when: `cwd` is relative or starts with
`~`; or an `[env]` key starts with `YAGURA_` (case-insensitively; see
below).

### OS-specific `[command]` selection

For each launch, the argv used is chosen by this operating system's own key
first (`windows`, `macos` or `linux`), falling back to `default`, falling
back to nothing at all -- meaning this profile cannot launch on this
operating system. A profile that only makes sense on one platform, such as a
WSL wrapper, simply omits the others:

```toml
schema = 1
display_name = "WSL: Codex CLI"
detection = "codex-cli"

[command]
windows = ["wsl", "-e", "bash", "-lic", "exec \"$0\" \"$@\"", "codex"]
```

On any other operating system this profile has nothing to launch: it does not
appear in any profile listing there, and naming it directly is refused as
`profile_not_found`, as for a profile that does not exist. The `windows` argv itself is
explained under [WSL profiles](#wsl-profiles).

An argv element that is exactly `{daemon}` stands for the window's overlay
door, and is `-` in a run that opens no window; it is for a profile with a
`[launch_overlay]` whose CLI runs in another environment (see
[Launch overlay](#launch-overlay)). `{daemon}` anywhere else in an element
fails the profile.

### Arguments for starting a window only

`launch_only` under `[command]` lists argv elements added to a window's spawn
only, on every operating system, after the argv chosen above and the launch
options. Every other command the daemon runs from the profile's argv goes
without them: a wake by command (`wake_args`), the argv that `list_profiles`
reports to an agent and an MCP registration builds on, and a model listing
(`[model.choices]`). Use it
for a flag that belongs to starting the CLI's interactive session and that its
other subcommands do not take. The elements are not recorded with the window,
so a restored window gets them again from the profile. Each element must be a
non-empty string without a NUL. The bundled `codex-cli` and `wsl-codex-cli`
set `launch_only = ["--no-daemon"]`, so a window's tools run in its own process
tree rather than a shared Codex server, while the wake (`codex queue`) runs as
before.

In the GUI, the command shown for a chosen profile ends with
the `launch_args` of [`[credentials]`](#credentials) and these, in the order a
window is started with them; what yagura adds of its own and the variables of
`[env]` are not shown there.

### `[command]` omitted

A profile with no `[command]` table at all launches the daemon's own
resolved default shell (resolved once, when the daemon starts) --
`shell.toml`, one of the profiles this repository ships, is exactly this:

```toml
schema = 1
display_name = "Shell"
```

If the daemon could not resolve a default shell at start-up, such a profile
is listed as unavailable with a reason saying so, rather than falling back to
anything else.

### `[env]`

Every key is passed to the launched process **verbatim**: values are not
expanded, and an empty string is passed through as an empty value rather than
being treated as absent. Keys beginning with `YAGURA_`, **matched
case-insensitively** (so `yagura_status_token` and `Yagura_Window_Id` are
reserved too), are reserved for the daemon's own injected variables
(`YAGURA_STATUS_TOKEN`, `YAGURA_WINDOW_ID`, `YAGURA_MCP_BRIDGE`,
`YAGURA_WINDOW_SERVER`, `YAGURA_WINDOW_HOST`); such a key is dropped, with a
warning, rather than being allowed to impersonate the daemon's own injection.
A profile cannot name the instance of the processes it starts this way: the
window's instance is the daemon's, and the dev run's instance is typed in the
command that starts it (see [docs/instances.md](../docs/instances.md)).

On a Windows host, a `WSLENV` key is not passed as written. The daemon uses
its value (or, when the profile sets none, the `WSLENV` the window's child
inherits, which on Windows includes one saved in the user environment) as
the start of the child's `WSLENV`, takes out of it every name that is one of
its own window variables (`YAGURA_WINDOW_ID`, `YAGURA_STATUS_TOKEN`,
`YAGURA_INSTANCE`, `YAGURA_MCP_BRIDGE`, `YAGURA_WINDOW_SERVER`,
`YAGURA_WINDOW_HOST`, compared ignoring ASCII case and any `/flags` suffix),
and adds the names of the variables it injects into that window --
`YAGURA_WINDOW_ID` and `YAGURA_STATUS_TOKEN` (unless the profile hands them
over in a file; see [Credentials](#credentials)), `YAGURA_MCP_BRIDGE/p` when a
bridge was resolved, `YAGURA_WINDOW_SERVER`, `YAGURA_WINDOW_HOST`, and
`YAGURA_INSTANCE` when the daemon itself was started with it -- so they also
reach a process inside a WSL distribution. Your other items are kept in
their order and never added twice. A daemon running inside WSL's Linux does
the same with `YAGURA_WINDOW_HOST` as the only name it adds. See
[docs/wsl.md](../docs/wsl.md#environment-variables).

A window's terminal is yagura's own, whichever terminal yagura was started
from. So a launched process gets `TERM=xterm-256color` and
`COLORTERM=truecolor`, and none of the variables a terminal sets to name
itself (`TERM_PROGRAM`, `VSCODE_*`, `WT_SESSION`, `KITTY_*`, `TMUX`, and the
like). A profile can still set any of them in `[env]` (for example,
`TERM = "xterm"`).

`[env]` is the last layer of the child's environment, so it wins over every
variable described in [The child's environment](#the-childs-environment).

`[env]` never influences how `argv[0]` is resolved to an executable --
resolution always runs against the environment every child starts from (the
daemon's own environment with the base environment laid over it: its `PATH`
and, on Windows, its extra bin directories), not the profile's.

Do not put secrets in `[env]`: this file is read as plain text from the
config root, and there is no separate secret store a profile can reference
instead.

### `cwd`

Only an absolute path is accepted as a profile's own default working
directory. A relative path, or one starting with `~`, is dropped with a
warning rather than being resolved against the daemon's own working
directory or the user's home -- there is no implicit base to resolve it
against.

## The child's environment

Every process the daemon starts for a profile -- a window's child, and the
command that lists a profile's models -- gets the daemon's own environment
with the following laid over it, a later layer winning for a name it shares
with an earlier one:

1. the **base environment** described below;
2. for a window's child only, `TERM` as the daemon resolved it at startup
   (see [`[env]`](#env));
3. for a window's child only, the `YAGURA_*` variables the daemon injects
   (see [MCP injection](#mcp-injection));
4. for a window's child only, `PATH` with the daemon's report folder in front
   of it (see [Hooks injection](#hooks-injection));
5. the profile's `[env]`.

The layers only add or replace variables: nothing in them removes a
variable the daemon itself inherited, with two exceptions. A window whose
profile hands its credentials over in a file (see
[Credentials](#credentials)) has `YAGURA_WINDOW_ID` and `YAGURA_STATUS_TOKEN`
taken out of its child's environment last, after `[env]`, whether the daemon
or the profile carried them; and `YAGURA_MCP_BRIDGE` is taken out when the
daemon resolved no bridge, since a value from another daemon would point the
child at it. A mark the daemon inherited from a window it was started in
(`YAGURA_WINDOW_SERVER`, `YAGURA_WINDOW_HOST`) is always replaced by its own.
A program the daemon starts outside any window (a registration's command, a
model listing, a wake command) does not inherit `YAGURA_WINDOW_HOST` from the
daemon's own environment.

The base environment is decided once, when the daemon starts, and is the
same for every child until the daemon exits. On Windows it is always empty,
so children see the daemon's own environment as before. On macOS and Linux
it has two parts.

### The login shell's environment

A daemon started outside a terminal (from Finder, the Dock or a desktop
launcher) inherits a minimal environment: typically no locale, and a `PATH`
without anything the user's shell profile adds. So when the daemon's own
`TERM` is missing or empty, it runs the user's login shell once and takes
the environment the shell's startup files leave. A daemon whose `TERM` is
set was started from a terminal, which already handed it that environment,
and skips this step.

- **Which shell.** `$SHELL`, then the login shell recorded for the user in
  the password database, then `/bin/sh`: the first that is an absolute path
  to an executable file. When none is, the step is skipped.
- **How it runs.** As `<shell> -l -i -c` (`csh` and `tcsh` as `<shell> -ic`,
  interactive but not a login shell), with no terminal, in a session of its
  own, in `$HOME` when that is an existing directory. Its environment is the
  daemon's own, without any `YAGURA_*` variable. The command it runs prints
  `env -0` between two markers; whatever the startup files print around
  them is ignored.
- **What is taken.** Every variable it prints, byte for byte, except
  `SHLVL`, `PWD`, `OLDPWD`, `_`, `TERM`, `COLUMNS` and `LINES` (which
  describe the read itself or a terminal) and any name starting with
  `YAGURA_`, matched case-insensitively. A variable the startup files
  `unset` is not removed from children: it keeps the value the daemon
  inherited.
- **Limits.** The read ends as soon as the end marker arrives, so a
  background process a startup file starts cannot hold it up. It has 10
  seconds and 4 MiB of output in total; past either, the shell's whole
  process tree is ended and nothing is taken. A shell that has not exited
  on its own once the environment is read is given the rest of those 10
  seconds to finish, then its process tree is ended. A non-zero exit code
  does not discard an environment that was read.
- **Failure.** The daemon never stops over this step: when the shell cannot
  be started, times out, prints too much, or prints no complete
  environment, children keep the daemon's own environment.

The daemon accepts no connection until this step is over, so its start-up
can be delayed by up to those 10 seconds when a startup file does heavy
work; the GUI waits that long for a daemon it has just started. Each
outcome is logged as one line naming only the reason a step was skipped
(`terminal`, `windows`, `no_shell`), where the shell came from (`env`,
`passwd`, `fallback`), the failure kind (`spawn_failed`, `timed_out`,
`output_too_large`, `no_markers`), the number of variables and the time
taken -- never a shell path, a variable name or a value.

### A locale

When none of `LC_ALL`, `LC_CTYPE` and `LANG` is non-empty as a child would
see it (the login shell's environment, else the daemon's own), the base
environment also sets `LANG` to the first of these that is installed on the
system:

1. on macOS, the language and region chosen in System Settings, as
   `<language>_<REGION>.UTF-8` (for example `ja_JP.UTF-8`);
2. `en_US.UTF-8`;
3. `C.UTF-8`.

This applies whether or not the daemon was started from a terminal. The
chosen value is logged; when none of them is installed, a warning is logged
and children start without a locale. A `LANG` in a profile's `[env]` still
wins. This never happens on Windows.

## Availability

A profile's listed `available` flag, and the reason text beside it when
`available` is `false`, describe one thing only: **whether `argv[0]` can
currently be resolved to something that can be started at all** -- and, for a
profile that wakes its CLI by running its own program, whether that program
can be handed text (kind 5). It does not
guarantee that launching it will actually succeed -- the child process can
still fail to start or exit immediately for reasons resolution cannot see
(a missing subcommand, a bad working directory, the program itself failing).

An unavailable profile stays in the listing (so it is visible and its reason
is legible) rather than being hidden -- with one exception: a profile with no
argv at all for this operating system (kind 3 below) does not exist here at
all, and is left out of the listing entirely rather than shown as
unavailable (see [OS-specific `[command]` selection](#os-specific-command-selection)).
The reason is always one of six kinds, and never names a path or a user
name:

1. the executable could not be found
2. the command line contains a character the command interpreter would
   reinterpret (Windows `.cmd` / `.bat` shims only; see below)
3. no argv is defined for this operating system
4. no default shell was resolved when the daemon started (`[command]`
   omitted profiles only)
5. the profile wakes its CLI by running its own program with the text as an
   argument (`wake = "command"` in [`[delivery]`](#delivery)), and that
   program is a Windows `.cmd` / `.bat` file, through which the text cannot
   pass unchanged. The profile's own [`[shim_guidance]`](#shim-guidance)
   follows the fixed sentence as `text command (see url)`, and is also
   carried on its own beside the reason, in three parts, so a client can
   show them apart
6. the profile's `detection` names a detection definition by a name the
   naming rule refuses (see
   [Selecting a definition](../crates/yagura-daemon/detection/README.md#selecting-a-definition))

An unavailable profile is also refused when a request opens a window from it:
`open_window`, `send_handoff` and `open_task_window` answer
`profile_unavailable` with the same reason, and nothing starts. The listing and
the request judge the same thing.

An available profile can still be unable to carry one launch option or a
start-up request on this host; that is a separate fact, listed as the
profile's `limits` (see [Shim guidance](#shim-guidance)).

## Disabling a profile

A profile's top-level `enabled` key (see [Schema](#schema)) switches it off
without deleting it. Turn it off from the GUI's Settings -- the
Profiles section has a switch for every profile -- or by hand, by writing
`enabled = false` into your file for that profile before its first
`[table]` heading. Switching it back on from the GUI removes the key again.
Omitting the key, or writing `enabled = true`, means enabled; a profile
written before this key existed is unaffected.

A disabled profile stays exactly where it is: no file is moved or
deleted, and the profile keeps its place in the GUI's Settings > Profiles, in
`roles.toml` and in a plan that already names it. What it loses is being
offered: it drops out of every other profile list, including the MCP tool
[`list_profiles`](../docs/mcp-setup.md#list_profiles), and naming it to open
a window -- `open_window` with `profile`, `send_handoff`, `open_task_window`
-- is refused as `profile_disabled` (see
[Error Handling](../docs/mcp-setup.md#error-handling)). A role row or a plan
task that already names a disabled profile still saves and still loads; only
opening a window through it is refused, and only at that point.

Two paths sit outside this switch entirely, because neither goes through a
profile id: `open_window`'s `command` form launches whatever argv it is
given directly, with no profile in the request to check (see
[`open_window`](../docs/mcp-setup.md#open_window)); and a window already
open when its profile was switched off keeps running regardless. Restoring a
saved session does not reopen a window whose profile is now disabled, nor any
other window its profile can no longer open, from its saved argv -- see
[Restoring a window opened from a profile](#restoring-a-window-opened-from-a-profile).

**Downgrading**: an older build's profile parser does not know about
`enabled` and reads past it without complaint, so a profile you disabled
comes back as a usable profile -- in the GUI and for agents -- once you run
an older daemon against the same profiles directory. To keep such a profile
from launching under an older build, do not use that CLI, or return to a
newer build.

## Windows resolution

When `argv[0]` contains no path separator, resolution searches, in order,
the daemon's own `PATH` directories and then its extra bin directory
(`%APPDATA%\npm` -- where npm installs its global package shims, which its
installer does not always add to `PATH`). Within each directory, the rule is
asymmetric by whether `argv[0]` already carries an extension: a name that
does (`codex.exe`) tries only that literal name, while an extensionless name
(`codex`) tries `.exe`, then `.cmd`, then `.bat` and **never** matches a
same-name extensionless file (npm installs a POSIX shell shim under exactly
that name next to the `.cmd` shim it can start; probing it would resolve to
something `CreateProcess` cannot launch). A weaker match found in an earlier
directory wins over a stronger one found in a later directory, matching the
order the operating system itself would search.

Package managers other than npm that also install shims outside `PATH` --
pnpm, Volta -- are not searched separately; add their shim directory to the
daemon's `PATH` instead, and it is found the same way.

An `argv[0]` that already contains a path separator (an absolute path, or a
relative one) is never searched for this way: it is taken exactly as
written, and whether it can launch is judged directly against that literal
path. If that path ends in `.cmd` or `.bat` (in any letter case), it is
still started through the command interpreter with the same wrapping and
the same rejection rules as a shim found by name (see below).

### `.cmd` / `.bat` shims

An npm-installed CLI's shim is a `.cmd` or `.bat` script, which the
operating system cannot start directly -- only the command interpreter can.
When resolution finds one, or `argv[0]` is a path to one, it is started through
`%SystemRoot%\System32\cmd.exe /d /c <shim path> <args...>`
(`/d` suppresses the interpreter's AutoRun registry hook; the interpreter's
location always comes from `%SystemRoot%`, never from the user-writable
`COMSPEC` variable). This wrapping is transparent: a profile's argv is
written the same way whether it ultimately resolves to a plain executable
or a shim.

When both the shim path and at least one trailing argument contain a space
(or otherwise need their own quoting), a bare `call` is inserted right
before the shim path. This works around a quirk of `cmd.exe`'s own command
line preprocessing that would otherwise mangle the shim path's quoting; it
changes nothing about what a profile writes.

**The resolved shim path, every trailing argument, and the command interpreter's
own resolved path are rejected if any of them contains a character the command
interpreter would reinterpret** (`%` `&` `|` `<` `>` `^` `"`, or a newline).
Whitespace by itself is fine and does not trigger this: a shim path or argument
containing a space is passed through whole and reaches the child exactly as
written. When a rejection does happen, launching that profile fails as reason
kind 2 above, and there is no way to escape the disallowed character through
this wrapping -- **write the resolved executable's own absolute path instead of
the shim's bare name** (for example
`C:\Program Files\nodejs\node_modules\...\codex.js` run through `node`, or
whatever the shim itself wraps) if an argument genuinely needs one of those
characters.

Text the daemon hands a CLI on its command line is the same kind of argument,
but it is arbitrary text, so it cannot be vetted for these characters ahead of
time. A request that must be passed that way -- a `launch_prompt`, or a wake
command's arguments (see [Delivery](#delivery)) -- is therefore never passed
through a shim: a window that needs a `launch_prompt` is refused, a
`launch_context` is left out of the launch, and a profile
that wakes its CLI by command is listed as unavailable (kind 5 under
[Availability](#availability)). A `[model]` or `[effort]` template that itself
holds one of those characters outside `{value}` cannot pass either, and is
refused the same way; both are listed beforehand (see
[Shim guidance](#shim-guidance)).

## Shim guidance

A profile's optional top-level `[shim_guidance]` table says what to do when
the profile's program is a Windows `.cmd` / `.bat` file and something cannot
pass through it. It is one table for every such case.

```toml
[shim_guidance]
text = "On Windows, this CLI's launcher cannot pass an effort level; use the WSL profile for that."
command = "irm https://example.com/install.ps1 | iex"   # optional
url = "https://example.com/docs"                        # optional
```

`text` is required and is one line of visible text; `command` (something to
copy and run) and `url` (an `https` address only) are optional and one line
each. Any other key, or a value outside these rules, fails the table.

When the program resolves to a `.cmd` / `.bat` file, the daemon lists what the
profile cannot do on this host, judged from the profile itself:

- `model` or `effort`, when an element of that option's `args` holds a
  character the command interpreter would act on outside `{value}`;
- `launch_prompt`, whenever the profile declares one, since the request is
  arbitrary text;
- `launch_context`, whenever the profile declares one, for the same reason.

Each is listed as one entry of the profile's `limits` -- a capability, the
reason, and the guidance above -- in
[`list_profiles`](../docs/mcp-setup.md#list_profiles) and in the GUI, before
any window is opened. A request that needs one of them is refused as
`unsupported` before its approval, and nothing is started; the message is
the reason, which ends with the guidance as `text command (see url)`. Those
requests are `open_window` with that `model` or `effort`, a `send_handoff`
that opens a window from the profile, and an `open_task_window` for a task
with an instruction. No request asks for `launch_context`: a window is opened
without it, so without the room's introduction and the note naming its role,
and the daemon logs one warning. `limits` is not `available`: the profile stays
available, and a request that needs none of its limited capabilities opens a
window as usual. A profile whose wake command cannot pass is unavailable instead
(kind 5 under [Availability](#availability)), and its reason carries the same
guidance.

The bundled `muse-code` profile uses it to point at `wsl-muse-code`, and
`codex-cli` to give the command that installs Codex CLI's standalone build.

## Unix

`argv[0]` is looked up in the `PATH` directories of the environment every
child starts from -- the base environment's `PATH` when it has one (see
[The child's environment](#the-childs-environment)), the daemon's own
otherwise -- for an exact, executable match; there is no extension probing
and no shim wrapping. The argv a profile carries is **never rewritten** on
Unix -- what a profile names is exactly what is spawned.

## Launch options

A profile can declare how the two launch options a caller may ask for --
`model` and `effort` -- reach the CLI it starts. Each is an optional table
named after the option, and a profile that omits one does not accept it:
asking for it is refused as `invalid_argument` before anything is started.

```toml
[model]
args = ["-m", "{value}"]

[model.aliases]
fast = "gpt-5.6-luna"
default = "gpt-5.6-terra"
strong = "gpt-6-astra"

[effort]
args = ["-c", "model_reasoning_effort={value}"]
```

`args` is the argv this option appends, and `env` the environment variables
it sets for the launch. A table has `args`, `env` or both, and `{value}` must
appear at least once among the `args` elements and the `env` values together.
Every occurrence of `{value}`, in every element and every value, is replaced
by the resolved value -- always *inside* an element, so a value can never
add, split or reorder argv elements however it is written. `{value}` is the
only placeholder there is, and there is no escaping syntax.

```toml
# A CLI whose model flag would save the model as the user's own default
[model]
env = { GROK_DEFAULT_MODEL = "{value}" }
```

`env` is for a CLI that takes a value for one launch only through its
environment -- Grok Build's `-m` writes the model into the user's own
settings, `GROK_DEFAULT_MODEL` does not (Grok Build 1.0.70). Its rules:

- A key is a variable name: non-empty, without `=` or a NUL byte, not
  starting with `YAGURA_` and not `WSLENV` (both case-insensitively). Such a
  key excludes the profile instead of being dropped as it is under
  [`[env]`](#env), since dropping it would leave the chosen value silently
  without effect. `WSLENV` belongs to `[env]`: a WSL profile names a launch
  option's variable in its own `[env]` `WSLENV` for the variable to reach the
  CLI.
- `[model]` and `[effort]` may not both set a variable of the same name
  (case-insensitively), since which value took effect would be undecided.
- The variables are laid over the profile's `[env]` only when the option is
  asked for, a variable of the same name (case-insensitively) replaced. An
  option the caller left out sets nothing, and whatever `[env]` holds,
  including a value of your own for the same variable, applies.
- The value rule below admits no `"` and no `\`, so `{value}` can sit inside
  a JSON or TOML string in a value (`'{"model":"{value}"}'`) without ending
  the string.
- The variables travel in the window's environment, never on its command
  line, so a `.cmd` / `.bat` program limits none of them.
- A restored window reopened from its profile gets them again from the
  recorded value; a window that could not be reopened from its profile is not
  started at all (see
  [Restoring a window opened from a profile](#restoring-a-window-opened-from-a-profile)).

`aliases` is optional and maps a short name to the value actually passed.
Alias keys use the same character set as a profile id (`[a-z0-9_-]{1,64}`);
alias values follow the launch option value rule (ASCII letters, digits and
`. _ - : / + @`, not starting with `-`, at most 128 bytes) because they
become argv elements; the same rule applies to a caller's value. A value that
matches no alias key is passed through unchanged, so a CLI's own full model
name always works. Resolution is one step deep: an alias's value is never
looked up as an alias again. The table is reported -- by
[`list_profiles`](../docs/mcp-setup.md#list_profiles) and by the GUI -- in
this file's own order, not sorted.

A malformed `[model]` / `[effort]` table excludes the whole profile from the
listing, with one warning line naming the file: when both `args` and `env`
are missing, when neither contains `{value}`, when an `env` key breaks the
rules above, when an alias key or value breaks the
rules above, when a `[model.choices]` table breaks one of the rules under
[Model choices](#model-choices), or when the table carries any key other
than `args`, `env`, `aliases` and -- under `[model]` only -- `choices` (so a
misspelt `aliases` cannot silently mean "no aliases"). An
empty argv element, or one containing a NUL byte, is excluded exactly as it
is under `[command]`.

What a launch appends comes after the profile's own argv -- `model` first,
then `effort`, each in its own `args` order, and then any
[MCP injection](#mcp-injection). An option the caller left out appends
nothing at all, so the CLI's own default applies. The WSL profiles this
repository ships hand every appended element to the CLI as its own argv
element (see [WSL profiles](#wsl-profiles)). On top of that, the launch
option value rule admits none of the characters `cmd.exe` would reinterpret
when it starts a `.cmd` / `.bat` shim, so a value reaches the child exactly
as written on that path too. The profile's own `args` around `{value}` are
not covered by that rule; a template that needs such a character is listed as
a limit on that path (see [Shim guidance](#shim-guidance)).

On Windows, a value outside the launch option value rule is refused as
`invalid_argument` before any process starts, so it never reaches the
`.cmd` / `.bat` shim check described in
[`.cmd` / `.bat` shims](#cmd--bat-shims). A profile's listed `available`
flag says nothing about a launch option's value: it is judged against the
argv with **no** launch option applied, so "available" and "this particular
value cannot be launched" are both true at once.

### Recommended aliases

Every profile this repository ships declares `fast`, `default` and `strong`,
except the GitHub Copilot ones (see below).
Putting the same three names in a profile you write yourself lets whoever
asks for a window pick a tier without knowing which CLI, or which model
names, are behind it:

| profile | `model` aliases | `effort` |
|---|---|---|
| `claude-code`, `wsl-claude-code` | `fast` = `haiku`, `default` = `sonnet`, `strong` = `opus`, `fable` = `fable` | accepted, no aliases (levels pass through) |
| `codex-cli`, `wsl-codex-cli` | `fast` = `gpt-5.6-luna`, `default` = `gpt-5.6-terra`, `strong` = `gpt-6-astra` | accepted, no aliases (levels pass through) |
| `copilot-cli`, `wsl-copilot-cli` | `default` = `auto` only (see below) | accepted, no aliases (levels pass through) |
| `muse-code`, `wsl-muse-code` | `fast` = `muse-spark-1.3`, `default` = `muse-spark-1.3`, `strong` = `muse-wonder-1.0` | accepted, no aliases (levels pass through) on macOS, Linux and in WSL; refused on Windows (see below) |
| `grok-build`, `wsl-grok-build` | `fast` = `grok-4.7-build-fast`, `default` = `grok-4.7`, `strong` = `grok-4.7` | accepted, no aliases (levels pass through) |
| `shell` | accepts neither option | -- |

Those mappings come from each CLI's own `--help` (Claude Code 2.1.263, Codex
CLI 0.153.4, GitHub Copilot CLI 1.0.101, Muse Code 1.4.12, Grok Build
1.0.70) and, for the reasoning levels and the
model names, the Codex configuration and models reference and Muse's models
page. **Model names
change over time**: read the table as the state when these profiles were
written, and edit your own copies to whatever your CLI and your account
actually accept -- yagura never validates a model name, it only passes it
on.

GitHub Copilot CLI documents no model identifiers -- its supported models
page gives display names only -- and has no command that lists them, so the
Copilot profiles map `default` to `auto`, the value `--model` takes to let
Copilot pick, and nothing else. Pass any other model name as it is, or pick
one with the CLI's own `/model`. This was checked on a Copilot Free account.

The Muse profiles ship no `[effort]` table, so asking either for `effort` is
refused. Muse saves a level given with `--reasoning-effort` into the user's
own settings, and its one-run override `-c reasoning_effort="<level>"` is
ignored unless those settings already hold the key (Muse Code 1.4.12 to 1.4.14), so
there is no way to set it for one window (see
[Configuring Muse Code CLI](../docs/mcp-setup.md#configuring-muse-code-cli)).
Muse has no command that lists its models, so `[model.choices]` is a fixed
list.

The Grok Build profiles pass the model as `GROK_DEFAULT_MODEL` (see `env`
above) rather than with `-m`, which saves it as the user's own default, and
the level with `--reasoning-effort`, which is not saved. A level the chosen
model does not take is not refused: Grok Build falls back to the model's
default level without a word and starts as usual (Grok Build 1.0.70).

### Model choices

A `[model]` table may carry a `[model.choices]` table saying where the
models offered for its aliases come from. It only shapes what the GUI's
**Model aliases** offers (see [Editing aliases in the GUI](#editing-aliases-in-the-gui));
a launch never reads it, so a value that is not in the list is still passed
on exactly as before. It takes one of two forms:

```toml
# A fixed list, offered in this order
[model.choices]
values = ["haiku", "sonnet", "opus", "fable"]

# Ask the CLI itself: one model per line
[model.choices]
args = ["models"]
format = "lines"
separator = "\t"

# Ask the CLI itself: one JSON document
[model.choices]
args = ["debug", "models"]
format = "json"
items = "/models"
id = "/slug"
label = "/display_name"
filter = { pointer = "/visibility", equals = "list" }
```

The rules:

- Exactly one of `values` and `args` is present.
- `values` is a non-empty array. Every element follows the launch option
  value rule and appears only once, because a picked model is saved as an
  alias's value. No other key may sit beside it.
- `args` is a non-empty array of argv elements, none of them empty or
  containing a NUL byte. `format` is then required, and is `"lines"` or
  `"json"`:
  - `"lines"` requires `separator`, a non-empty string, and takes none of
    the JSON keys below.
  - `"json"` requires `items` and `id`, and may add `label` and `filter`;
    it takes no `separator`. `items`, `id`, `label` and `filter.pointer` are
    JSON Pointers (RFC 6901): either empty or starting with `/`. `filter`
    is an inline table with both `pointer` and a non-empty `equals`.
- Any other key is refused.

A table breaking any of these excludes the whole profile from the listing,
with one warning line naming the file, the same as the other launch option
rules. `[effort]` has no choices: a `choices` key under it is an unknown key
and excludes the profile the same way.

Of the profiles this repository ships, `claude-code` and `wsl-claude-code`
carry a fixed `values` list, `codex-cli` and `wsl-codex-cli` ask Codex CLI
(`codex debug models`, JSON). `grok-build` and
`wsl-grok-build` carry a fixed `values` list, since `grok models` prints no
machine-readable form; once it prints JSON, the list can ask it instead.
`copilot-cli` and
`wsl-copilot-cli` carry none, since Copilot lists its models nowhere a
profile can read (see [Recommended aliases](#recommended-aliases)). Codex
CLI's `debug` command may change its output; if it does, edit the pointers
to follow it.

**How the list is taken.** The daemon runs the listing command only when
the GUI asks for it -- when a profile's details are opened in
Settings > Profiles and show **Model aliases**, or its **Refresh** button is
pressed; no MCP tool lists models or edits aliases. The
command is the profile's own launch argv for this operating system, found
exactly as a window's is (including `.cmd` / `.bat` shims and the
characters they refuse), followed by `args`. No launch option and no MCP
injection is added. It runs once, outside any window: with no terminal and
no console window, its standard input closed, its standard output read, and
its standard error not read at all. It gets the daemon's own environment
with the base environment and then the profile's `[env]` (reserved keys
dropped) laid over it (see
[The child's environment](#the-childs-environment)), but not the `TERM` or
the `YAGURA_*` variables a window's child is given; it starts in the
profile's `cwd`, or else in the daemon's own working directory.

The command gets 20 seconds and 4 MiB of standard output; past either, its
whole process tree is ended and the list is not taken. Its process tree is
ended when it finishes, too. At most two listing commands run at once across
the daemon, and a request beyond that is refused rather than queued.

**How the output is read.** For `"lines"`, every non-empty line (a trailing
`\r` dropped) is one model: the text before the first `separator` is its
id, the text after it its display name, and a line without the separator is
an id alone. For `"json"`, the whole standard output is one JSON document;
`items` points at the array holding one element per model, and `id` and
`label` point, inside one element, at strings. `filter` keeps only the
elements whose value at `pointer` is exactly the string `equals`.

An id that breaks the launch option value rule is skipped, and so is a JSON
element with no string at `id`. A display name that would not be accepted
as a window name is dropped and the id kept. A repeated id keeps its first
occurrence. More than 256 models refuses the whole list rather than showing
part of it.

**When no list can be taken**, **Model aliases** shows one line, `Could not
read the model list: <reason>. You can still type model names.`, and every
alias gets a text field instead. The reason is a fixed phrase that never
quotes the command's output:

- `<program> was not found` -- the command could not be started, or it
  exited with status 127, a shell's "command not found". In the second case
  the name is the last element of the profile's launch argv, so behind a
  launcher such as `wsl` it is the CLI the shell could not find.
- `exited with status <n>`, or `terminated without reporting an exit code`
- `did not finish within 20 seconds`
- `output too large`
- `output did not match the profile's format` -- the output is not UTF-8,
  not JSON for `"json"`, `items` does not point at an array, or no model is
  left once it is read
- `lists more models than accepted`
- one of the [availability](#availability) reasons, when the profile cannot
  be launched on this host at all

The GUI stops waiting after 25 seconds and shows `the request timed out` as
the reason.

### Editing aliases in the GUI

In Settings > Profiles, the details of a profile whose `[model]` table
declares at least one alias have a **Model aliases** part. It shows one row
per alias, in the file's order: the alias, its current value,
and the value the same-id profile shipped with yagura gives it (blank when
yagura ships no such profile). A value that differs from the shipped one is
marked `edited`, and its reset button puts the shipped value back. A value
is picked from the model list, or typed after choosing `Other…`; with no
list, it is typed.

Only the values change. The GUI never adds, removes or renames an alias,
and the daemon refuses a save whose aliases are not exactly the profile's.
**Save** writes to your file for that profile in the daemon's profiles
directory (see [Where profiles live](#where-profiles-live)), creating it when
there is none, never to this repository's copy. Only the aliases that
changed touch the file: a value put back to the shipped one is removed from
your file, so a later version's default reaches it again, and any other
value is written into your file's `[model.aliases]`. Comments, spacing, key
order, other tables and the file's line endings stay as they were. Every
value is checked against the launch option value rule, and the result is
read back, laid over the shipped profile, before it replaces the old file;
nothing is written when no value changed. **Discard** drops the unsaved
edits. Until then the edits are kept as a draft, like the other unsaved
edits in Settings (see
[Unsaved Changes in Settings](../docs/keymap.md#unsaved-changes-in-settings)).

A saved value applies from the next window opened from that profile; a
window already open keeps what it was started with.

## Credentials

A window's hooks and MCP bridge must tell the daemon which window they belong
to. They do so with the window's id and its status token (`YAGURA_WINDOW_ID`,
`YAGURA_STATUS_TOKEN`). The optional `[credentials]` table says how they get
them:

```toml
[credentials]
mode = "launch"
```

- `mode = "env"` (the default, and what a profile without the table gets): both
  values are in the child's environment. Every process the CLI starts inherits
  them, so a CLI started by one of the window's tools reports as that window.
- `mode = "launch"`: the daemon writes a file for the window, readable by its
  owner only, holding the id and the token, and the profile's `[mcp]` and
  `[hooks]` hand its path to the hooks and the bridge as `--credentials <path>`
  (see `{credentials_file}` below). The child's environment holds neither
  value, and `WSLENV` does not forward them, so a CLI started by one of the
  window's tools cannot claim the window: its hook doors do nothing and its
  bridge connects without a window.
- `launch_args`: argv elements appended to the spawn only, after the profile's
  other injections. They are for a CLI that has to keep the credentials in its
  environment but can be told to withhold them from the tools it runs. They are
  not recorded with the window, so a restored window gets them again from the
  profile. Each element must be a non-empty string without a NUL. They follow
  the same rules as `[command] launch_only` (see
  [Arguments for starting a window only](#arguments-for-starting-a-window-only)),
  which is for a start-up flag rather than for the credentials.

**Holding the credentials is not enough, in either mode.** The daemon takes a
request in a window's name only when it comes from the window's process tree:
the window's command and the processes it starts, and on macOS and Linux the
processes in the session that command leads. A process outside the tree that
reads the window's environment, or its `launch` file, cannot claim the window,
and a hook written to read the credentials itself and send them from outside
the window is refused as well. A CLI started by one of the window's tools is
inside the tree, so in `env` mode it still reports as the window. A hook that
runs after the window's command has ended -- the CLI, or the shell the profile
starts it through -- is refused too. See
[Limits of the process tree check](../docs/mcp-setup.md#limits-of-the-process-tree-check).

A `[credentials]` table with another key, or a `mode` other than `"env"` and
`"launch"`, or `{credentials_file}` in a profile whose mode is not `"launch"`,
excludes the profile with a warning.

**`{credentials_file}`** is the absolute path of the window's credentials file
(with `/` separators on Windows). It can be written in the `args`,
`config_file` and `config_dir` contents of `[mcp]` and `[hooks]`. Inside a
hook command, which a shell reads, write it in single quotes
(`yagura-daemon --credentials '{credentials_file}' --emit-status ...`); in a
JSON or TOML string it needs no escaping. A window's settings files are written
in a folder of that window's own, next to its credentials file, instead of the
shared `mcp/` folder, because their content names the path.

The file lives as long as the window's child: it is removed when the child
exits, and what an earlier run left behind is removed when the daemon starts.
The window still opens, without its hooks and its MCP injection and with a
warning in the daemon log, when the file or its folder cannot be made, or when
the location holds a `'`, a `"`, a `\` or a control character. A window whose
profile asks for `"launch"` but whose hooks or bridge do not all spell
`{credentials_file}` opens with its credentials in the environment instead, so
that they do not go silent.

**How a door or the bridge decides which window it belongs to.** In order: both
environment variables, when neither is empty; otherwise the file named by a
single `--credentials <path>`; otherwise it is outside any window. An empty
value counts as unset, because a CLI can only spell "unset" as empty. A file
that cannot be read, is larger than 4 KiB, is not the expected JSON object
(`window_id` and `token`) or has an empty field names no window either.

**The bundled profiles.** `claude-code`, `copilot-cli` and `wsl-muse-code`,
the WSL variants of the first two, and `muse-code` on macOS and Linux
(`[credentials.linux]`, `[credentials.macos]`), use `"launch"`. `codex-cli` and
`wsl-codex-cli` stay on `"env"`: Codex runs a hook only while the hash of its
command is the one it has recorded as trusted, so the command cannot carry a
per-window path. Their `launch_args` set both variables to the empty string in
`shell_environment_policy`, which keeps the real values out of the environment
of the tools Codex runs. Their `[command] launch_only` adds `--no-daemon` to the
window's spawn alone, so neither the wake nor the registration carries it.
`grok-build`, `muse-code` on Windows and `shell` (and `wsl-grok-build`) keep
`"env"` too: their hooks are written into the
CLI's own settings by a registration, once for all windows, which has no place
for a per-window path. Grok Build hands its environment to the shells its tools
run, so its profiles hand the CLI a [launch overlay](#launch-overlay) that keeps
the credentials out of those shells.

**A bridge names its profile.** The bundled bridges are started with
`--profile <id>`, and a hook calls `--hook <id> <Event>` with the id of the
profile it was written for. In a window opened from a launch profile that gives
its CLI hooks (a `[hooks]` table, or hook entries its registration writes), the
daemon takes a bridge as the window only when it declares the window's own
profile, and a hook door does nothing when it names another; a plain shell
window, and one opened from a raw command, accept them as before. The
declaration is the bridge's own word: a mark that keeps yagura's own parts --
a nested CLI's bridge, a registration written for another profile -- from
claiming the wrong window, not a check that a process holding the credentials
cannot get past.

The credentials reach every process the window's CLI starts that can read
them -- in `"env"` mode its whole process tree. A CLI that one of the window's
tools starts, running the same hooks and bridge, then speaks for the window.

## Launch overlay

A CLI whose tools inherit its whole environment can still be told to keep
some variables from them through its own settings. A profile's optional
`[launch_overlay]` table hands such a CLI, at launch, a settings layer of
its own -- the *overlay* -- that keeps the window's credentials, and the
overlay's own variables, out of the shells its tools run, while every setting
you wrote stays yours:

```toml
[launch_overlay]
env = "GROK_CONFIG"             # the variable the CLI reads an inline overlay from
file_env = "GROK_CONFIG_PATH"   # the variable naming an overlay file
dir_env = "GROK_HOME"           # optional; the variable naming the settings folder
dir = ".grok"                   # that folder relative to home, without dir_env
layers = ["config.toml", "managed_config.toml", "/etc/grok/managed_config.toml"]
list = "/shell_environment_policy/exclude"
```

`layers` are the settings files below the overlay, each a file in the folder
or an absolute path starting with `/`; `list` is the JSON Pointer of the list
of variable names the CLI keeps from its tools. The overlay is your own
overlay as the CLI would read it -- `env` when it holds a JSON object,
otherwise the file `file_env` names (JSON when its name ends in `.json`, TOML
otherwise) -- with `list` made the union of every list the layers and your
overlay hold and the names the window keeps from the tools (the window's
credentials, and `env`, `file_env` and `dir_env`). Whatever cannot be read is
left out of the overlay, never the window's names. The variable names must be
distinct, not empty, without `=`, and not the daemon's own (`YAGURA_...`);
`dir` and the layers must be plain paths. Another key, or a value of the wrong
type, fails the profile. The bundled `grok-build` and `wsl-grok-build` declare
it.

The overlay is made from what the window's environment holds when it opens: a
change you make to those files while the window runs does not reach it.

**A CLI the daemon starts directly** is handed the overlay in `env` by the
daemon itself, which reads the variables and files on the host.

**A CLI in another environment** (a WSL guest) makes it through the overlay
door. Its `[command]` names the door as an element that is exactly
`{daemon}` -- converted the way a registration's `{daemon}` is, and handed
over as an argument of its own -- and the statement calls it before starting
the CLI:

- `yagura-daemon --launch-overlay` takes no argument and reads the window's
  credentials from its environment. Its standard input is a sequence of
  records, each three fields ending in a NUL byte: `env`, a variable's name and
  its value, or `file`, a layer's name as `layers` writes it (or `file_env`'s
  name, for the overlay file) and its text. At most 2 MiB are read, a name
  given twice or text that is not UTF-8 is refused, and the door prints the
  overlay on its standard output and exits 0; on any failure it prints one line
  on its standard error, which holds no value, prints nothing on standard
  output and exits non-zero.
- The statement must start the CLI only with the overlay the door printed, in
  `env`, and must not start it when the door fails or prints nothing. The
  bundled `wsl-grok-build` statement does this; keep that part when you write
  your own.
- A run of the argv that opens no window -- a registration, a listing, a wake,
  a model listing -- has no door: there `{daemon}` becomes `-`, and the
  statement must start the CLI without calling the door.

`{daemon}` is accepted in `[command]` only as a whole element. Until the
window's overlay is made, its credentials do not speak for it: its status
reports, its deliveries and its bridge as the window are refused
(`launch_overlay_pending`), and the daemon's log and the bridge's
`identity_warning` say why. A statement that drops the door, or starts the
CLI without the overlay, leaves the window's credentials in its tools'
shells, and the window then never reports or takes part in delivery: the
daemon does not take the credentials for the window. A tool that calls the
door itself, with the credentials it can read, speaks for the window as any
process holding them does (see [Credentials](#credentials)).

## MCP injection

A profile's optional `[mcp]` table tells the daemon how to point the CLI it
starts at yagura's own MCP bridge, `yagura-mcp`, so a window opened from the
profile can call yagura's MCP tools without anything being registered in
that CLI (see [docs/mcp-setup.md](../docs/mcp-setup.md#windows-yagura-opens)).
A profile without the table gets no injection: that is how a profile says
its CLI has no way to be handed an MCP server at launch (`shell` is one).
`muse-code` has none on Windows: Muse Code's Windows launcher cannot carry the
JSON a launch would pass, so there that profile reaches yagura through its
registration instead (see [MCP registration](#mcp-registration)); on macOS
and Linux it passes its server at every launch, as `wsl-muse-code` does. Nor do `grok-build` and
`wsl-grok-build`: Grok Build takes MCP servers only from the settings files
it reads, with no launch argument that adds one (see
[Configuring Grok Build](../docs/mcp-setup.md#configuring-grok-build)).

```toml
# Claude Code on Windows: the server definition goes into a settings file
[mcp]
config_file = '{"mcpServers":{"{server}":{"command":"${YAGURA_MCP_BRIDGE}","args":["--profile","claude-code"]}}}'
args = ["--mcp-config", "{mcp_config_file}"]

# Codex CLI on Windows: -c overrides written as TOML literal strings
[mcp]
args = [
  "-c", "mcp_servers.{server}.command={bridge_toml}",
  "-c", "mcp_servers.{server}.args=['--profile','codex-cli']",
  "-c", "mcp_servers.{server}.env_vars={env_names_toml}",
  "-c", "mcp_servers.{server}.tool_timeout_sec=86400",
]
```

Each bridge the bundled tables start is passed `--profile <id>`, the id of
the profile it is started for: the window accepts a bridge as itself only
when it declares the window's own profile (see [Credentials](#credentials)).
Pass it in a profile of your own too.

`[credentials]`, `[mcp]` and `[hooks]` may each be written once, or per
operating system with the keys `[command]` uses: a table whose every key is
`windows`, `macos`, `linux` or `default` and holds a table of its own
(`[mcp.linux]`, say) is chosen the way an argv is (see
[OS-specific `[command]` selection](#os-specific-command-selection)). The
bundled `muse-code` writes them per operating system: nothing on Windows,
the launch form on macOS and Linux.

The table takes four keys, and any other key excludes the profile:

- `args` (required): argv elements appended to the launch, after the
  profile's own argv and its launch options.
- `config_file` (optional): the content of a settings file for the CLI to
  read, written by the daemon as given except that `{server}` is replaced
  by the server name (see the table below) -- no other placeholder is
  substituted inside it, so JSON braces and `${NAME}` stay as written.
- `config_dir` (optional): a table of file name to content, for a CLI that
  takes its settings only as a directory of files. The daemon writes a
  directory holding exactly these files, each content treated as
  `config_file`'s is. A file name is one plain name: ASCII letters, digits,
  `.`, `_` and `-` only, not starting or ending with `.`, without `..`, and
  not a Windows device name (`con`, `nul`, `com1` and so on). `config_file`
  and `config_dir` can be used together.
- `absent` (optional): `{ file = "<home-relative path>", pointer = "<JSON
  Pointer>" }`, an entry of the CLI's own JSON settings that, when it is
  there, takes the injection out of the launch. For a CLI that refuses to
  start when the user's own settings already define a server of the injected
  name (`pointer` may carry `{server}`). The file is read before each launch
  -- through [`[host_paths]`](#host-paths)'s `read` when the profile has one,
  directly otherwise -- within the same slots and 10-second limit as a path
  conversion. When the entry is there, or the file cannot be read in time,
  the window opens without the `[mcp]` injection and the daemon logs one
  warning; a missing file or entry keeps the injection. `wsl-muse-code`
  uses it.

```toml
# A CLI that reads its MCP servers from a directory
[mcp]
args = ["--config-dir", "{mcp_config_dir}"]

[mcp.config_dir]
"mcp.json" = '{"mcpServers":{"{server}":{"command":"${YAGURA_MCP_BRIDGE}","args":["--profile","my-cli"]}}}'
```

These placeholders are substituted inside `args` elements, always within an
element, so they can never add, split or reorder argv elements:

| placeholder | replaced by |
|---|---|
| `{server}` | the MCP server name the instance registers under: `yagura` for the default instance, `yagura-<instance>` for a named one (see [Instances](../docs/instances.md)); also substituted inside `config_file` and each `config_dir` file |
| `{bridge_toml}` | the bridge's absolute path as a TOML literal string, for example `'C:\path\to\yagura-mcp.exe'` |
| `{env_names_toml}` | the TOML literal-string array `['YAGURA_WINDOW_ID', 'YAGURA_STATUS_TOKEN', 'YAGURA_INSTANCE', 'YAGURA_MCP_BRIDGE']` |
| `{wslenv_toml}` | the TOML literal string `'YAGURA_WINDOW_ID:YAGURA_STATUS_TOKEN:YAGURA_INSTANCE'`, a `WSLENV` value naming the variables the bridge reads (the bundled `wsl-codex-cli` sets it as its server's `env.WSLENV`, because Codex does not pass `WSLENV` on to an MCP server, and without it the Windows bridge started from WSL sees none of them) |
| `{bridge_json}` | the bridge's absolute path as a JSON string, for a CLI that takes its server definition as JSON on the command line |
| `{env_refs}` | a JSON object naming, each as a reference to itself (`{"YAGURA_WINDOW_ID":"${YAGURA_WINDOW_ID}",...}`), the variables among `YAGURA_WINDOW_ID`, `YAGURA_STATUS_TOKEN`, `YAGURA_INSTANCE` and `WSLENV` that this window's child actually has; built when the window opens, so a variable the child lacks is never named. For a CLI that passes an MCP server only the variables its definition names and refuses a reference to one that is unset. Values never appear, only names |
| `{credentials_file}` | the path of the window's credentials file, for the hooks and the bridge to read the window's identity from; usable only in a profile whose `[credentials]` mode is `"launch"` (see [Credentials](#credentials)) |
| `{mcp_config_file}` | the path of the file the daemon wrote from `config_file`; usable only when the table has `config_file` |
| `{mcp_config_dir}` | the path of the directory the daemon wrote from `config_dir`; usable only when the table has `config_dir` |

An element with none of them passes through unchanged. `${NAME}` is not a
placeholder: it is left for the CLI to expand from its own environment,
which is how the bundled Claude Code tables name the bridge
(`${YAGURA_MCP_BRIDGE}`). The whole profile is excluded, with one warning
line naming the file, when `args` is missing, when an element carries any
other `{name}`-shaped token (ASCII letters, digits and `_` between braces),
when `{mcp_config_file}` is used without `config_file` or `{mcp_config_dir}`
without `config_dir`, or when `config_dir` is empty or has a key that is not
a plain file name.

What the daemon provides around the table:

- **The bridge.** At start-up the daemon looks for `yagura-mcp` next to its
  own executable (the installer ships both side by side). When there is none
  usable, it logs a warning and no window gets an injection.
- **The environment.** Every window's child gets `YAGURA_MCP_BRIDGE`, the
  bridge's absolute path, next to `YAGURA_WINDOW_ID` and
  `YAGURA_STATUS_TOKEN` (the last two unless the profile's credentials mode is
  `"launch"`). The token never appears in the injected argv or in a settings
  file: it is in the environment or in the window's credentials file.
- **The settings file.** `config_file` is written under the instance's
  state directory, in `mcp/`, as `mcp-<SHA-256 of the content>.json`. A file
  already there under that name is not written again.
- **The directory of settings files.** `config_dir` is written in the same `mcp/`
  folder as `mcp-<SHA-256>`, hashed over every file name and content in name
  order (no extension, so it never meets a settings file's name). The files
  are written into a temporary directory first and it is then renamed into
  place, so a CLI never sees a half-written directory. A directory already
  there under that name is not written again.

The injection applies to every launch from a profile -- `open_window` with
`profile`, a `send_handoff` that opens a new window from a `profile`,
`open_task_window`, and the GUI's New window dialog with a profile chosen --
and to none from a raw argv. It is built again for each launch and is not
recorded with the window, so a saved session never carries it.

The window still opens, without the injection and with a warning in the
daemon log, when the injection cannot be carried out:

- the bridge's path contains a `'` or a newline, which a TOML literal string
  cannot hold;
- the table has `config_file` or `config_dir` but no settings directory was
  resolved, or either of them cannot be written (the whole table is dropped);
- `argv[0]` resolves to a `.cmd` / `.bat` shim (see
  [`.cmd` / `.bat` shims](#cmd--bat-shims)) and a rendered element contains
  one of the characters the command interpreter would act on (`%` `&` `|`
  `<` `>` `^` `"`, or a newline). Unlike the profile's own argv, which is
  refused outright, the injection is dropped and the window opens without
  it.

The last rule is why the bundled tables look the way they do. npm installs
Claude Code and Codex CLI as shims, so the Windows `claude-code` profile
puts its JSON, which needs `"`, in a settings file, and `codex-cli` spells
its values as TOML literal strings, which need none. The WSL profiles start
`wsl.exe`, which is not a shim, so `wsl-claude-code` passes the same JSON
straight on the command line. The Copilot profiles follow the same split:
`copilot-cli` names its settings file with Copilot's `@` prefix, and
`wsl-copilot-cli` passes the JSON inline. `wsl-muse-code` passes its JSON
inline too, with `{bridge_json}` and `{env_refs}` in it.

Where a CLI already has a server of the injected name configured -- `yagura`,
or `yagura-<instance>` for a named instance, the name Register in the GUI
uses -- the bundled tables take over for a window yagura opens. Claude Code
starts the `--mcp-config` definition instead of a same-named one from a
project's `.mcp.json`. Codex CLI merges `-c` overrides key by key, so keys
of an existing `[mcp_servers.<name>]` table that the injection does not set
stay in effect. A profile of your own that spells `yagura` instead of
`{server}` still works, but under a named instance its window then carries
two servers, the registered one and the injected one. The bundled Codex tables set `tool_timeout_sec` to a day: Codex's
own 60-second default would otherwise end a `wait_for_status`,
`wait_for_report` or `send_handoff` call that is still waiting on the daemon.
Copilot CLI lays `--additional-mcp-config` over its own configuration, the
last definition of a name winning. The bundled Copilot tables set `timeout`
to a day, in milliseconds: Copilot's own 180-second default would end the
same calls. Muse Code refuses to start when a `-c` definition names a server
its settings already define, which is why `wsl-muse-code` has `absent`; and
its `-c` takes no `tool_timeout_sec`, which is why that table sets none (see
[Configuring Muse Code CLI](../docs/mcp-setup.md#configuring-muse-code-cli)).

## Hooks injection

A profile's optional `[hooks]` table hands the launched CLI the hooks that
make it report its turn boundaries to the daemon with
`yagura-daemon --emit-status` (what the reports do is in
[Structured sources](../crates/yagura-daemon/detection/README.md#structured-sources---emit-status)).
The same hooks carry the doors a CLI reads its inbox through,
`yagura-daemon --deliver-context`, `--deliver-take`, `--deliver-wait` and
`--report-session` (see [Delivery](#delivery)). A hook can instead call
`yagura-daemon --hook <profile-id> <Event>`, which does whatever the
profile's [`[hook_events]`](#hook-events) table says for that event.
A door speaks for the window only while it runs in the window's process
tree, so a hook that runs after the window's command has ended, or that is
started so that it leaves the tree, is refused (see [Credentials](#credentials)).
It follows the `[mcp]` rules above -- the same `args`, `config_file` and
`config_dir` keys, the same settings directory, argv order and drop rules --
with these differences:

- The placeholders are `{hooks_config_file}`, the path of the file written
  from `config_file` (usable only when the table has `config_file`), and
  `{hooks_config_dir}`, the path of the directory written from `config_dir`
  (usable only when the table has `config_dir`). The file is named
  `hooks-<SHA-256 of the content>.json` and the directory `hooks-<SHA-256>`.
  Nothing is substituted inside either: `{server}` belongs to `[mcp]`.
- It needs no bridge: a profile's hooks are injected whether or not
  `yagura-mcp` was found.
- In a profile whose credentials mode is `"launch"`, each door's command
  carries `--credentials '{credentials_file}'` (see [Credentials](#credentials)).
- In a profile whose credentials mode is `"launch"`, it may also carry
  `answers`, texts its hooks print without the daemon (see
  [Answers a hook prints without the daemon](#answers-a-hook-prints-without-the-daemon)).
- Its elements are appended after the `[mcp]` ones. When `argv[0]` resolves
  to a `.cmd` / `.bat` shim, each table is judged on its own: a `[hooks]`
  element with a character the command interpreter would act on drops only
  the hooks.

```toml
# Claude Code on Windows: hooks go into a settings file
[hooks]
config_file = '{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"yagura-daemon --emit-status waiting_input --source claude-code"}]}]}}'
args = ["--settings", "{hooks_config_file}"]

# Codex CLI: -c overrides whose values are TOML literal strings, free of `"`
[hooks]
args = [
  "-c", "hooks.Stop=[{hooks=[{type='command',command='yagura-daemon --hook codex-cli Stop'}]}]",
]

[hook_events]
Stop = { status = "waiting_input" }

# A CLI that takes its hooks only as a directory of files
[hooks]
args = ["--plugin-dir", "{hooks_config_dir}"]

[hooks.config_dir]
"plugin.json" = '{"name":"yagura-status"}'
"hooks.json" = '{"hooks":{"Stop":[{"type":"command","command":"yagura-daemon --emit-status waiting_input --source my-cli"}]}}'
```

**The daemon's report folder.** A hook names the daemon as `yagura-daemon`
with no path. The daemon keeps its own executable (a hard link where the file
system allows one, a copy otherwise) as `yagura-daemon` -- `yagura-daemon.exe`
on Windows -- in `bin` under the instance's state directory, replacing what an
earlier start left there, and puts that folder in front of every window's
`PATH` whenever the folder exists and is safe, whether or not the copy is in it
yet: a hook resolves the name when it runs. The folder holds that one file and
nothing else; the installation folder is not used, because it also holds files
(an uninstaller) a shell in a window must not find by name.

The daemon places the copy at start-up. When that is refused, it tries again
when a window opens, when the MCP registrations are listed or changed, and
when a window's hook or MCP bridge reaches it with credentials the daemon
accepts (a request that fails authentication starts nothing); a request that
arrives while an attempt is running uses that attempt's result instead of
starting another.
A failed attempt logs a warning naming the step and the operating
system's error; one that fails for the same reason as the last warning is
logged at debug level only, and the next different reason warns again. While
the copy is not in place, a hook finds the copy an earlier version left, or
falls through to the next folder on `PATH` and, when none has the name, fails
as the CLI reports it; a profile whose `[command]`
runs `{daemon}` does not open a window; and registering or updating a CLI
whose entries name the daemon is refused (`invalid_state`, "the daemon's copy
for hooks is not in place yet; try again"). When the folder itself cannot be
made (a file is in its place, or on Unix a symbolic link is on the way),
windows open with `PATH` unchanged until it can be. An installer update and a
daemon placing its copy take turns through `bin.lock` beside the folder; an
update that cannot take the lock goes on without that instance's lock. A
profile's own `[env]` `PATH` replaces the one the daemon builds. A WSL profile's hooks run inside the distribution, where the
bare name is not resolved, so they call `yagura-daemon.exe`.

**A hook that depends on registration.** When the profile's
`[mcp_registration]` owns settings-file entries (a `toml_set.entries`, or a
`json_entry`; see [MCP registration](#mcp-registration)), the daemon reads them
back each time a window opens and injects the `[hooks]` table only while every
one is in place, after writing out-of-date ones again while the instance is
still registered (see "Out-of-date entries" under
[MCP registration](#mcp-registration)). This is how the bundled Codex profiles work: Codex runs a
hook given with `-c` only once its trust is recorded in `~/.codex/config.toml`,
and the key that records it carries characters a shim refuses, so
registration writes the trust and the launch injects the hooks. A profile with
no `[hooks]` table but a `json_entry` -- Grok Build, which reads hooks only
from its own files, and `muse-code`, whose hooks live in
the managed hooks file its registration writes -- injects nothing; the entry
is the hook.

**Which windows expect reports.** A window whose `[hooks]` elements were
actually appended to its launch, and a window whose profile's `json_entry` was
in place when it opened, expect their CLI to report. Such a window is marked
in the GUI when no report arrives (see
[When reports are missing](../crates/yagura-daemon/detection/README.md#when-reports-are-missing)).
A table that was dropped on the way -- no settings directory, settings that
could not be written, a shim, entries not in place -- expects nothing, and
its window takes no part in [delivery](#delivery) either.

The bundled profiles map these events (the versions are those the profiles
were checked with):

| Profiles | `running` | `waiting_approval` | `waiting_input` |
| --- | --- | --- | --- |
| `claude-code`, `wsl-claude-code` (Claude Code 2.1.285; `PostToolUseFailure` and `PermissionDenied` from its documentation) | `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `PermissionDenied` | `PermissionRequest` | `Stop`, `StopFailure` |
| `codex-cli` (Codex CLI 0.159.2), `wsl-codex-cli` (0.158.0) | `UserPromptSubmit`, `PreToolUse`, `PostToolUse` | `PermissionRequest` | `Stop`, `Interrupt` |
| `copilot-cli`, `wsl-copilot-cli` (GitHub Copilot CLI 1.0.101) | `userPromptSubmitted`, `preToolUse`, `postToolUse`, `postToolUseFailure` | -- | `agentStop` |
| `muse-code` (through `json_entry` on Windows), `wsl-muse-code` (Muse Code 1.4.12) | `UserPromptSubmit` | `PermissionRequest` | `Stop`, `StopFailure`, `Interrupt` |
| `grok-build`, `wsl-grok-build` (Grok Build 1.0.70, through `json_entry`) | `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `PostToolUseFailure` | `Notification` (`permission_prompt`) | `Stop`, `StopFailure`, `StopCancelled` |

Every bundled profile's hooks above call `--hook`, and its `[hook_events]`
table says which event reports, delivers, hands a block over or records the
session (see [Hook events](#hook-events)); Claude Code's start-up context,
background wait and answers call `--deliver-context`, `--deliver-wait` and
`--print-answer` directly. Grok Build hands the model a hook's output only
from the tool-call hooks and a stop's block, so the Grok Build entry takes the
inbox after each tool call (`PostToolUse`, `PostToolUseFailure`) and at the
end of a turn, and has no session-start door; the room's introduction goes in
at launch instead (`launch_context`, see [Delivery](#delivery)).

A CLI that runs the same hooks in its subagents' sessions marks their input,
and the profile's top-level `subagent_pointer` names where (see
[Hook events](#hook-events)). The other doors take such a pointer as
`--skip-if <JSON Pointer>` (starting with `/`): when the JSON the CLI writes
to the hook's standard input has a value other than `null` there, the door
does only what a subagent's hook does -- `--emit-status running` and
`--emit-status waiting_approval` still report, and every other door and
status does nothing and exits 0. The pointer is the profile's data; the
daemon knows no CLI's field. Every door reads its standard input to the end,
so the CLI's write to it does not fail; inside a window, a door that has
answered waits at most 2 seconds more for a CLI that keeps its standard input
open.

Copilot CLI takes launch-time hooks only from a plugin directory
(`--plugin-dir`), so the Copilot profiles write one with `config_dir`: a
`plugin.json` that names the plugin and a `hooks.json` beside it. Copilot
loads it once the folder is trusted and runs `sessionStart` -- the
start-up context door -- when the first prompt is sent, not when the window
opens. An interrupted turn runs no hook, and an approval prompt is read
from the screen only.

`wsl-claude-code` passes the JSON on the command line, since the Windows path
of a settings file is unreadable from inside WSL. Changing a Codex hook --
its command or another of its attributes -- changes the hash Codex trusts it
by, so the matching `toml_set.entries` value has to be taken again (see
[MCP registration](#mcp-registration)). A `--hook` command stays the same
from release to release, so only a change of the other attributes, or of the
profile's id, calls for that.

### Hooks that run outside a window

A hook a registration writes into the user's own settings runs in every
session of that CLI, inside a window or not. Outside a window the `bin`
folder is not on `PATH`, so a bare `yagura-daemon` is not found and the CLI
reports a failed hook on every turn. The bundled `muse-code` hooks therefore
check for the window in the shell before they start the daemon, and do
nothing outside one:

| Host | Command form (`%COMSPEC% /C`) |
| --- | --- |
| Windows (`by_os.windows`) | `if defined YAGURA_WINDOW_ID (set NoDefaultCurrentDirectoryInExePath=1& yagura-daemon --hook muse-code UserPromptSubmit)` |

The check only tests whether the variable is set and non-empty; its value is not expanded
into the command. On Windows the same command also sets
`NoDefaultCurrentDirectoryInExePath` before `yagura-daemon` is looked up, so
`cmd` does not run a `yagura-daemon.bat` or `.exe` from the session's working
folder ahead of the one on `PATH`; it applies whether yagura or the user
started that Muse. The door itself still does nothing outside a
window, which covers a hook written by hand without the check. On macOS and
Linux, and in `wsl-muse-code`, the hooks file is passed with each launch and
read only by that window's CLI, so its commands carry no check.

A CLI whose hook can name a program and its arguments apart, with no shell
in between, takes a second form: the hook runs `{daemon}`, the absolute path
of the daemon's copy, directly. The bundled Grok Build hooks are written this
way, since Grok Build runs a hook with `args` as one program and starts no
shell, while the shell it would otherwise use differs from machine to
machine:

```toml
UserPromptSubmit = [{ hooks = [{ type = "command", command = "{daemon}", args = ["--for-instance", "{server}", "--hook", "grok-build", "UserPromptSubmit"], timeout = 10 }] }]
```

Nothing in the hook checks for the window: the door does. Outside a window
-- neither the environment pair nor a `--credentials` file naming a window --
a door does not interpret its other arguments at all: it reads its standard input to the end
and exits 0 without printing anything. So a copy of the daemon older than the
hook, which does not know an argument such as `--hook`, stays silent there
too. Inside a window, a copy that cannot read the command line also reads its
standard input to the end and exits 0, logging a warning that names the flag
it did not know; a copy from 0.3.0 or earlier refuses it there instead (see
[Structured sources](../crates/yagura-daemon/detection/README.md#structured-sources---emit-status)). The path needs no `PATH` lookup and no search of the working folder,
and under WSL `[host_paths]` turns it into the `/mnt/...` path the
distribution starts the Windows executable from. The same rule as for any
`{daemon}` applies: a path holding whitespace is written by its 8.3 short
name on Windows, and is otherwise not written at all.

### Hooks of other instances

A hook that registration writes into the CLI's own settings runs in every
session of that CLI, once for each instance registered there -- including
inside another instance's window, where it would reach that window's daemon.
So a registration that writes hooks of its own for each instance (an entry
keyed by `{server}`, or a file named by it) passes `--for-instance {server}`
to every door it runs, right after `{daemon}`, as the bundled Grok Build
hooks do. Inside a window a door whose `--for-instance` is not
the window's own instance does nothing, like a door outside a window (see
[Structured sources](../crates/yagura-daemon/detection/README.md#structured-sources---emit-status)).
Hooks passed with a launch, or one file all instances share, run only once
and need no `--for-instance`.

### Answers a hook prints without the daemon

A `[hooks]` table may carry `answers`: hook event names, each with the text
a hook of that event is to print. Only a profile whose
[credentials](#credentials) mode is `"launch"` may have them, and only in
`[hooks]` (an `[mcp]` table cannot); a key follows the event-name rule of
[Hook events](#hook-events).

```toml
[hooks.answers]
SessionStart = '{"hookSpecificOutput":{"hookEventName":"SessionStart","watchPaths":{wake_paths}}}'
CwdChanged = '{"hookSpecificOutput":{"hookEventName":"CwdChanged","watchPaths":{wake_paths}}}'
```

When a window opens, the daemon writes each answer beside the window's
credentials file, as `answer-<Event>`, and the hook prints it with
`yagura-daemon --credentials '{credentials_file}' --print-answer <Event>`. That
door does not connect to the daemon, so it answers while no daemon runs, and
prints nothing when there is no such answer. The one placeholder an answer
may name is `{wake_paths}`, replaced in one pass by the JSON array of the
paths the window's CLI is to watch -- today one, its [wake file](#delivery).
A window with no wake file (its hooks were left out, or the place for the
file could not be found) gets no answer that names `{wake_paths}`, so its
door prints nothing. An answer larger than 64 KiB is not written.

The bundled Claude Code profiles use them to hand Claude Code the wake file
to watch, at session start and again on each change of directory, with a
`FileChanged` hook matched on `yagura_wake` that registers the wait again (see
[Delivery](#delivery)). A file of your own that lays another `[hooks]`
`config_file` or `args` over a bundled Claude Code profile must keep the three
hooks that go together -- `SessionStart`'s and `CwdChanged`'s
`--print-answer`, and `FileChanged`'s `--deliver-wait` -- and `answers` in
step with each other, or the CLI is never told, or never acts on, the file.

## Hook events

A profile's optional `[hook_events]` table says what the daemon does when a
hook calls `yagura-daemon --hook <profile-id> <Event>` with the profile's id.
The table is data: the daemon never branches on which CLI a profile is for.

```toml
subagent_pointer = "/agentId"   # top level, before the first table

[hook_events]
sessionStart = { deliver = "context" }
userPromptSubmitted = { status = "running" }
preToolUse = { status = "running", says = ["{/toolName}: {/toolArgs/command}", "{/toolName}"] }
postToolUse = { status = "running", deliver = "take" }
agentStop = { status = "waiting_input", deliver = "block", when = { "/stop_hook_active" = false } }
```

Each key is an event name, matching `[A-Za-z0-9_-]{1,64}`: the name the
hook passes after the profile's id, usually the CLI's own name for the event.
Each value is a table of these keys:

| Key | Meaning |
| --- | --- |
| `status` | The status to report for the window, one of the seven statuses, as `--emit-status` reports it (see [What a report means](../crates/yagura-daemon/detection/README.md#what-a-report-means)) |
| `deliver` | `"context"`: print the room's introduction and what waits in the inbox, as `--deliver-context` does. `"take"`: print what waits and take it out of the inbox, as `--deliver-take` does. `"block"`: hand everything waiting over in one block of the event's answer -- for a stop event whose block makes the CLI go on with it (see below) |
| `session` | A JSON Pointer to the CLI's session identifier in the hook's input, recorded as `--report-session` records it |
| `transcript` | A JSON Pointer to the place of the file the CLI keeps the conversation's transcript in, in the hook's input (see [Where the transcript is](#where-the-transcript-is)). An event without it is asked for no place |
| `when` | A table of JSON Pointers to the values the hook's input must hold for `deliver` to hand anything over: a string, an integer or a boolean each. Only when every one is equal does the event deliver. In an event without `deliver`, it is the condition of `status` instead, with what the CLI says with it. A pointer the input has no value at counts as not equal. Needs `deliver` or `status` |
| `says` | An array of line templates: what the CLI says with `status`, for the GUI (see [What a window asks or does](#what-a-window-asks-or-does)). Needs `status` to be `running`, `waiting_approval` or `waiting_input` |
| `question` | A table like `when`'s: the values that say the CLI puts a question to the user rather than asking for a permission, when every one is equal (see [A question or a permission](#a-question-or-a-permission)). It changes only the word the GUI shows, never the status. Needs `status` to be `running` or `waiting_approval` |

They run in a fixed order: `session`, `transcript`, then the window's turn (an
[`[interrupt]`](#interrupt) hook form's start or end), then `status`, then a
stop when the event is one an AI's interrupt is answered at (in place of
`deliver`), then `deliver`. An event needs at least one of `status`,
`deliver`, `session` and `transcript`, unless `[interrupt]` names it as a stop
event, which may then be written `Event = {}`. A pointer starts with `/` and has at most
256 characters. An unknown key, or a value of the wrong type or outside its
domain, fails the table, and the profile is left out of the listing with a
warning.

**A block.** `deliver = "block"` is for the event a CLI runs when its turn
stops and whose answer can make it go on: what waits is handed over in one
block, in the form [`[delivery.output]`](#delivery)'s `block` gives, and the
CLI continues the same session with it. The door answers at once, never
waits, and answers whatever the window's status. The event's `status` is
recorded where the door ends: at once when there is nothing to hand over, or
when `when` does not hold; `running` once the door says it printed the block;
and the event's own when the door ends without saying so and no other status
was reported since it began. Use `when` to hand a block over once per stop:
the bundled profiles hand one over only at a stop that is not itself the
continuation of a block (`stop_hook_active` false), so a block never keeps a
CLI going block after block. A block is started by the CLI's own stop hook,
not by the screen, so it is answered even while the window's status is
`unknown`; the daemon's own ways of pushing text (answering a wait, a wake
command) still never run for an `unknown` window. The door compares `when`
itself and sends the daemon only whether each pointer matched.

**Telling a subagent's hook apart.** A CLI that runs the same hooks in its
subagents' sessions marks their input. The top-level `subagent_pointer` names
where: a JSON Pointer at which a subagent's hook input has a value other than
`null` and the main session's has none, on every event. It is read only with
a `[hook_events]` table (without one it is ignored, with a warning). What a
subagent's hook does is yagura's decision, made once for every profile:

| What a hook does | The main session's hook | A subagent's hook |
| --- | --- | --- |
| report `running` or `waiting_approval` | yes | yes: a subagent's work is the window's work, a background subagent's included |
| report any other status (`waiting_input`, ...) | yes | no: a subagent's end is not the end of the window's turn |
| record the session | yes | no |
| record where the transcript is | yes | no: it names the subagent's own conversation, or may |
| hand over the inbox (`context`, `take`, `wait`, `block`) | yes | no: it prints nothing and exits 0 |
| start or end the window's turn (`[interrupt]`) | yes | no |
| answer a stop (`[interrupt]`) | yes | yes: a subagent works in the window's turn, so it stops with it |

So a subagent running in the background reports `running` for the window
while it works. A profile without `subagent_pointer` takes every hook for the
main session's, and its author must not declare an effect that only the main
session may have -- a status other than `running` and `waiting_approval`, a
session, a transcript, a delivery -- on an event the CLI also runs in a subagent's session
(`PreToolUse`, `PostToolUse` and `PostToolBatch`, for example), and must not
let a stop end the turn (see [Interrupt](#interrupt)). The bundled profiles
name `/agent_id` (Claude Code, Codex CLI), `/agentId` (GitHub Copilot CLI) and
`/subagentType` (Grok Build); Muse Code tells no subagent's hook apart, so
its profiles name none.

An earlier per-event `skip_if` is read as `subagent_pointer` when every event
that writes it writes the same pointer, with a warning naming
`subagent_pointer`; it is ignored, with a warning, when `subagent_pointer` is
given too. Pointers that differ from event to event fail the table, and the
warning asks for one `subagent_pointer` instead.

**Which profile is read.** The daemon reads the profile the hook names --
the shipped one with your own file laid over it, like any other read -- each
time the hook runs, not the profile the window was opened from. A change to
your file therefore applies from the next hook on. Text is printed in that
profile's [`[delivery]`](#delivery) `output` form and within its `max_bytes`;
a profile without `[delivery]` prints in the window's own form. A profile the
daemon cannot read or would not list, or one with no such event, does
nothing: the hook prints nothing, exits 0, and the daemon logs a warning.
In a window opened from a launch profile that gives its CLI hooks (a
`[hooks]` table, or hook entries its registration writes), a hook that names
another profile's id does nothing: the hooks of a CLI nested in the window
are not the window's. A plain shell window, and one opened from a raw
command, run whichever profile a hook names, so a CLI you start inside one
reports for it.

**What leaves the hook.** The door reads the hook's input itself and sends
the daemon only what the event asks for: whether the `subagent_pointer` holds
a value, whether each `when` and `question` pointer matched, the session identifier when
it has the shape of one, the transcript's place when it is one
[yagura keeps](#where-the-transcript-is), the strings `says` names, each cut to one line, and
whether the values it requires are there.
Nothing else of the input reaches the daemon. Like
the other doors, `--hook` does nothing outside a window and takes
`--for-instance` and `--credentials`; it takes no `--skip-if`, since the
pointers are the profile's.

**When to use it.** A hook that stays in the CLI's own settings after a
window ends -- written there by a registration, or trusted by a hash the CLI
records over its command -- calls `--hook`, so its text does not change from
release to release and a later release can change what it does without
anyone writing the entry again. Every bundled profile's status hooks call
it; Claude Code's start-up, wait and answer hooks call the other doors
directly, since they are passed with every launch.

### Where the transcript is

With `transcript`, the daemon remembers for a window which file its CLI keeps
the transcript of the conversation in. It only remembers the place: it never
opens, reads or writes the file.

```toml
[hook_events]
UserPromptSubmit = { status = "running", transcript = "/transcript_path" }
```

- It is taken from the hooks of the main session only, and only from a hook
  that runs in the window's own process tree, like everything a hook reports.
- It is kept when it is an absolute path: from `/`, or from a drive of Windows
  (`C:\`, `C:/`, `\\?\C:\`). One written as a network share (`\\server\`) or a
  device, and one with a `..` part, is not.
  A kept one has at most 4096 bytes, and no control character, no character that changes
  the direction of text and no invisible one. Any other value is not kept, and
  never cut to fit; the rest of the hook does its work all the same.
- It is kept as the CLI wrote it. The CLI of a WSL profile names a Linux path,
  which is not turned into a Windows one; the two are told apart by their form.
- A hook that names another file, after the conversation was changed, takes
  the earlier one's place. A hook that names none, or `null`, leaves it: after
  the user changed the conversation, the place stays the earlier one's until the
  next hook that names one.
- It lasts across a restart of the daemon while the window runs, and goes when
  the daemon forgets the window.
- The window list tells the GUI only whether the place is known
  (`transcript_known`) and whether the CLI is one that names it at all
  (`transcript_expected`). The place itself is told to the user's own screen
  alone, when the user continues the window's work in another CLI (see
  [How the daemon delivers text](../docs/mcp-setup.md#how-the-daemon-delivers-text)).
  It is in no window list, no status notice, no answer of an MCP tool and no
  log.

The top-level `transcript_folders` (optional) names the folders the CLI usually
keeps these files in, each relative to the home folder of where the CLI runs,
by plain names with `/` between them: no root, no drive, no `.` or `..`. Before
the user hands a transcript to another CLI, one that is in none of them, links
followed, is pointed out, and so is one in a folder of these that is itself
reached by a link below the home folder. Without the key nothing is pointed
out. Any other value leaves the profile out of the listing with a warning.

Name it only on an event whose input was seen, or is documented, to carry it,
and, when the CLI has subagents, one whose input also tells theirs apart:

| Profile | Events | Pointer |
| --- | --- | --- |
| `claude-code` | `UserPromptSubmit`, `Stop` | `/transcript_path` |
| `codex-cli` | `UserPromptSubmit`; the inputs of its `SessionStart` and `Stop` tell no sub-agent apart | `/transcript_path` |
| `copilot-cli` | `agentStop`, so it is known from the end of the first turn on | `/transcriptPath` |
| `grok-build` | `UserPromptSubmit`, `Stop`; the first prompt of a new conversation names none, so it is known from the end of the first turn on | `/transcript_path` |
| `muse-code` | none: its hooks are given no such place | -- |

Each `wsl-` profile names the same as its counterpart.

### What a window asks or does

The GUI is told since when each window has its current status, and one line
about it: what the CLI asks for while it waits, or what it does while it runs.
The line is only ever text the CLI put in its hook's input, picked by the
event's `says`:

```toml
[hook_events]
PermissionRequest = { status = "waiting_approval", says = ["{/tool_name}: {/tool_input/command}", "{/tool_name}"] }
```

- Each `{...}` holds a JSON Pointer to a string of the hook's input. The first
  template whose values are all there gives the line; when none is complete,
  there is no line. A template names at least one string, so a line is never
  the profile's own words.
- `{?/pointer}` adds nothing to the line and only requires a value there. A
  template that begins with `{?/questions/1}` is used only when there is a
  second question.
- The line is folded into one and cut to 200 characters, ending in `…` when it
  was longer. An event has at most 16 templates of at most 512 characters.
- With `status = "running"` the line is what the CLI does; with
  `waiting_approval` or `waiting_input` it is what the CLI asks.
- It is shown only while the window has the status it was said with. What the
  CLI does is told until its next report; a report without a line takes it
  away. What it asks is told until the window leaves the status, the next
  question takes its place, or you type and the screen then shows something
  else: a tool that runs beside it, or a subagent, reports on its own and does
  not end it. When one of those reports after the question's hook and before
  its dialog shows, the question has no line. A tool of Claude Code that a deny
  rule or another `PreToolUse` hook stops has no hook at its end, so it is told
  until the next report. A window without a line is reported as having none,
  never with a guess read from the screen.
- When several agents of one window ask at once, the line is the question asked
  last. Their hooks do not say which dialog shows.
- It can hold what the CLI was asked to run or read, so it goes to the GUI
  only: the MCP tools do not hand it to other windows, and it is not logged or
  stored.

What the bundled profiles give, each with its `wsl-` variant. The names of the
input's fields come from the pages linked and were not checked with a running
CLI; an input that names them otherwise gives the tool's name alone, or no
line:

| Profile | What it asks | What it does | Read from |
| --- | --- | --- | --- |
| `claude-code` | the question it puts to you when it is the only one, or the tool it wants to use with its command, file, pattern, URL, query or description. Of several questions in one dialog only the tool's name, since nothing says which one shows | the tool it uses, with the same | [`PermissionRequest`, `PreToolUse`](https://code.claude.com/docs/en/hooks) |
| `codex-cli` | the tool it wants to use, with its command or description | the tool it uses, with its command | [`PermissionRequest`, `PreToolUse`](https://learn.chatgpt.com/docs/hooks) |
| `copilot-cli` | none: an approval is read from the screen, and the hook of a question runs before its dialog | the tool it uses, and its command if the arguments are an object with `command`; the page does not say what they are | [`preToolUse`](https://docs.github.com/en/copilot/reference/hooks-configuration) |
| `grok-build` | none: its notification does not name what it asks, and the hook of a question runs before its dialog | the tool it uses, and its command if `toolInput` has it as `command`; the page names `toolInput` but not what is in it | [`PreToolUse`](https://docs.grok.com/build/features/hooks) |
| `muse-code` | the tool it wants to use, and its command, if the hook's input has them as `tool_name` and `tool_input.command`; its vendor does not document the input, so this is not confirmed. None for a question: its notification does not have the question's text | none: no hook of the profile runs before a tool | `PermissionRequest` |

There is no line in a shell window, in one opened from a raw command, or in
any window between a tool's end and the next tool, or after a turn's end. A
CLI's last message is not used: nothing in it says whether it is a question.

Two times come with it, both by the daemon's clock: when the window entered its
status, and when what the line tells began, which is later when one question
follows another. Without a line, the second is when there was last known to be
none. Both stay the same when the GUI is closed and opened again.

Neither the times nor the line are carried over what the daemon cannot see
across. A window that is `unknown` for a moment, because its screen was lost
for example, and a window that a restarted daemon takes back start again: a
question that is still open has no line and counts from then, until the CLI
asks the next one.

### A question or a permission

A CLI that asks for a permission and one that puts a question to you both make
the window `waiting_approval`. The GUI says **Needs approval** for that status,
and **Needs answer** when the CLI's own hook said that it is a question, which
the event's `question` tells:

```toml
[hook_events]
PermissionRequest = { status = "waiting_approval", question = { "/tool_name" = "AskUserQuestion" } }
```

- The status stays `waiting_approval`, so detection, `wait_for_status`,
  delivery and the approval gates work the same for both.
- With `status = "waiting_approval"` it is about the wait the event reports.
- With `status = "running"` it is about the wait that follows: some CLIs run
  the hook before the dialog shows, and none for the dialog itself. It is
  dropped when the CLI reports anything else before the dialog, when the window
  gets any status but `running` first, or when no dialog has shown 10 seconds
  later, because a CLI can also refuse the question after the hook ran. A wait
  that was there before the hook keeps its word. A second question
  that follows the first without the window leaving the wait is such a case: it
  reads **Needs approval** once the first is seen to go.
- A question told with `status = "waiting_approval"` while a permission asked
  for before it is still open, by another agent of the same window for example,
  reads **Needs approval** until the daemon sees that permission go. One told
  with `running` meanwhile leaves that wait as it is.
- While the screen shows a dialog that the detection definition says asks for a
  permission (see [Dialogs that ask for a
  permission](../crates/yagura-daemon/detection/README.md#dialogs-that-ask-for-a-permission)),
  the window reads **Needs approval** whatever a hook told. Once the question's
  dialog takes its place, it reads **Needs answer** if what the hook told of the
  question still holds: a later report, such as the one a CLI makes for the
  permission itself, can have replaced it. GitHub Copilot CLI can ask for a tool
  and put a question in one reply: it runs the hooks of both, in an order of its
  own, then shows the permission, and the question after it. The question reads
  **Needs approval** too when its hook runs before the tool's, because the
  second hook counts as a report that came before the dialog, and when the
  window is `running` between the two dialogs.
- It ends with its wait, and like the line above it is not carried over what
  the daemon cannot see across. A wait no hook told of, such as a folder trust
  prompt, reads **Needs approval**, also right after a question. Nothing is
  guessed from the screen.
- An event without `question`, in a profile of your own for example, always
  gives **Needs approval**.
- A desktop notification keeps the words of when it was shown.

Which hooks each CLI runs, measured on Windows on 2026-12-30:

| CLI | When it asks for a permission | When it puts a question |
| --- | --- | --- |
| Claude Code 2.1.358 | `PermissionRequest` (`tool_name` is the tool; `ExitPlanMode` for the approval of a plan) | `PermissionRequest` (`tool_name` is `AskUserQuestion`) |
| Codex CLI 0.180.0 | `PermissionRequest` | `PreToolUse` (`tool_name` is `request_user_input`), and no `PermissionRequest`. In a mode without that tool `PreToolUse` runs too, and the question is refused |
| GitHub Copilot CLI 1.0.129 | `permissionRequest`, and `notification` (`permission_prompt`) | `preToolUse` (`toolName` is `ask_user`), and `notification` (`elicitation_dialog`) |
| Grok Build 1.0.122 | `Notification` (`permission_prompt`) | `PreToolUse` (`toolName` is `ask_user_question`), and `Notification` (`elicitation_dialog`) |
| Muse Code 1.5.5 | `PermissionRequest` (also when the tool is allowed by itself), and `Notification` (`permission_prompt`) | `Notification` (`question_prompt`) only |

Muse Code's question tool needs choices. A question without any is an ordinary
reply that ends the turn, so its window reads as `waiting_input`.

Claude Code's `Notification` cannot tell the two apart: it is
`permission_prompt` for a question too. No hook of Claude Code runs at its
folder trust prompt.

Every bundled profile of these CLIs sets `question`, on the hook that runs
closest before its dialog: `PermissionRequest` for Claude Code, the event before
a tool for Codex CLI, GitHub Copilot CLI and Grok Build, and `Notification` for
Muse Code, whose `when` leaves every other kind of notification without effect:

```toml
[hook_events]
Notification = { status = "waiting_approval", when = { "/notification_type" = "question_prompt" }, question = { "/notification_type" = "question_prompt" } }
```

The `wsl-` variants name the same events and values. For GitHub Copilot CLI,
Grok Build and Muse Code that has not been checked with the CLIs running in
WSL. A Muse Code window on Windows whose hooks were registered before the
notification was among them reads **Needs approval** for a question; the
entries are written again when a window opens (see
[Out-of-date hook entries](../docs/mcp-setup.md#out-of-date-hook-entries)).

### Hook timeout

A profile's optional `[hook_timeout]` table records how many seconds the CLI
gives a hook command before cutting it off, so the daemon can tell a door how
long it has:

```toml
[hook_timeout]
default = 10                    # every hook not named below
doors = { wait = 86400 }        # a --deliver-context, --deliver-take or --deliver-wait hook
events = { Interrupt = 1 }      # a --hook <id> <Event> hook
```

Each time is a whole number of seconds from 1 to 4294967295. A hook text in
`[hooks]` or a registration's entries names the same time by placeholder --
`{hook_timeout}` for `default`, `{hook_timeout.doors.<door>}` and
`{hook_timeout.events.<event>}` -- so the time the CLI is given and the time
the door is told are one value; a placeholder whose time the table does not
give fails the profile. A string that is exactly one placeholder becomes the
number itself, so a JSON entry's `timeout` stays a number. A CLI that is given
no time keeps its own default, which the table may record for the door.

A window keeps the table as it was when the window opened, since its CLI was
given those times when it started: editing or removing the table later changes
what the next window is told, not an open one, and a window the daemon takes
back after a restart keeps its own. A door the table gives no time -- no key
for it and no `default`, or a window opened from no profile -- is not measured:
it prints what it was handed.

## Interrupt

A profile's optional `[interrupt]` table says how the user and an AI
interrupt the profile's CLI through [`interrupt_window`](../docs/mcp-setup.md#interrupt_window).
The user's own interrupt is the GUI's button, or any registered approver's;
every other caller's is an AI's.

```toml
[interrupt]
user_keys = ["ctrl_c"]          # required: the keys the user's interrupt writes
ai = "hook"                     # required: "keys", "hook" or "none"
# ai_keys = ["escape"]          # with ai = "keys" only: the keys an AI's writes

[interrupt.turn]                # with ai = "hook" only
starts = ["UserPromptSubmit"]   # the events that start the main session's turn
ends = ["Stop", "StopFailure"]  # the events that end it

[interrupt.stops.PreToolUse]    # with ai = "hook" only: one table per stop event
answer = '{"continue":false,"stopReason":{reason}}'
ends_turn = true
```

- **Keys** are words, not bytes: `escape` and `ctrl_c`. Each is written the
  way the same key pressed in the window would be, in the window's current
  input mode, as the GUI writes a key. A list must not be empty; another word
  fails the table.
- **`ai = "keys"`** writes `ai_keys`. Choose keys that stop the CLI's work
  without discarding what it keeps for the user -- a draft in its input line,
  the session -- since an AI's interrupt can arrive at any moment.
- **`ai = "hook"`** marks the window's open turn instead of writing anything:
  each event under `[interrupt.stops]` of that turn is answered with its
  `answer` until the turn ends. `[interrupt.turn]`'s `starts` and `ends` tell
  the daemon where the main session's turn begins and ends, and neither may
  be empty. An event may stand in only one of the three lists (`starts`,
  `ends`, `stops`), and every event in them must be in the profile's
  [`[hook_events]`](#hook-events); an event declared only to be stopped at
  may be written there as `Event = {}`. Either breaks the profile.
- **`answer`** is the JSON the stop event's hook prints. It must carry
  `{reason}` at least once, which is filled in with the daemon's reason as
  one JSON string (escaped the way `{text}` is), and must be JSON once filled
  in.
- **`ends_turn`** (required, `true` or `false`) says whether that answer,
  given to the main session, ends its turn: the tool does not run and the CLI
  waits for its user. Set it to `true` only for an event at which you have
  measured that the answer ends the turn without running the tool; the daemon
  then closes the turn there, so the turn's next request no longer counts as
  stopped. A profile without `subagent_pointer` may not set it (it fails the
  table): a subagent's stop could not be told apart from the main session's,
  and would end the window's turn.
- **A CLI that decides a batch of planned tool calls together** runs the hooks of the whole batch right after planning it, so an answer given at a stop event after that does not refuse the batch's remaining calls; it applies to the hooks of the calls the CLI makes later. An AI's interrupt of such a CLI is a request to stop, not a promise of when it stops (GitHub Copilot CLI is one; see [interrupt_window](../docs/mcp-setup.md#interrupt_window)).
- **`ai = "none"`** gives an AI no means: its interrupt is refused as
  `interrupt_unsupported`, and nothing is written. The user's interrupt still
  writes `user_keys`.

A profile without `[interrupt]`, and a window opened without a profile, have
both the user's and an AI's interrupt write the playbook's
`[limits] interrupt_bytes` (`0x03`, Ctrl+C, by default).

**What the mark means.** It belongs to the turn that was open when it was
put, and stops nothing once that turn ends. A window no hook of whose main
session has reached the daemon since it opened, was taken back, or the daemon
started, is marked all the same, and answered `stop_requested_unconfirmed`;
one whose last hook ended its turn is not marked (`no_open_turn`). The turn
and the mark are daemon memory: a daemon restart forgets both. An AI's
interrupt, by keys or by mark, also ends what the interrupted window itself
waits on (see [interrupt_window](../docs/mcp-setup.md#interrupt_window)).

The bundled profiles:

| Profiles | `user_keys` | `ai` | Stop events (`ends_turn`) | Turn starts | Turn ends | An instruction sent after the stop arrives |
| --- | --- | --- | --- | --- | --- | --- |
| `claude-code`, `wsl-claude-code` | `ctrl_c` | `hook` | `PreToolUse` (true), `PostToolUse` (true) | `UserPromptSubmit` | `Stop`, `StopFailure` | through the wait Claude Code leaves registered (`wake = "wait"`, see [Delivery](#delivery)) |
| `copilot-cli`, `wsl-copilot-cli` | `ctrl_c` | `hook` | `preToolUse` (false) | `userPromptSubmitted` | `agentStop` | at the end of the turn, as `agentStop`'s block |
| `grok-build`, `wsl-grok-build` | `ctrl_c` | `hook` | `PreToolUse` (false), `PostToolUse` (true) | `UserPromptSubmit` | `Stop`, `StopFailure`, `StopCancelled` | at the user's next turn |
| `muse-code`, `wsl-muse-code` | `escape` | `hook` | `PostToolUse` (false), `PostToolUseFailure` (false) | `UserPromptSubmit` | `Stop`, `StopFailure`, `Interrupt` | at the user's next turn |
| `codex-cli`, `wsl-codex-cli` | `escape` | `none` | -- | -- | -- | -- |

Grok Build and Muse Code take an instruction sent after the stop only at the
user's next turn: a turn their stop answer ends runs no stop hook that could
hand a block over, the events that end such a turn (`StopCancelled`,
`Interrupt`) take no answer, and neither CLI documents a way to wake an idle
session. This is to change once their documentation offers an event that
ends a stopped turn and takes an answer, or a way to wake a session from
outside. Codex CLI offers no measured way for an AI to stop it that keeps
the user's draft and session, so an AI's interrupt is refused there; close
the window, or ask the user.

## Delivery

A profile's optional `[delivery]` table says how the profile's CLI takes what a window is sent -- messages, handoffs, chat and notices -- none of which is ever typed into its input. The mechanism (the inbox, the doors a CLI's hooks run, and when each text arrives) is described once, in [How the daemon delivers text](../docs/mcp-setup.md#how-the-daemon-delivers-text); this section covers the table.

The table is data: the daemon reads it and never branches on which CLI a profile is for. A window is handed text this way only if its profile declares `[delivery]` **and** the hooks that call the doors were put in place when it opened (`[hooks]`, or a `json_entry` for a CLI that reads hooks only from its own file; see [Hooks injection](#hooks-injection)). A window that is not -- a profile with no `[delivery]` table, a raw `command`, a hook table that was dropped on the way -- is no chat participant, gets no announcement, and a `send_message` or `send_handoff` addressed to it is answered `undelivered_no_delivery`.

```toml
[delivery]
output = "plain"                # "plain", or a JSON template containing {text}
max_bytes = 10000               # the most bytes one answer carries
wake = "wait"                   # "none" (default), "wait" or "command"
wake_stream = "stderr"          # "stderr" (default) or "stdout"
wake_exit = 2                   # exit code of an answered wait (default 2)
launch_context = ["--rules", "{context}"]
launch_prompt = ["--", "{prompt}"]

[delivery.output]               # or this table instead of the one string
context = '{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":{text}}}'
take = '{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":{text}}}'
block = '{"decision":"block","reason":{text}}'
```

| Key | Meaning |
| --- | --- |
| `output` | How a door prints the text. `"plain"` (the default) prints it as it is. Anything else is a JSON template that contains `{text}`: the text is inserted as a JSON string (quoted and escaped), and the template must still be valid JSON with it in. A template may also carry `{event}`, filled in with the name of the event the door runs for, as a JSON string (`null` for a door that names none). A CLI that wants its hook output wrapped in a structure takes this form. One string applies to every door. A table `[delivery.output]` gives each door its own, keyed `context` (`--deliver-context`, and a [hook event](#hook-events) with `deliver = "context"`), `take` (`--deliver-take`, and `deliver = "take"`), `wait` (`--deliver-wait`) and `block` (`deliver = "block"`), each value following the same rule; a door the table leaves out prints plain, and any other key fails the table. A CLI that checks a hook's output against the event the hook ran for takes this form. Use `"plain"` on a door's stdout only when the CLI's own documentation says it does not read that stdout as JSON; see the paragraph *What a door prints must be a form the CLI reads* below. `{event}` is `null` on a door the CLI's hook reaches through `--deliver-*` (no event named), so a template there writes the event's name out |
| `max_bytes` | The most bytes one answer carries (default 10000): the UTF-8 of the output in the form the door prints, JSON escapes and the room's introduction included, and for a wake command the arguments that carry `{text}` (a `{session}` counted as 128 bytes; an `{event}` as the longest event name, 64). Texts are never cut; the ones that do not fit wait for the next answer, and one that fits no answer of the profile's forms is refused when it is sent. Where the CLI limits a hook's output itself, set this to that limit. A limit the CLI counts in tokens is not a byte count: take about 4 bytes to a token and keep `max_bytes` at or below 4 times it. The older `max_chars` is read as that many bytes, with a warning naming `max_bytes`, and is ignored, with a warning, beside `max_bytes` |
| `wake` | How a CLI that is waiting for input is woken. `"none"` (the default): it is not; what waits is handed over at the CLI's next door -- its next turn, a tool call, or the end of a turn with a [block](#hook-events). `"wait"`: the CLI leaves a wait registered through the `--deliver-wait` door and the daemon answers it (see "Asking for the wait again" below). `"command"`: the daemon runs the profile's own program with `wake_args` |
| `wake_args` | Required with `wake = "command"` and rejected otherwise. The arguments the program is run with; each is a non-empty argv element, at least one contains `{text}`, and `{session}` stands for the session identifier a hook reported with `--report-session` (or a [hook event](#hook-events)'s `session`). The command runs once the CLI has reported its session, so not before its first turn |
| `wake_stream`, `wake_exit` | For `wake = "wait"`: the stream an answered wait prints on and the exit code it ends with. The CLI's own hook documentation says which code wakes it |
| `launch_prompt` | Arguments that hand the CLI a first request when it starts; `{prompt}` (required in at least one element) is replaced with the text. The elements are appended after the launch's other elements, after `[mcp]` and `[hooks]`. A task window with an instruction, and a window a `send_handoff` opens from this profile, are started this way. A profile without it cannot be used for either (`no_composer`) |
| `launch_context` | Arguments that hand the CLI the room's introduction (the playbook's `[chat] intro`) and a window's role when it starts, for a CLI with no session-start hook whose output reaches its model; `{context}` (required in at least one element) is replaced with the text. The text is the introduction, for a window that will take part in chat (the profile's hooks are in place and its detection definition is not in `[chat] exclude_detections`), after one line for a window that has a role: `[yagura role] <name>: read it with get_role.`, or `[yagura role] your role could not be read just now: call get_role.` for a task's window whose role could not be found out. **The role's prompt is never part of it**: a command line is no place for text the operator wrote, so the window reads the prompt with `get_role`. The arguments are added when that text is not empty, so a window with a role gets them even when it takes no part in chat; they come after the launch's other elements, ahead of the `launch_prompt` elements. When the program is a Windows `.cmd` / `.bat` file they are left out, and the daemon logs one warning (see [Shim guidance](#shim-guidance)) |

`wake_timeout_secs`, `session_pointer` and `shim_guidance` are not keys: writing any of them is an error (what to tell a user when the program is a `.cmd` / `.bat` file is the top-level [`[shim_guidance]`](#shim-guidance) table). An unknown key, a value of the wrong type or outside its domain, or a `{text}` / `{prompt}` / `{session}` / `{context}` / `{event}` placeholder in a place that does not take it fails the table, and the profile is left out of the listing with a warning, like any other invalid table.

**Roles.** A window with a role (see [Role prompts](../docs/plans.md#role-prompts)) is told so through the doors it has. A session-start door (an event with `deliver = "context"`, or `--deliver-context`) prints the role's section ahead of the introduction: `[yagura role] <name>: read it again any time with get_role.` and the prompt, or only `[yagura role] <name>: read it with get_role.` when the prompt is absent or unreadable or the section and the introduction together exceed `max_bytes`. `launch_context` carries the one pointer line and never the prompt. A role reaches only a profile that declares how its CLI is given yagura's MCP bridge on this operating system, because the window reads the prompt through that bridge: an `[mcp]` table for it, or an `[mcp_registration]` whose `add` has `{bridge}` followed by `--for-instance {server}` (or that writes a bridge entry here). [`list_profiles`](../docs/mcp-setup.md#list_profiles) reports this as `takes_role`; `open_window` with a role is refused for a profile where it is `false`, and a plain shell is one. A profile that declares the bridge only through a registration (in the bundled set `grok-build`, `wsl-grok-build` and, on Windows, `muse-code`) takes a role whether or not yagura is registered yet; until it is, the window is told its role but has none of yagura's tools to read it with. A profile that has neither a session-start door nor `launch_context` tells its window nothing of its role: ask the AI in that window to call `get_role`.

**What a door prints must be a form the CLI reads.** A door tells the daemon it printed what it was handed, and the daemon counts the text as delivered from then on (see [How the daemon delivers text](../docs/mcp-setup.md#how-the-daemon-delivers-text)). It cannot learn whether the CLI could read what was printed: a CLI that cannot read a hook's output drops the hook and its text, and neither Codex CLI nor Claude Code gives the daemon a way to know -- the result is not in a later hook's input, in their records, or in anything their documentation names. A text printed in a form the CLI cannot read is therefore not given back. So `output` has to be the form the CLI's documentation describes, and has to be measured before a profile ships it, with [`scripts/cli-probe/hook_probe.py`](../scripts/cli-probe/README.md#the-prompt-submit-door) (`--profile <your file> --door context|take`, which prints your template's answer for a body shaped like yagura's, `[yagura ...]` with a newline and a double quote in it). The same holds for a profile of your own.

- Measure again when a bundled profile's `Checked with <version>` line is about to be rewritten, and when the output section of the CLI's hook documentation changes. Both doors, `context` and `take`, of every profile with a `[delivery.output]` table are part of it. The procedure is in [`scripts/cli-probe/README.md`](../scripts/cli-probe/README.md#when-to-run-it) and the results in [`RESULTS.md`](../scripts/cli-probe/RESULTS.md).
- Put a template only on a door the profile's hooks call. A `block` template on a profile whose `[hook_events]` has no `deliver = "block"` is never used; the bundled Codex CLI and Claude Code profiles have `context` and `take` only.
- Use `"plain"` on a stdout door only when the CLI documents that it does not read that stdout as JSON. A CLI that reads stdout as JSON by its first character (Codex CLI: `{` or `[`) drops a text that starts so and does not parse, and a text that does parse as a JSON object is read as the CLI's own control answer, not as text. Texts that start `[yagura ...]`, and an introduction that can start with any character, reach such a CLI only inside a JSON template.
- The `wait` door's text goes to stderr and ends with the exit code that wakes the CLI (`wake_stream = "stderr"`, `wake_exit = 2` for Claude Code). Claude Code documents that stderr text as text, with no reading as JSON, so `wait` stays plain there.

**Asking for the wait again.** A CLI with `wake = "wait"` can lose its registered wait while it waits for input: the daemon ended abnormally and the window outlived it, or the CLI's own time limit for the wait ran out. A window whose open recorded a *wake file* -- its profile's `[hooks]` has an [answer](#answers-a-hook-prints-without-the-daemon) naming `{wake_paths}`, and its hooks were put in place -- is asked again: when something waits that can be handed over, no wait is registered, and the window is neither `unknown` nor `exited`, the daemon writes the wake file once (its content changes with each write, and the file is never removed). It writes it again only after one of the window's doors ran, a wait was registered, or the window's status changed. A write that fails is logged once per window and tried again at the next of those. The CLI is to watch the file and register a wait again when it changes; the bundled Claude Code profiles do this with a `FileChanged` hook whose `matcher` is the file's name, `yagura_wake`, running `--deliver-wait`. That matcher compares file names, so a file of the same name in the working folder that changes also runs one `--deliver-wait`, which prints nothing when nothing waits. A window with no wake file -- a profile without such an answer, a window whose hooks were left out, one opened before this release -- and a window of an older daemon wait as before, for the CLI's next door. This is to be revisited when Claude Code's hooks documentation limits which events `asyncRewake` may be used on, or limits what `FileChanged` watches to the working folder; or when its documentation puts `CwdChanged`'s `watchPaths` at the top level, or a Claude Code release no longer brings the watch list back after a change of directory.

**Where each bundled profile declares what.** The tables are in `claude-code.toml`, `codex-cli.toml`, `copilot-cli.toml`, `muse-code.toml`, `grok-build.toml` and their `wsl-` counterparts; read them as the working examples. In short: Claude Code leaves a wait that ends with exit code 2 (`wake = "wait"`) and is asked for it again through its wake file, Codex CLI is woken with its own `queue` subcommand (`wake = "command"`), and GitHub Copilot CLI, Muse Code and Grok Build have no way to be woken (`wake = "none"`): what waits is handed over at their next door, and as a block when their turn stops. Muse Code takes a hook's output for JSON once it starts with `[`, as yagura's texts can (`[yagura handoff] ...`), and a JSON answer must name the event it is for, so its profiles give `context`, `take` and `block` their own templates. Codex CLI (measured 0.173.0 and 0.174.0) drops the hook of a stdout that starts with `{` or `[` and is not JSON, and Claude Code (2.1.337) does the same for a text that starts with `{` and ends with `}` without parsing, so their profiles give `context` and `take` a template that wraps the text as `hookSpecificOutput.additionalContext` and writes `hookEventName` out (`SessionStart` for `context`, `UserPromptSubmit` for `take`; a Claude Code `context` door names no event, so `{event}` would be `null`). They have no `block` template, since neither has a block door, and `wait` stays plain. Grok Build passes no session-start hook's output to its model, so its profiles hand it the room's introduction with `--rules` (`launch_context`), and take the inbox only after a tool call and at the end of a turn. Their start-up requests are given on each CLI's command line.

**Windows and Codex CLI.** A wake command passes the text as a command-line argument, and a Windows `.cmd` / `.bat` file is started through the command interpreter, which reads parts of an argument as its own syntax. Such a profile is therefore listed as unavailable (reason kind 5 under [Availability](#availability)) instead of being started and failing later. For Codex CLI, whose npm package installs a `.cmd` shim, install the standalone build and put it ahead of the npm one on `PATH`; the bundled `codex-cli` profile's [`[shim_guidance]`](#shim-guidance) gives the command. A `launch_prompt` is subject to the same limit: a request that must be passed on the command line is refused when the program is a `.cmd` / `.bat` file (see [Shim guidance](#shim-guidance)).

To add a profile for a new CLI, work out which doors and wake it supports first; the procedure is in [Adding a CLI](../docs/adding-a-cli.md).

## Host paths

A CLI that runs in another environment than the daemon -- a WSL
distribution started from Windows -- cannot read the daemon's own paths as
they are. A profile's optional top-level `[host_paths]` table names the
command that turns one of them into the path that environment sees, and
every path the daemon hands the CLI goes through it: the settings file and
directory an injection names (`{mcp_config_file}`, `{mcp_config_dir}`,
`{hooks_config_file}`, `{hooks_config_dir}`), the bridge `{bridge_toml}`
names, and, for [MCP registration](#mcp-registration), the bridge `add`
registers (`{bridge}`) and the daemon a `json_entry` names (`{daemon}`).
The bridge `{bridge_json}` names is converted the same way.
Without the table, paths are handed over unchanged.

```toml
[host_paths]
convert = ["wsl", "-e", "wslpath", "-u", "{path}"]
read = ["wsl", "-e", "sh", "-c", 'f="$HOME/$1"; [ -e "$f" ] || exit 3; exec cat -- "$f"', "sh", "{file}"]
absent_exit = 3
```

- `convert` is required: a non-empty argv, at least one element of which
  contains `{path}`, the daemon-side path. No other placeholder is accepted
  in it, and no key other than `convert`, `read`, `replace`, `absent_exit`,
  `state_base` and `home` (below) is accepted in the table; either fails the table, and
  the profile is left out of the listing with a warning.
- It runs as its own standalone command -- not after the profile's launch
  argv -- with the profile's `[env]`, in the daemon's empty folder for
  registration commands (see [MCP registration](#mcp-registration)). Its standard
  output must be exactly one line that starts with `/`, holds no control
  character and is at most 4 KiB; anything else counts as a failure.
- At a window's launch it runs only when an injection names one of the paths
  above, once per path, before the argv is put together. The wait for a free
  slot and the conversions together are limited to 10 seconds, the same
  slots and limit [the registration listing](#mcp-registration) uses. When a
  conversion fails or times out, the daemon logs a warning and opens the
  window without the table that names the path: a window left without its
  `[hooks]` this way is not expected to report its status and takes no part
  in [Delivery](#delivery). Nothing is cached; the next launch converts
  again.
- For a registration row it runs before `add` and before a state read, under
  the registration's own time limit. The converted bridge is compared with
  the CLI's record exactly, on every host, because the conversion already
  spelled it the way that environment does; a conversion that fails leaves
  the row **not installed** or **unknown**.

The table can also say how the CLI's own settings files are read and written
in that environment, for the profile's registration and its `[mcp]` `absent`
guard:

- `read` (optional): an argv that prints one file. `{file}` stands for the
  file's path relative to that environment's home directory and is the only
  placeholder; it is handed to the tool as its own argument (a positional
  argument to `sh` above), never spliced into a script string.
- `replace` (optional, needs `read`): an argv that replaces the file with
  what it is given on standard input, with the same `{file}`. It may also
  carry `{action}`, which is `write` when the daemon writes the file and
  `delete` when it removes a file that a Remove left empty (see `owned_file`
  under [MCP registration](#mcp-registration)). For `delete` the tool is given
  `{}` on its standard input, deletes the file and exits 0 -- exits 0 too when
  there is no file -- and for a symbolic link deletes nothing and exits with a
  code other than 0. A `replace` without `{action}` cannot delete, and the
  file stays as `{}`. The tool follows a symbolic link to write, so the
  step's output for a file that cannot be deleted because it is a link reads
  `could not be deleted`.
- `absent_exit` (optional, needs `read`): the exit code `read` uses for "the
  file is not there", told apart from every other failure.

They run as standalone commands, like `convert`. Without `read`, files are
read and written on the host directly. A registration's own
[`[mcp_registration.files]`](#mcp-registration) table holds the same three
keys and is still accepted; a profile may have one or the other, and having
both `[mcp_registration.files]` and `[host_paths]`'s `read` fails the
registration table, so the CLI's files are reached one way only. The bundled
WSL profiles that read the CLI's files use `[host_paths]`.

The table can also say where a CLI in that environment keeps its state, for a
window's [wake file](#delivery):

- `state_base` (optional): an argv, naming no placeholder, that prints two
  lines -- the environment's state folder as that environment names it
  (starting with `/`), then the same folder as the daemon reaches it, an
  absolute path on this host (for WSL, the UNC path `wslpath -w` prints,
  starting with `\\wsl.localhost\` or `\\wsl$\`; no path on macOS or Linux,
  where a window with it opens without a wake file). It runs as a standalone
  command, like `convert`, each time a window that is to have a wake file
  opens, within the daemon's listing time limit (10 seconds). The wake file
  then goes in the instance's own folder under it (see
  [docs/wsl.md](../docs/wsl.md)), in a folder the daemon makes as the window
  opens, before its CLI starts. Output of any other shape, a failure, a run
  past the limit, or a folder that cannot be made opens the window without a
  wake file, and the daemon logs one warning; so does a profile with
  `[host_paths]` but no `state_base`. The bundled `wsl-claude-code` prints `$XDG_STATE_HOME`
  (`~/.local/state` when it is unset) and `wslpath -w` of it.

```toml
state_base = ["wsl", "-e", "sh", "-c", 'b="${XDG_STATE_HOME:-$HOME/.local/state}"; printf "%s\n" "$b"; wslpath -w "$b"']
```

Without `[host_paths]` the wake file goes in the window's credentials folder.

The table can also say where a window opened without a folder starts:

- `home` (optional): an argv, naming no placeholder, that prints one line --
  that environment's home folder as the daemon reaches it, an absolute path on
  this host (for WSL, the UNC path `wslpath -w` prints). It runs as a
  standalone command, like `state_base`, under the same slots and time limit,
  each time a window of the profile opens with no folder from the caller or the
  profile's own `cwd`, before the open is shown to an approver; the window then
  starts in that folder, it is the folder an approver is shown and the window is
  recorded with, and its [room](../docs/mcp-setup.md#send_chat) is resolved from it. Output of any other shape, a
  failure, a run past the limit, or a folder that does not exist opens the
  window in the daemon's own default folder, and the daemon logs one warning.
  A folder the caller names is used as it is. The five bundled WSL profiles
  print `wslpath -w "$HOME"`, so their windows start in the Linux home, as a
  WSL terminal does.

```toml
home = ["wsl", "-e", "sh", "-c", 'wslpath -w "$HOME"']
```

### Where the CLI runs

The optional table `[host_paths.environment]` lets the daemon tell which
environment a window's CLI runs in and what stands at a path there, so that the
user can [continue the window's work in another CLI](../docs/mcp-setup.md#how-the-daemon-delivers-text).
Without it, a window of the profile can neither hand its work on nor take
another's over, and the GUI says that its environment cannot be told.

```toml
[host_paths.environment]
identity = ["wsl", "-e", "sh", "-c", 'printf "%s\n%s\n" "$WSL_DISTRO_NAME" "$HOME"']
mounts = ["wsl", "-d", "{environment}", "-e", "cat", "/proc/self/mountinfo"]
look = ["wsl", "-d", "{environment}", "-e", "sh", "-c", '…', "sh", "{path}"]
to_host = ["wsl", "-d", "{environment}", "-e", "wslpath", "-w", "{path}"]
```

All four are required, and no other key is accepted. They run as standalone
commands, like `convert`, under the same slots and time limit.

- `identity` names no placeholder. It prints the name of the environment that
  the profile's command starts in, then that environment's home folder. It runs
  each time a window of a profile that names transcripts opens, and the window
  keeps the answer: a default distribution that is changed later does not make
  an older window's transcript one of the new distribution. When it fails, the
  window opens all the same.
- `mounts` is given the name as `{environment}` and prints that environment's
  mount table in the form of Linux's `/proc/self/mountinfo`. A path on a
  file system of another computer, or one not known to be local, is refused
  before anything asks for it. A mounted drive of Windows is judged by what
  Windows itself says of that drive.
- `look` is given `{environment}` and `{path}`, a path of that environment. It
  prints `file`, `folder`, `other` or `missing` for what stands there, without
  opening it. When a part of the path is a link, it follows nothing and prints
  three lines: `link`, the path up to the link, and where the link points.
- `to_host` is given the same two and prints the path as the daemon's host
  reaches that file.

The bundled WSL profiles hold all four; copy `look` from one of them.

### A CLI in another distribution

A profile of your own that runs its CLI in another distribution than the
shipped one -- a `[command]` naming `-d <distribution>` -- must name the same
distribution in `convert`, `read`, `state_base`, `home` and the environment's `identity`, or the
daemon converts and reads in one distribution while the CLI runs in another.

## MCP registration

A profile's optional `[mcp_registration]` table tells the daemon how to
register its own MCP bridge with the CLI's own registry, the way `<cli> mcp
add` (or the CLI's own equivalent) would -- from Settings > Integrations in
the GUI, rather than by hand every time. A profile without the table offers
no row there: that is how a profile says its CLI has no registry of its own
to add to (`shell` is one).

```toml
[mcp_registration]
group = "WSL"                  # optional; the GUI's heading for this row.
                                # Omitted, a row is listed under the host
                                # environment's own group
add = ["mcp", "add", "{server}", "--", "{bridge}", "--for-instance", "{server}"]
                                # add and remove: both, or neither (see
                                # "Registering without a command" below).
                                # `--for-instance {server}` after the bridge
                                # is required: it names the instance the
                                # registration belongs to
remove = ["mcp", "remove", "{server}"]
notice = "While this is registered, ..."
                                # optional; one line the GUI shows on the row

[mcp_registration.status]      # required; how a row's current state is read
args = ["mcp", "get", "{server}", "--json"]  # exactly one of args / file
format = "json"                 # "json" or "lines"
command = "/transport/command"  # JSON Pointer ("json") or line prefix ("lines")
args_pointer = "/transport/args"  # optional; "json" only: the registered
                                # arguments, compared element by element
# args_line = "Args:"           # optional; "lines" only: the line prefix of the
                                # registered arguments, compared as one line
# items = ""                    # optional, "json" only, together with `name`:
# name = "/name"                # the array of servers, and the pointer to an
                                # element's name; see "Reading a row's state"
require = { "Scope:" = "User" }   # optional; "lines" only
absent = "No MCP server named"    # optional; a substring meaning "not registered"

[mcp_registration.deny]        # optional; turns the other instances' bridges
                                # off for each window, by name. One of
                                # `item` or `args`, see "Turning the other
                                # instances' registrations off"
args = ["--disable-mcp-server", "{server}"]  # appended to the launch argv once
                                # per name
# item = '{"serverName":"{server}"}'  # or: one JSON value per name, drawn
                                # into the launch's hooks settings
# without_hooks = ["--settings", '{"deniedMcpServers":{denied_bridges}}']
                                # with `item` only: the same array in settings
                                # of their own, for a launch whose hooks did not
                                # make it into the launch

[mcp_registration.list]        # optional; turns the other instances' bridge
                                # registrations off for each window, read from
                                # the CLI's own list (instead of `deny`)
args = ["mcp", "list", "--json"]  # appended to the launch argv; prints JSON
items = ""                      # JSON Pointer to the array of registered
                                # servers, or to a table keyed by their names
name = "/name"                  # JSON Pointer, within an element, to its
                                # name; omitted when `items` is a table, whose
                                # keys are the names
command = "/transport/command"  # JSON Pointer, within an element, to the
                                # executable it runs
disable = ["-c", "mcp_servers.{server}.enabled=false"]
                                # appended to the window's command line once
                                # per name; `{server}` only

[mcp_registration.toml_set]    # optional; an edit made once, right after add
file = ".codex/config.toml"    # home-relative
table = ["mcp_servers", "{server}"]
values = { tool_timeout_sec = 86400, env_vars = ["YAGURA_WINDOW_SERVER"] }
                                # a value may be an array
confirm = { tool_timeout_sec = "/tool_timeout_sec", env_vars = "/transport/env_vars" }
                                # an array is compared element by element,
                                # in order, and by length

[mcp_registration.toml_set.entries]
                                # optional; tables of the same file the
                                # registration owns outright: created by
                                # Register, deleted by Remove
under = ["hooks", "state"]     # where they live; no placeholders
[mcp_registration.toml_set.entries.windows]
                                # one set per OS: windows / macos / linux
                                # override default, chosen like [command]
'C:\<session-flags>\config.toml:stop:0:0' = { trusted_hash = "sha256:..." }
[mcp_registration.toml_set.entries.default]
'/<session-flags>/config.toml:stop:0:0' = { trusted_hash = "sha256:..." }
[mcp_registration.toml_set.entries.retired]
                                # optional; keys under `under` an earlier
                                # version wrote, taken out by Register,
                                # Update and Remove. Lists chosen like the sets
windows = ['C:\<session-flags>\config.toml:stop:0:1']
default = ['/<session-flags>/config.toml:stop:0:1']

[mcp_registration.json_entry]  # optional; entries of a JSON settings file
                                # the registration owns. One table, or an
                                # array [[mcp_registration.json_entry]] of
                                # one per file
file = ".example/hooks.json"    # home-relative; may carry {server}
# claim = "/managed_hooks_path"  # optional; see "Shared entries and the claim"
# owned_file = true              # optional; the file is this registration's
                                # alone: see "Owned entries"
[mcp_registration.json_entry.entries."{server}"]
                                # a top-level name, or a JSON Pointer such as
                                # "/mcpServers/{server}"
Stop = [{ type = "command", command = "{daemon} --for-instance {server} --hook example-cli Stop", timeout = 10 }]
# [mcp_registration.json_entry.by_os.windows]
                                # optional; more entries for one OS: windows /
                                # macos / linux override default

[mcp_registration.files]       # optional; how a home-relative status.file,
                                # toml_set.file or json_entry.file is read and
                                # written inside another environment (WSL)
                                # rather than directly. The same keys as
                                # [host_paths]'s read / replace / absent_exit,
                                # which a profile has instead
read = ["wsl", "-e", "sh", "-c", "...", "sh", "{file}"]
replace = ["wsl", "-e", "sh", "-c", "...", "sh", "{file}", "{action}"]  # optional;
                                 # `{action}` is optional in it
absent_exit = 3                 # optional; the read tool's exit code for a
                                 # missing file, told apart from every other
                                 # failure
```

Four placeholders are substituted inside `[mcp_registration]`'s argv, always
*within* an element so none of them can add, split or reorder one, and each
element in one pass, so a substituted value that spells a placeholder is never
replaced again: `{server}` (the registration name -- `yagura`, or
`yagura-<instance>` for a named instance), `{bridge}` (the bridge's path, or
this environment's own path to it once the profile's
[`[host_paths]`](#host-paths) converts it), `{file}` (only inside
`files.read` / `files.replace`; a `status.file`, `toml_set.file` or
`json_entry.file` path, resolved against `$HOME` by the tool itself, never
spliced into a script string), and `{action}` (only inside `files.replace`;
see below).

**The bridge must be told its registration.** `add` has to pass
`--for-instance` followed by `{server}` after the bridge (a table with no
command does so in the bridge entry's `args`), for every instance, the
default one too. A bridge started inside a window of another instance
compares that name with its window's and steps down (see
[docs/instances.md](../docs/instances.md#windows-and-the-instance-they-belong-to)).
A table that does not pass it loads, and its windows open, but Register and
Update are refused with `this profile's registration does not pass
--for-instance {server} to the bridge; update the profile`.

A table written for an earlier release that carries the instance in the
command's environment is left out of the listing with a warning, since
no key may stay and silently mean nothing: `env_arg`, `env_forward` and an
`{env_args}` or `{env}` element are gone. To update a profile of your own, delete the
`env_arg` and `env_forward` lines and the `{env_args}` element from `add`, and put
`"--for-instance", "{server}"` after `{bridge}`. The CLI now sees the instance only through that
argument, and the window's marks tell the bridge which instance it is in.

**Owned entries.** `toml_set.entries` and `json_entry` describe settings a
registration adds and a removal takes out again, for a CLI that runs yagura's
hooks only once something is written into its own files (see
[Hooks injection](#hooks-injection)).

- `toml_set.entries` writes one table per key of the set chosen for the
  host operating system, under `under` -- the bundled Codex profiles write
  `[hooks.state."<key>"]` with its `trusted_hash`, the hash Codex itself
  reports for that hook (`codex app-server`, request `hooks/list`); a hook
  whose command or other attributes change needs its hash taken again. A set is picked the way
  [`[command]`](#os-specific-command-selection) picks an argv: `windows`,
  `macos` or `linux` when present, `default` otherwise. A WSL profile, whose
  CLI runs on Linux, carries `default` alone. No placeholder is substituted in
  it. Each entry must be a non-empty table, and at least one set must be
  present. Missing tables on the path are created; a key on the path that
  holds something other than a table fails the step and nothing is written.
  `retired` lists keys an earlier version wrote under `under` and this one
  no longer does -- the bundled Codex profiles list the trust of two
  `UserPromptSubmit` handlers they no longer have -- each list picked like
  the sets. Register, Update, Remove and a rewrite always take those tables
  out; the state read does not look at them, so one left behind does not make
  the row differ. The tables of the current sets are shared by every instance
  of the CLI: Remove takes them out by the rule of
  [Shared entries and the claim](#mcp-registration). A key must
  not be empty.
- `json_entry` writes entries of a JSON object, one element per file: `file`
  is home-relative and `entries` names each entry. `file` may carry
  `{server}`, its only placeholder, for a CLI whose hooks file has no place
  to keep one instance's entries apart from another's: each instance then
  has a file of its own (the bundled Grok Build profiles write
  `.grok/hooks/{server}.json`), every entry in it belongs to that instance
  whatever its key says, and such a file cannot hold the `claim`. The path
  must stay home-relative, with no `..`, once `{server}` is filled in. A key that starts with
  `/` is a JSON Pointer (RFC 6901) into nested objects, whose missing parents
  are created as objects; any other key names a top-level entry. A key may
  carry `{server}`. An optional `by_os` table adds the entries of one set,
  picked like `toml_set.entries`' sets (`windows`, `macos` or `linux` when
  present, `default` otherwise); a set may not repeat a key of `entries`.
  A value is any TOML value, written as JSON, whose strings may carry
  `{daemon}`, `{bridge}` and `{server}`; a string that is exactly
  `{env_refs}` becomes the bridge's environment: the window's identity and marks, each as a
  reference that is empty where it is unset (`{"YAGURA_WINDOW_ID":"${YAGURA_WINDOW_ID:-}",
  "YAGURA_STATUS_TOKEN":"${YAGURA_STATUS_TOKEN:-}", "YAGURA_WINDOW_SERVER":"${YAGURA_WINDOW_SERVER:-}",
  "YAGURA_INSTANCE":"${YAGURA_INSTANCE:-}"}`), never a value: a value would name this instance
  inside another instance's window, where the bridge reads `YAGURA_INSTANCE` as the window's.
  Every session of the CLI reads the entry, inside a window or not,
  and Muse turns off all of a session's MCP servers when one names an unset variable. `{daemon}` is
  replaced by the absolute path of the daemon's copy in its report folder,
  and `{bridge}` by the bridge's path -- both converted by the profile's
  `[host_paths]` when it has one -- and a `{daemon}` path containing
  whitespace, `'`, `` ` ``, `$`, or a character the command interpreter would
  act on is not written at all, since a hook command carries it unquoted. The
  rest of the file is kept byte for byte, a missing file is created holding
  only these entries, and a file that is not a JSON object, or a pointer
  whose parent holds something other than an object, is left untouched with
  the step failed.
- `owned_file = true` on a `json_entry` element says the file is this
  registration's alone: when Remove has taken the registration's entries out
  and what is left is an empty JSON object, the file is deleted. It is
  accepted only on a file whose name carries `{server}` (and so on no file
  that holds a claim, which names none); anything else fails the table. Only
  Remove deletes: an Update that removes its entries before writing them again
  keeps the file. The bundled Grok Build profiles set it on
  `.grok/hooks/{server}.json`. The step output says what happened: `removed its
  entries <keys> from <file>, then deleted <file>, which held nothing else`
  when it is gone; `<file> holds nothing else but could not be deleted` when
  the delete failed (the Remove still succeeds, and the daemon logs a
  warning); `<file> holds nothing else and stays, since it is a symbolic link`
  on a host, where a link is never deleted; `... and stays, since the profile's
  replace tool cannot delete it` when the profile's `replace` takes no
  `{action}`; and `... whether it was deleted could not be checked` when a
  delete inside another environment could not be confirmed. A file shared by
  several instances (no `{server}` in its name) is never deleted, and stays as
  `{}` after the last instance's Remove -- Muse Code's
  `yagura-managed-hooks.json` is one. The file belongs to one instance only
  when one yagura writes it: if a Windows yagura's `wsl-*` row and a yagura
  inside the distribution register under the same name in one home, both write
  the same file, and a Remove from either deletes it for both (see
  [docs/wsl.md](../docs/wsl.md#yagura-on-both-sides)).

Both edits read and write through the row's file tools -- `files.read` /
`files.replace`, or `[host_paths]`'s `read` / `replace` -- when it has them,
and are written atomically otherwise, the same way `toml_set` is.

**Registering without a command.** A CLI with no `mcp add` of its own
(Muse Code) leaves out both `add` and `remove` -- one without the other is an
error. The registration is then made by the `json_entry` alone, which must hold
the bridge's entry: a key ending in `{server}` whose value holds a string that
is exactly `{bridge}`, with `--for-instance` and `{server}` in its `args`, or
Register and Update are refused as unable to carry the instance. The GUI shows
such a row with the files it writes and their entries in place of a command.

**Shared entries and the claim.** An entry whose key has no `{server}`, in a
file whose name has none either, is the same for every instance, so a CLI that has room for only one such value --
Muse Code's `managed_hooks_path` -- can serve all of them. The `toml_set.entries`
tables are shared in the same way when the table of the instance's own
registration is the `{server}` child of a table that holds the registrations of
every instance (Codex's `[mcp_servers.<name>]` under `[mcp_servers]`); a
`toml_set` whose registration table cannot be told this way is never taken out
while it holds entries, and the step says it could not check. A registration
with shared `json_entry` entries must name one of them as its `claim`: a shared
entry holding a plain value, at most one per registration. A `toml_set` has no
claim.

- Register and Update read the claimed entry first. When the file holds
  another value there -- one of the user's own -- nothing is written, the
  step fails naming the file and the entry, and the row's state says so
  ahead of time, so the GUI turns Register and Update off (see
  [Registering from the GUI](../docs/mcp-setup.md#registering-from-the-gui)).
  When it holds no value or this registration's own, the shared entries are
  written over.
- Remove takes out this instance's entries, and the shared ones only when no
  other instance's registration is left: an entry named `yagura` or
  `yagura-<instance>` among the registrations (the settings file's `mcpServers`,
  or Codex's `[mcp_servers]`). Only the name decides; the entry's command is not
  looked at. For a `json_entry` the claim must also hold this registration's
  value. A file that cannot be read, or a place that is not what it should be,
  keeps them. The step then says why, naming the registrations that remain:
  `left the shared entries <label> in <file>, since other instances'
  registrations remain: <names>` (`<label>` names the entries by their
  pointers, such as `/hooks`; for a `toml_set`, `left the shared entries
  under [<under>] in <file>, ...`), `... since its claim in <claim file> holds
  another value`, or `... since whether another instance still uses them could
  not be checked`. A registration whose owner is gone keeps them as well, by its
  name, until the CLI's own remove takes it out. A file that holds shared entries is shared too,
  so it is not deleted: the files, and any object the removal empties, stay
  (a shared hooks file ends as `{}` after the last instance).

**Which file is written first.** When a registration writes more than one
file, the file holding the claim refers to the others (Muse Code's
`settings.json` names the hooks file), so it is written last and emptied
first; the other files keep the profile's order. A step that fails stops the
operation there and nothing is undone, as for every row: whichever step
fails, no file refers to one that was never written, the row reads
**differs**, and Update puts it right.

`add`, `remove` and `status.args` run the same way any other window from
this profile does: through the profile's own launch argv for this operating
system, the way [Model choices](#model-choices) already runs a listing
command -- so a WSL profile's registration reaches the same CLI its own
`~/.bashrc` would put on `PATH`. **The last element of that launch argv is
always the executable itself**, the same assumption
[Launch options](#launch-options) already makes to append `model` /
`effort`; a `[mcp_registration]` table adds nothing that would move it.
The [`[host_paths]`](#host-paths) conversion, `files.read` and
`files.replace` are different: they run as their own standalone commands,
because they have nothing to do with launching the CLI.

Every one of these commands starts in an empty folder the daemon keeps for
them (`empty`, under the instance's state folder, created again whenever it
is missing), never in the home directory: a CLI reads the settings of the
folder it starts in as a project's, and the home directory read that way
would mix a project's registration into the row -- from WSL, the Windows
CLI's own -- and point `remove` at it. When the folder cannot be made, or
the daemon found no home directory, the command is refused. A WSL command
whose folder `wsl` cannot translate starts in the distribution's home. The
`list` a window's open runs is one of these commands.

**What is left when a command in WSL outlives its time limit.** A command that
runs inside a WSL distribution -- a registration's `add`, `remove` and status
commands, and the `[host_paths]` tools -- is ended by ending the `wsl.exe` that
started it, which closes the Linux side's terminal and sends `SIGHUP` to what
runs in it. A program that ignores `SIGHUP`, or takes it and does not end, stays
until it ends by itself, after the limit has stopped the operation. The time
limit ends the operation, not that program. Not every bundled WSL profile's
command was measured for this. Withdrawing a listing (a newer request
replacing it) does not end a command it already started, so it adds nothing
to what stays in the distribution.

**Reading a row's state.** `status` names either a command to run (`args`,
read the same way a window's launch is) or a settings file to read (`file`,
home-relative; inside another environment, through `files.read` instead of
directly). The result is one of five states: **registered** (the CLI's own
record names exactly this bridge, with every `require` / `toml_set.confirm`
value and every owned entry in place), **differs** (the record exists but
names another bridge, is missing a required value, or lacks an owned entry or
holds another value in it -- `differs_in` names which, giving owned entries
as `under` joined by `.` or as the `json_entry` keys with `{server}` filled
in; a claimed entry held by another value is reported here too, with the
claim's pointer as `refused_by_claim`), **not registered**
(`absent` matched the command's output, the settings file does not exist, or
a `files.read` tool exited with `absent_exit`), **not installed** (the CLI
itself, or its `[host_paths]` conversion, could not be found or run), or
**unknown**
(the output could not be read as the declared format -- never guessed as
registered or not).

**The bridge's arguments.** A row also compares the arguments the record
holds with the ones this daemon registers -- those after `add`'s `--`, or
from `{bridge}` on when there is no `--`, rendered as for Register (the
bundled tables register `--profile <id>`, see [Credentials](#credentials)).
`args_pointer` (`"json"`) points at the registered argument array, whose
elements are compared one by one, a `{bridge}` element as a path and every
other one as text; a record that leaves the array out holds no arguments.
`args_line` (`"lines"`) names the line prefix of the arguments, whose value
is compared with the expected arguments joined by single spaces. Arguments
that differ make the row **differs**, with `args` in `differs_in`, and Update
registers them again. A table with `args_line` whose expected arguments hold
a space or `{bridge}` fails, since one line cannot tell them apart.
So does `args_line` in a `"json"` table. A
pointer may carry `{server}`.

A CLI with no command that shows one server (Grok Build has `grok mcp list
--json`, an array, and no `get`) is read with `items` and `name` in a
`"json"` `status`, the same two pointers `list` takes below, given together:
the element whose name is the registration's is the record that `command`,
`args_pointer` and `toml_set.confirm` then point into, and no such element
means **not registered**. Output with no array at `items` is **unknown**.

**A notice on the row.** `notice` is one line of visible text the GUI shows
on the row, before and after registering, for an effect the user should know
of before pressing Register -- the bundled Grok Build profiles use it to say
that a registered hook makes Grok Build ask about folder trust in every
session. It follows the rule a `[shim_guidance]` `text` follows; a value
outside it fails the table. The daemon reads nothing in it.

**Turning the other instances' registrations off.** A CLI starts every bridge
registered with it, so a window of one instance would also start the bridge of
every other instance. Two layers keep them out, and a profile can carry the
second:

1. *The bridge's own.* A registration passes `--for-instance {server}` (see
   above) and every window carries the marks of the instance and side that opened it
   (`YAGURA_WINDOW_SERVER`, `YAGURA_WINDOW_HOST`; see
   [docs/instances.md](../docs/instances.md#windows-and-the-instance-they-belong-to)),
   so a bridge started in a window of another instance steps down before it
   reaches a daemon. For that the CLI has to hand the bridge the window's
   variables. A CLI that hands a server the window's whole environment needs nothing
   more (the bundled Claude Code, Copilot and Grok Build profiles). A CLI
   that hands a server only the variables its own configuration names has to
   name them in the registration: the bundled Codex tables write
   `env_vars = ["YAGURA_WINDOW_SERVER", "YAGURA_INSTANCE", "YAGURA_MCP_BRIDGE",
   "YAGURA_WINDOW_HOST"]` (`wsl-codex-cli` adds `"WSLENV"`, which the Windows
   bridge started from WSL needs to see them) in `toml_set` `values`, with the
   same key in `confirm`, which compares an array element by element, in order
   and by length. A table without a command, like Muse Code's, names them in the
   bridge entry's `env` through `{env_refs}`.
2. *The window's launch.* So the bridge never starts, the daemon tells the CLI
   which registrations to leave out, each time it opens a window from the
   profile. There are two ways (a `list` is not accepted beside a `deny` with
   `args`, since the two would turn off the same bridges from two sets of
   names):
   - `[mcp_registration.deny]` names them without asking the CLI. The daemon
     takes the names of every instance that has a data directory on this host,
     and the default instance, other than the window's own, by name alone (what
     a name is registered to run is never read). Exactly one of:
     - `item`: one JSON value that holds `{server}` and no other placeholder
       (so that it is one JSON value once a name is put in it, for example
       `{"serverName":"{server}"}`). The daemon draws one per name into the
       array `{denied_bridges}` of the launch's `[hooks]` settings (the bundled
       Claude Code profiles name it in their `deniedMcpServers`). An optional
       `without_hooks` carries the same array in settings of their own, for a
       window whose `[hooks]` did not make it into the launch; it spells the
       array as `{denied_bridges}` and needs an `item`. A `.cmd` shim cannot
       take it, since the command interpreter would read its `"`.
     - `args`: launch arguments that hold `{server}`, appended once per name
       (`["--disable-mcp-server", "{server}"]` for Copilot CLI,
       `["--deny", "MCPTool({server}__*)"]` for Grok Build, which has no
       argument that leaves a registered server out, so its servers still
       start and their tools cannot be called, Grok Build 1.0.70). Use `args`
       only for a CLI that hands its MCP servers the window's variables: when
       the arguments would make the launch too long they are left out whole
       (with a warning in the daemon's log), and the first layer is all that is
       left.
   - `[mcp_registration.list]` asks the CLI: the daemon runs `args` after the
     profile's launch argv (with no model or effort added), in the same empty
     folder as the other `[mcp_registration]` commands so it reads only the
     CLI's own settings, and appends `disable` once per server registered
     there that is a yagura bridge for some
     other instance: its name is `yagura` or `yagura-<instance>` with a valid
     instance identifier, **and** the file name of the command it runs is the
     bridge's, whichever side of WSL's it is (`yagura-mcp`, with or without
     `.exe`).
     The server the window's own `[mcp]` injection is named for stays on, and a
     server of your own is never touched. `{server}` is the only placeholder,
     `args` takes none, and `disable` must carry it. The wait for a free slot
     and the listing together are limited to 10 seconds; when the listing
     fails, times out or is not the declared shape, the daemon logs a warning
     and opens the window without turning anything off. A launch too long for
     its `disable` is refused, not trimmed: the names come from the CLI's own
     registrations, a number the user chose. The bundled Codex tables use it,
     since Codex CLI does not start when it is told to turn off a name it has
     no registration for, so the names have to be registrations in the CLI's own
     settings; a server only a folder's settings define is never listed, and
     the bridge's own layer is what takes it out of a window.

   A launch's limit on Windows is 32,766 characters, or 8,191 where the profile's
   program is a `.cmd` / `.bat` shim, counted on the command line as it is
   started. A launch too long even without these arguments is refused before
   the window opens. Two cases the count does not cover, since they lie outside
   what the daemon holds: a shim that expands its own command line to more than the
   interpreter takes, so that the window opens and the CLI ends with the
   interpreter's syntax error (this takes very many other
   instances; the expansion was 68 characters longer than the line in the
   installation measured, and depends on where the CLI is installed), and a bare
   program name the window's `PATH` resolves to a longer path, which can make
   the start fail (`spawn_failed`).

A profile whose `[mcp]` table spells the server name out instead of `{server}`
is left as it is, since the daemon cannot tell which name it injects.

**Out-of-date entries.** When the owned entries no longer match what the
profile would write -- after an update changed them, say -- the daemon writes
them again itself, each time it opens a window from the profile and each time
it lists the rows for Settings > Integrations, but only while the instance is
still registered: a file must hold something this instance's Remove would
take out. That is derived from the table, not from the CLI's name: a
`json_entry` key carrying `{server}` (or any owned key, in a file whose name
carries `{server}`), or the `toml_set` `table` when it carries `{server}` and
the table owns `entries`. Only the owned entries are written, through the same
step Register uses, with `retired` taken out; `add`, `remove` and
`toml_set.values` are left alone, and nothing is written while the claim holds
another value. The listing does this only for a row it reads as registered or
differing. A rewrite waits for a user's Register, Update or Remove for at most
the listing's time limit and otherwise gives up; a window whose entries could
not be written opens without its hooks, and the daemon logs why. See
[Registering from the GUI](../docs/mcp-setup.md#registering-from-the-gui).

**Update and Remove can drop a hand-written value.** A CLI's own `add`
command can rewrite its whole record rather than editing it in place: the
bundled `codex-cli` and `wsl-codex-cli` tables' `add` drops any key its own
`-c mcp_servers.{server}.*` overrides did not set, including a
`tool_timeout_sec` or `env_vars` an earlier `toml_set` edit wrote -- which is why
their `[mcp_registration.toml_set]` writes them back once, right after `add`. Update
checks the claim, then runs the steps of Remove and then those of Register.
Remove runs `remove` (when the CLI has commands), then takes out the owned
entries (`toml_set.entries`, `json_entry`) -- the shared ones by the rule of
[Shared entries and the claim](#mcp-registration) -- and always the
`retired` tables; it leaves `toml_set.values` alone.

## WSL profiles

The five WSL profiles this repository ships (`wsl-claude-code`,
`wsl-codex-cli`, `wsl-copilot-cli`, `wsl-muse-code`, `wsl-grok-build`) start
the CLI with the form below; `wsl-grok-build` runs its overlay door in the same
`bash -lic` statement before the `exec` (see [Launch overlay](#launch-overlay)):

```toml
[command]
windows = ["wsl", "-e", "bash", "-lic", "exec \"$0\" \"$@\"", "claude"]
```

`wsl -e` runs `bash` directly rather than through the distribution's
default shell. `bash -lic` is both a login and an interactive shell, so
both `~/.profile` and `~/.bashrc` run, and the `PATH` they set together --
including an addition a tool such as nvm makes only in `~/.bashrc`, which a
plain login shell does not read -- is used to find the CLI, and its fixed
script `exec "$0" "$@"` replaces bash with the CLI: the element after the script
becomes `$0` (the CLI's name) and every later element -- launch options and
the MCP injection -- reaches the CLI as one argv element each, never split
or expanded. The distribution needs `bash`, and the Linux build of the CLI
installed inside it; see [docs/wsl.md](../docs/wsl.md).

Each of them also converts the paths the daemon hands its CLI with WSL's own
tool ([Host paths](#host-paths)):

```toml
[host_paths]
convert = ["wsl", "-e", "wslpath", "-u", "{path}"]
```

Their `[mcp]` and `[hooks]` tables, where they have them, are written inline
and name no path of a Linux file (the credentials file of a `"launch"` profile
is named by its Windows path, since the Windows `yagura-daemon.exe` and
`yagura-mcp.exe` read it), so opening one of their windows runs no conversion -- except
`wsl-copilot-cli`'s `[hooks]`, a plugin directory Copilot takes only by its
path, and `wsl-muse-code`'s `[mcp]` (`{bridge_json}`) and `[hooks]` (a
managed hooks file Muse takes only by its path), which are converted at each
launch. Their registration rows convert too. Those that read the CLI's own
files -- a registration's, or `wsl-muse-code`'s `absent` guard -- read them
with `[host_paths]`'s `read`.

## Approval-skip flags

Some CLIs accept a flag that skips their own interactive approval prompts
(for example Claude Code's `--dangerously-skip-permissions`, or Codex CLI's
`-a never`). **None of the profiles this repository ships enable one -- that
is a deliberate choice, since shipping a default that bypasses a CLI's own
safety prompts is not something to do silently.** If you want a profile that
does, write your own -- but read that CLI's own documentation for what the
flag does first:

```toml
schema = 1
display_name = "Claude Code (skip permissions)"
detection = "claude-code"

[command]
default = ["claude", "--dangerously-skip-permissions"]
```

## Restoring a window opened from a profile

The session snapshot records, for a window opened from a profile, the
profile's id and the `model` / `effort` values it was opened with, next to
the argv, detection definition and `vendor` it was spawned with. When the
GUI restores such a window, it opens it **from the profile again**, with the
same working directory, name and launch option values, so edits to the
profile since -- and its MCP injection, hooks and `[delivery]` table -- apply to the
restored window.

A window the daemon refuses to open from its profile -- the profile no
longer exists, is disabled (see [Disabling a profile](#disabling-a-profile)),
no longer runs on this operating system, or does not take a recorded value,
among others -- is not opened at all: the GUI never falls back to the saved
argv, which carries none of the profile's injection and would start the very
CLI that was taken away or switched off. Every window a restore could not open
is named in one notice with the daemon's reason (`Not restored (2):
review-pane: unknown launch profile; build-runner: the launch profile is
disabled`); names that do not fit are counted as `+N more` rather than cut.

The saved argv, detection definition and `vendor` are used only for a window
opened from a raw argv, and for one recorded by a daemon from before the
snapshot kept the profile. A window restored that way gets no MCP injection and
takes no part in [delivery](#delivery).
