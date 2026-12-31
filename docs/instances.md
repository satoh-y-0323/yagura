# Instances

This is the single specification for yagura's instance mechanism. Where another document (for
example `docs/client-config.md`, `docs/themes.md`, `docs/keymap.md`,
`crates/yagura-daemon/detection/README.md`, `profiles/README.md` or the root `README.md`) shows a
concrete path, that path is the **default instance's** path; this document is where the rule that
derives every instance's path lives.

## What an instance is

One yagura instance owns one IPC endpoint plus one config / state / data directory. Running two
instances at once -- most commonly a work instance (an installed build, used for real sessions)
alongside a development instance (a dev run of a checkout, rebuilt while you work on yagura itself) -- keeps
their windows, their session store and their logs from colliding. Without this separation, starting
a second `yagura-daemon` either fails to bind the one endpoint name that already exists, or, worse,
silently shares the first daemon's session store and discards its previous-session snapshot on
every start.

## Naming an instance: `YAGURA_INSTANCE`

Set the environment variable `YAGURA_INSTANCE` before starting `yagura-daemon` or the GUI. An
instance is carried by the process's environment, so every descendant a daemon spawns (a window's
shell, and anything `yagura-mcp` that shell in turn starts) inherits the same value without yagura
injecting anything -- the same mechanism that carries `YAGURA_STATUS_TOKEN` and `YAGURA_WINDOW_ID` to
the `yagura-mcp` of a window whose profile keeps its credentials in the environment (a window that
hands them over in a file does not use it for those two; see
[Credentials](../profiles/README.md#credentials)).

`yagura-mcp` also takes the instance as an argument, **`--for-instance <registration name>`**
(`yagura` for the default instance, `yagura-<id>` for a named one -- the name the instance registers
under, see [Registering from the GUI](mcp-setup.md#registering-from-the-gui)). The argument wins over
`YAGURA_INSTANCE`. Every registration yagura writes passes it, so a registered bridge always names
the instance it was registered for, whatever environment its CLI starts it in; a bridge you start
yourself may use either. A bridge that runs in a yagura window of another instance than the one its
`--for-instance` names stops instead of serving: see
[Windows and the instance they belong to](#windows-and-the-instance-they-belong-to).

An identifier is accepted when it is **1 to 16 bytes of lowercase ASCII letters (`a`-`z`), ASCII
digits (`0`-`9`) and hyphens (`-`), and starts and ends with a letter or a digit** (a hyphen at
either end is rejected). This is an allow-list, not a blocklist: path separators, `.`, `..`, NUL,
whitespace, the characters Windows reserves in file names, and every non-ASCII byte are rejected
because they are outside the allowed set, not because each is checked individually. Uppercase is
rejected too, even though the character itself is otherwise harmless: Windows pipe names are
case-insensitive but Linux directory names are not, so allowing `Dev` and `dev` to both resolve
would let two instances that think they are distinct share one endpoint while keeping separate
stores.

Leaving `YAGURA_INSTANCE` unset selects the **default instance**, whose endpoint, config, state and
data paths use the plain name `yagura` (see the table below). Setting it to `""` (an empty string)
is **not** the same as leaving it unset: it is rejected as an invalid identifier. This is a deliberate asymmetry
with `YAGURA_PLAYBOOK`, `YAGURA_PROFILES_DIR` and `YAGURA_DETECTION_DIR`, which treat an empty value
as unset -- if `YAGURA_INSTANCE=""` rounded silently to the default instance, a terminal that meant
to start a named instance would instead touch the default one's resources without any indication
that it had done so, which is exactly the accident this mechanism exists to prevent.

## What differs between instances

Every position below is derived from the same rule: wherever the name `yagura` appears as a
directory name, a pipe name, or a socket name, it is replaced by `yagura-<id>` for a named
instance -- except inside a leaf file name, which never changes.

| Resource | Default | `YAGURA_INSTANCE=dev` |
|---|---|---|
| Windows named pipe | `\\.\pipe\yagura-{user_id}` | `\\.\pipe\yagura-dev-{user_id}` |
| Unix socket (primary path) | `{dir}/yagura.sock` | `{dir}/yagura-dev.sock` |
| Unix socket (fallback directory) | `{tmp}/yagura-{user_id}/ipc.sock` | `{tmp}/yagura-dev-{user_id}/ipc.sock` |
| Unix endpoint lock (beside the socket) | `{socket}.lock` | `{socket}.lock` |
| Unix GUI socket (primary path) | `{dir}/yagura.gui.sock` | `{dir}/yagura-dev.gui.sock` |
| Unix GUI socket (fallback directory) | `{tmp}/yagura-{user_id}/gui.sock` | `{tmp}/yagura-dev-{user_id}/gui.sock` |
| Unix GUI lock (primary path) | `{dir}/yagura.gui-claim.lock` | `{dir}/yagura-dev.gui-claim.lock` |
| Unix GUI lock (fallback directory) | `{tmp}/yagura-{user_id}/gui-claim.lock` | `{tmp}/yagura-dev-{user_id}/gui-claim.lock` |
| Windows GUI window (class and title) | `io.github.satoh-y-0323.yagura.gui.{user_id}` | `io.github.satoh-y-0323.yagura-dev.gui.{user_id}` |
| Windows GUI lock (mutex) | `Local\io.github.satoh-y-0323.yagura.gui.{user_id}.claim` | `Local\io.github.satoh-y-0323.yagura-dev.gui.{user_id}.claim` |
| Config root | `<config_base>/yagura` | `<config_base>/yagura-dev` |
| State root (logs) | `<state_base>/yagura/logs` | `<state_base>/yagura-dev/logs` |
| Report folder (the daemon copy CLI hooks run) | `<report_base>/yagura/bin` | `<report_base>/yagura-dev/bin` |
| Data root (session store) | `<data_base>/yagura/yagura.db` | `<data_base>/yagura-dev/yagura.db` |
| Unix session store lock (beside the store) | `<data_base>/yagura/yagura.db.lock` | `<data_base>/yagura-dev/yagura.db.lock` |

In the fallback directory the socket is always `ipc.sock`: the directory already names the
instance, and macOS's long `TMPDIR` leaves no room to repeat the identifier within the socket
path's 104-byte limit. The GUI's names (see [One GUI per instance](#one-gui-per-instance)) put
`.gui` after the instance's name. An identifier cannot hold `.`, so none of them can be spelled
from another instance's names, however one identifier extends the other.

The `yagura.db` file name itself never changes -- it is a leaf file name, not a namespace
directory -- so what changes between instances is which directory holds it, not what it is called
inside that directory. `<config_base>`, `<state_base>` and `<data_base>` are the platform's own
per-user directories (`%LOCALAPPDATA%` on Windows for all three; `~/Library/Application Support` on
macOS; `$XDG_CONFIG_HOME` / `$XDG_STATE_HOME` / `$XDG_DATA_HOME`, each falling back to a directory
under `~`, on other Unix) and are the same for every instance -- only the namespace directory under
them changes. `<report_base>` is `<state_base>` everywhere except macOS, where it is
`$XDG_STATE_HOME`, falling back to `~/.local/state`: a CLI cannot run a hook command whose path
holds the space in `Application Support`.

On Windows the three directories use the app's bundle identifier in place of `yagura`:
`%LOCALAPPDATA%\io.github.satoh-y-0323.yagura` for the default instance and
`%LOCALAPPDATA%\io.github.satoh-y-0323.yagura-dev` for `YAGURA_INSTANCE=dev`. The installer puts
the program itself in `%LOCALAPPDATA%\yagura`, so the two never share a folder, and the
uninstaller's option to delete the app's data removes the default instance's directory. The pipe
names keep `yagura`; the GUI's window and lock use the bundle identifier too.

The GUI's WebView keeps what the GUI remembers in its local storage -- the theme, Focus or Arrange freely,
the width of the sidebar and of the Chat drawer, the notification settings and the last launch
profile used -- and each instance has a WebView store of its own:

- The default instance keeps Tauri's default store, where its preferences have always been.
- A named instance's store is, on Windows, its data directory (WebView2 keeps its data in an
  `EBWebView` folder there), on Linux a `webview` directory inside its data directory, and on
  macOS a WebKit data store whose identifier yagura derives from the instance identifier and
  records in `webview-data-store-id` in the instance's data directory.
- When the GUI cannot work out where its store goes, its WebView keeps nothing after the GUI ends.

Two instances of the same user therefore never overlap: nothing under a named instance's config,
state or data root, no name it binds, and none of its WebView data, is one the default instance --
or any other named instance -- also uses.

## One daemon per instance

An instance has one daemon per user. A daemon started while another one holds the instance's endpoint
ends with exit code 0. On macOS and Linux a daemon also holds the lock beside its session store, so
this is so even when a cleanup removed the socket and its lock from the runtime directory, or when
the second daemon was started with another runtime directory. The running daemon puts back what was
removed within about a second, or once the runtime directory is there again, and the GUI reaches it
again.

- A daemon started with another runtime directory (`XDG_RUNTIME_DIR` on Linux, `TMPDIR` on macOS) than
  the GUI's keeps the session store, so the GUI cannot start one it reaches. Stop that daemon from
  where it was started: `yagura-daemon --shutdown`.
- On a file system that offers no such lock, as some network file systems do, the daemon says so in
  its log and only the endpoint's lock is left.

## One GUI per instance

An instance has one GUI per user. The first GUI of an instance holds the instance's GUI names (see
the table above) for as long as it runs. Starting yagura again for the same instance -- from the
Start menu, an app launcher or a terminal, and whichever build it is -- asks that GUI to come to
the front, and ends with exit code 0 without opening a window. Instances with
different names keep a GUI each.

- A start that meets a GUI that does not answer, for example one whose process is stopped, waits
  with no time limit until that GUI answers or ends. When it ends, one of the waiting starts becomes
  the instance's GUI and the others end.
- When a GUI cannot hold its instance's GUI names, or loses them while it runs, it keeps running
  and a setup-problems notice says that starting yagura again may open a second window. On
  Windows this happens, for example, to a start that cannot open the lock of a GUI running as
  administrator: it opens a GUI of its own.
- **Windows**: the names are per Windows session. Windows Server and Azure Virtual Desktop
  multi-session, where one user can be signed in to two sessions at once, are not covered: each
  session can run a GUI of the same instance. The names live in the session's `Local\`
  namespace: a process of another user in that session, started with `runas` for example, can
  create them first so that the GUI does not start. A request to come forward is a window message,
  which Windows delivers to the GUI only from a process on the same desktop at its integrity level
  or higher; such a process can bring the GUI to the front at one of its windows. Neither reaches
  any data or approval.
- **macOS**: opening yagura from Finder or the Dock while its GUI runs starts no second process:
  macOS brings the running app to the front, and the GUI shows its window again when it is
  minimized. A start from a terminal, or with `open -n`, comes to the GUI as above. If the GUI's
  process is stopped (`kill -STOP`, a debugger) while more than 128 starts
  (`kern.ipc.somaxconn`'s default) wait for it, the starts beyond them, and any later start of
  the instance, go on waiting with no window after the GUI resumes, until it ends.
- **Linux**: a start from a terminal ends without bringing the GUI to the front. GNOME lets an app
  take the front from another one only with the activation token a click of yours gives, and a
  start from a terminal carries none; GNOME may say instead that the window is ready. The `.deb`'s
  desktop entry declares `SingleMainWindow=true`, so in GNOME clicking yagura in the app grid or
  the Dock -- also with the middle button, or with Ctrl held -- brings the open window to the front
  without starting yagura again. Clicking one of yagura's desktop notifications brings the GUI to
  the front, even from a minimized window, because yagura hands the window the activation token
  GNOME sends with the click. GNOME sends one only for a window it matches to a desktop entry, so
  clicking a notification of a GUI with no matching entry installed (`StartupWMClass=yagura-gui`),
  such as a development build on its own, may leave another app in front.

### Desktop notifications and instances

On Windows a notification can be clicked while it is on screen and, in an installed yagura with
its Start menu shortcut, later in the notification center as well (see
[The Windows installer](building.md#building-the-installers)). Clicking one in the notification
center reaches whichever yagura Windows asks, which hands the click to the GUI of the
notification's instance; that GUI comes to the front and goes to the window. When the instance
has no GUI running, a GUI of that instance is started for the click, but only while the
instance's data directory exists: the notification of an instance you have deleted does nothing
and does not create the instance again. A notification shown by a yagura older than this
mechanism does nothing when clicked.

A GUI started for a click runs as the notification's instance (`YAGURA_INSTANCE` is set to it,
and `YAGURA_STORE_DB` is not passed on) in your default environment, as Windows builds it for a
program you start, rather than in the environment of the process Windows started to take the
click. The daemon it starts, and that daemon's windows, start from that environment. When the
default environment cannot be built, the GUI starts from the environment of the process that took
the click with your saved user and system variables laid over it, as a window's command starts. A
daemon that was already running keeps its own environment.

## Relationship to the existing environment variables

Three existing variables -- `YAGURA_PLAYBOOK`, `YAGURA_PROFILES_DIR` and `YAGURA_DETECTION_DIR` --
are read-only inputs: a daemon reads them once at start-up and never writes through them. Sharing
one of them between a work instance and a development instance is harmless, and **works the same
for both the default and a named instance**: if you want two instances to
use the same playbook or the same profiles directory, exporting the variable before starting either
one still does that. A profiles directory given this way answers alone: the bundled profiles are not
laid under it (see [Where profiles live](../profiles/README.md#where-profiles-live)).

`YAGURA_STORE_DB` is different: it names the SQLite database file the daemon opens, and opening it
is not read-only. **A named instance refuses to start while `YAGURA_STORE_DB` is set.** Two daemons
that opened the same database would each hold what looks like an exclusive session store, and the
one that started later would discard whatever previous-session snapshot the one that started first
had saved -- the exact kind of silent data loss instances exist to prevent. The rejection applies
only to a named instance; for the default instance, `YAGURA_STORE_DB` still takes precedence over
the default database path.

"Set" means the variable has a value at all: an **empty string, and a value that is not valid
UTF-8, both count as set**, matching the rule the store path resolution itself already applies when
deciding whether to adopt an override. This is deliberate -- if the two judgments disagreed, a
daemon could refuse to start based on one rule while a value that rule considered unset was still
adopted by the other, letting the very conflict this rejection exists to prevent through anyway.

This rejection applies only to `yagura-daemon`'s `Run` command and to the GUI (which starts a `Run`
daemon on your behalf). **`--shutdown` and the hook doors (`--emit-status`, `--deliver-context`,
`--deliver-take`, `--deliver-wait`, `--report-session` and `--hook`) are never subject to it**,
because none of them opens the session store -- the check exists to protect a resource those
commands never touch. Without this exception, a terminal with both `YAGURA_INSTANCE` and `YAGURA_STORE_DB` set
could start a development instance's daemon (as an accident) but then be unable to stop it again,
since `--shutdown` would refuse for the same reason `Run` did. The rejection's own remedy is
simple either way: unset `YAGURA_STORE_DB` in that terminal and start yagura again.

Only `yagura-daemon`'s `Run` command, and so the GUI starting a daemon, creates an instance's state
folder and, on Unix, its runtime folder. The other commands -- `--shutdown` and the hook doors above
-- find the instance's endpoint without creating anything: aimed at an instance that was never
started, `--shutdown` fails to connect (exit code 1) and a door ends quietly, and neither leaves a
folder with that instance's name behind. Such a command appends to the instance's log when that
log exists and can be opened, and logs nowhere otherwise, since a hook's stderr belongs to the CLI
that runs it.

## Behavior on an invalid identifier

When `YAGURA_INSTANCE` is set but the value is not a valid identifier, no process falls back to the
default instance -- doing so would let a mistyped variable silently touch the wrong instance's
resources, which this mechanism exists to prevent. What each process does instead differs, because
of how each one reaches the person running it:

| Process | Behavior |
|---|---|
| `yagura-daemon` | Writes the reason to stderr and exits with a non-zero status. It never binds an endpoint and never touches the default (or any) config, state or data root. |
| `yagura-mcp` | Same as `yagura-daemon`: writes the reason to stderr and exits non-zero, without connecting to any daemon. This matches the existing fail-closed behavior when the current user's identity cannot be resolved. |
| GUI | **Starts.** A release build's GUI runs with no console (`windows_subsystem = "windows"` on Windows), so stderr reaches nobody; exiting silently would leave the person who started it looking at nothing happening for no visible reason. Instead, the GUI opens with an alert at the top of the window explaining what is wrong and how to fix it (the alert cannot be closed), and does none of the following: it does not spawn or connect to a daemon, it does not read or write the default instance's config, state or data root, and its window title stays the product's own name (it is not the invalid instance's, since none was resolved). |

None of the three ever echoes the rejected value back -- not to stderr, not to a log, and not to
the GUI's alert. What each of them states instead is the rule the value broke (for example, which
characters are allowed) and how to fix it: correct the value, or unset `YAGURA_INSTANCE` to use the
default instance, then start yagura again. The value itself came from an environment variable you
set yourself, and remains readable there (for example with `echo $env:YAGURA_INSTANCE` in
PowerShell) if you need to see it again.

## Windows and the instance they belong to

A window's command can start more yagura: a CLI that reaches yagura through an MCP registration
starts a `yagura-mcp` bridge, a hook runs `yagura-daemon`, and you can start a dev run from the
window's shell. Each of these has to know which instance the window belongs to. Every daemon, the
default instance's too, gives the child of each window it opens two marks (a value the daemon
inherited from an outer window is replaced, never passed on):

| Variable | Value | Read by |
|---|---|---|
| `YAGURA_WINDOW_SERVER` | the registration name of the instance that opened the window: `yagura`, or `yagura-<id>` | the bridge, when it has no `--for-instance`, and the dev run's check |
| `YAGURA_WINDOW_HOST` | the side of the daemon that opened it: `windows`, or `unix` (macOS, Linux, and Linux in WSL) | the bridge, the hook doors and the dev run's check; see [docs/wsl.md](wsl.md#environment-variables) |

On a Windows host both reach a process inside a WSL distribution too, through `WSLENV`. Neither is
used to find an endpoint: a daemon, a door and a bridge find theirs from `YAGURA_INSTANCE` or
`--for-instance` alone, so editing a mark in a window cannot send anything to another daemon. A
profile's `[env]` cannot set either one (nor any other `YAGURA_` variable; see
[`[env]`](../profiles/README.md#env)).

**A bridge stops instead of serving in a window that is not its own.** A bridge started with
`--for-instance <name>`, as every registration yagura writes starts it, compares that name with
the instance of the window it runs in: the window's `YAGURA_INSTANCE`, or the default instance when
it is unset. A different instance, a window of the other side of WSL, or a window whose instance
cannot be read ends the bridge with exit code 1 and one line on stderr
(`yagura-mcp: stepping down: this relay is the registration yagura-dev, but the window belongs to
yagura`). It reads no input and reaches no daemon. Outside a window it serves the instance
`--for-instance` names. This is what keeps a CLI that starts every registered bridge from
connecting a window of one instance to the daemon of another; what each CLI shows for a bridge that
stepped down, and the settings that need an Update, are in
[Limits that apply to every CLI](mcp-setup.md#limits-that-apply-to-every-cli).

A bridge without `--for-instance` (a registration written before this was added, or a
hand-written one) has no name to compare. With `YAGURA_WINDOW_SERVER` set it uses the mark as the
window's name, and otherwise it serves `YAGURA_INSTANCE` as before. A hand-written configuration
should pass `--for-instance <name>` and not write the *value* of `YAGURA_INSTANCE` beside it:
inside a window the bridge reads `YAGURA_INSTANCE` as the window's instance whenever it has a
`--for-instance`, so a value written there is taken for the window's.

**A dev run started from a window stops when it would start the window's own instance.** `npm run
dev` inside a yagura window of the instance `dev` with `YAGURA_INSTANCE=dev`,
or with it unset inside a window of the default instance, would start the instance the window
belongs to. It refuses before building anything, names the instance and prints the three spellings
that start another one:

```
PowerShell: $env:YAGURA_INSTANCE = 'dev'; npm run dev
cmd.exe: set "YAGURA_INSTANCE=dev" && npm run dev
bash: YAGURA_INSTANCE=dev npm run dev
```

(Any other name works; `dev` is the one used throughout this page.) This is a reminder against a
forgotten instance name, not a gate: the window's user can edit both variables. It does not
look further than the variables, so it does not catch:

- a window opened by a daemon of 0.3.0 or earlier, which sets no `YAGURA_WINDOW_SERVER`: with no
  mark, only a window of the default instance (it has `YAGURA_MCP_BRIDGE` and no `YAGURA_INSTANCE`)
  is recognised, and a named instance's window is not. Start such a daemon again from a current
  build to get the check;
- a window of an older yagura that was itself started from a window of this release: an older daemon
  leaves the outer window's mark in place, so the check reads the outer window's instance;
- a window where neither variable arrived: the default instance's daemon found no bridge to name, or
  the CLI's own settings strip the environment of the shells it starts (Codex CLI's
  `shell_environment_policy.inherit = "core"`, Grok Build's `include_only`);
- a window of the other side of WSL. A Linux dev run started in a WSL window of a Windows yagura is
  not refused, because the two sides are different yagura (see
  [Windows and WSL](wsl.md#yagura-on-both-sides)); the same instance name on the two sides is
  still best avoided.

What a window starts belongs to the window: closing it ends the dev run's GUI and daemon with it,
and leaves the other windows and the instance of the window alone (what `close_window` reaches,
and what it cannot, is under [`close_window`](mcp-setup.md#close_window)). This was measured on
Windows (cmd.exe, Git Bash and the Store build of PowerShell 7), in WSL and on macOS, for a dev run
typed in a shell window and for one an AI started in the background from a Claude Code window.

## Working and development instances

The pattern this mechanism is meant for: run an **installed** build of yagura as your working
instance for real sessions, and a **dev run** of your checkout (`npm run dev`) as your development
instance while you work on yagura itself.

```powershell
# work instance: the installed build, unset YAGURA_INSTANCE (the default instance)
# started normally, e.g. from the Start menu

# development instance, from a separate terminal in gui/
$env:YAGURA_INSTANCE = 'dev'
npm run dev

# or start the GUI a dev run built, from the repository root, without tauri dev
.\target\dev-run\debug\yagura-gui.exe
```

On macOS and Linux, the development instance is started the same way from a shell:

```sh
YAGURA_INSTANCE=dev npm run dev                  # in gui/
YAGURA_INSTANCE=dev ./target/dev-run/debug/yagura-gui   # or this, from the repository root
```

`target/` is the cargo target directory's default. What a dev run builds, and how to restart its
daemon after changing the daemon, is in
[Running a development build](building.md#running-a-development-build).

To develop yagura in a window of the work instance, type the same line there: `YAGURA_INSTANCE=dev`
starts the development instance, and without it the dev run refuses (see
[Windows and the instance they belong to](#windows-and-the-instance-they-belong-to)). Use a
different name for a development instance than any instance of yagura running inside WSL's Linux
(see [Windows and WSL](wsl.md#yagura-on-both-sides)).

Stopping the development instance's daemon (`$env:YAGURA_INSTANCE='dev'; yagura-daemon --shutdown`
in PowerShell, `YAGURA_INSTANCE=dev yagura-daemon --shutdown` in a Unix shell) never affects the
work instance's windows, database, or logs, and vice versa: the two share no
endpoint, no config file, no session store, and no log file. See [`docs/mcp-setup.md`](mcp-setup.md)
for connecting an MCP client to a specific instance's `yagura-mcp` bridge.
