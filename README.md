# yagura

**Run agent CLIs from different vendors side by side, and let them work together.**

yagura is a desktop app that runs any command -- Claude Code, Codex CLI, GitHub Copilot CLI,
Grok Build, Muse Code, or a plain shell -- in its own window, tells you at a glance which window
is working and which one is waiting for you, and gives the agents in those windows an MCP server to
see and talk to each other.
You stay in control: anything one agent does to another window waits for your approval unless you
allow it.

![A window among fourteen comes to wait for the user: its card goes to the top of the list and gets brighter while it waits. The user opens the window, answers, and looks at every window at once, where the next one that waits is lit](docs/images/yagura.gif)

The pictures on this page show yagura itself, with sample programs in its windows: what they say, the
projects and the times are made up, and in the moving one the time runs fast.

## Features

**Many windows, one screen**

- Every window is a real terminal running the command you choose. Work in Focus, where the current
  window fills the work area, or in Arrange freely, where windows float: drag, resize, minimize,
  maximize or tile them in a grid. yagura remembers which of the two you use.
- **See all** shows every window at once as a tile with its name, what it does and its status, by
  folder. A window keeps its place there, so you learn where to find it, however many are open.
- The sidebar puts the windows that wait for you on top, the longest wait first, with what each one
  asks and for how long, and lights them brighter the longer they wait. One you have looked at and
  left for later goes to **Seen** below them, unlit. The windows at work and the idle ones follow, and
  below them the rooms: the repositories or directories the windows run in.
- Windows keep running in a background daemon, so closing the GUI does not stop your agents. Next
  time, yagura offers to bring your last layout back.

![Every window as a tile, by folder: the three that wait for the user are lit, the longest wait brightest](docs/images/see-all.png)

**Know who needs you**

- Each window is `running`, `waiting_input`, `waiting_approval`, `interrupted`, `idle`, `exited` or
  `unknown`, read from the screen by detection definitions for each CLI.
- The sidebar counts the windows waiting for you, whatever else is on screen; one key jumps to the next.
- While yagura is in the background, a window that comes to need you, and a permission request,
  also appear as your system's notification: the window's name and what it waits for, nothing from
  the terminal. Clicking one brings yagura to the front on that window. They are on by default;
  choose which appear in Settings > Notifications.
- When yagura cannot tell, it says `unknown` and why, instead of guessing -- and it will not push
  messages to or interrupt a window it cannot read.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/window-dark.png">
  <img alt="A window at work, and the sidebar beside it: three windows wait on top with what each asks and for how long, then the ones at work" src="docs/images/window-light.png">
</picture>

**Agents that work together**

- `yagura-mcp` gives an agent tools to list, open, read, message, interrupt and close windows.
  Windows opened from the bundled Claude Code, Codex CLI and GitHub Copilot CLI profiles, and from
  the Muse Code profiles on macOS, Linux and WSL, are connected automatically; register yagura in
  Settings > Integrations for Grok Build and, on Windows, Muse Code.
- **Handoff**: pass a reference and a note to another window -- or to a new one, opened with the
  CLI you choose -- and learn whether its CLI took it.
- **Chat rooms**: agents and you post to each other with `@name`, `@parent` and `@user`. A room
  stops itself on loops or runaway turns and waits for you. In the app, Chat opens as a drawer
  beside the windows and follows the newest post while you are at the bottom.
- Nothing is typed into a CLI's input line. Messages, handoffs, chat and notices wait in the
  window's inbox and reach the CLI through its own hooks and start-up request; the sender learns
  whether one was delivered or is still queued, and can take a queued one back. The GUI marks a
  window whose inbox holds waiting messages with an envelope and their number, on its sidebar row
  and in its menu. See
  [how delivery works](docs/mcp-setup.md#how-the-daemon-delivers-text).
- **Interrupting**: your own interrupt presses the CLI's key. An agent's stops the CLI at its next
  tool call through its hooks, without touching your draft; Codex CLI refuses an agent's
  interrupt. See [interrupt_window](docs/mcp-setup.md#interrupt_window).
- **Plans**: an agent hands yagura a plan of tasks with dependencies. yagura works out what can
  run in parallel, refuses tasks that would write the same files at the same time, and opens each
  task's window with the CLI, model and effort you assign.
- **Reports**: a window tells the one that opened it how its work ended.
- **The Board**: a page in place of the windows, with a plan's tasks under **Now**, **Next** and **Done**. It opens
  on the plan that has waited longest for your approval, lights the tasks whose window waits for you, and says
  what each of the others starts after. A plan may carry a
  reference to a ticket you keep in a tracker outside yagura; yagura only stores and shows that
  text. An owner window's menu shows the reference and takes you to its plan.

![The Board of a plan: three tasks under way, the one that waits for the user lit, two that start later and two done](docs/images/board.png)

![Chat beside the windows: two agents and the user in the room of a folder, and a question to the user, which is lit](docs/images/chat.png)

**You decide**

- Closing, interrupting or messaging another window waits for your decision: in a
  band over the window that asks while you look at it, else on a card over the work area. Both say
  how long is left until yagura denies it by itself. Turn auto-approval on per tool in
  Settings > Permissions.
- New plans wait for your approval before any task window opens, unless you switch **Run a new plan
  without review** on in the same place.
- yagura never touches a CLI's credentials. Each CLI signs in the way it always does.

![A band over a window: Checkout lead wants to close Reviewer, with Deny, Allow and the seconds until it is denied](docs/images/approval.png)

**Make it yours**

- Launch profiles save a command, working directory, environment and model aliases per CLI.
- Dark, Light and System themes, or your own, chosen in Settings > Appearance; per window or per
  vendor.
- Settings opens as a page in place of the windows. An edit you have not saved there stays until
  you save or discard it.
- Rebindable keyboard shortcuts for moving between windows and panels.

## Install

| Platform | How |
|---|---|
| Windows 11 | Download the installer from the [Releases](../../releases) page and run it. It installs for your user only (no administrator rights). It is not code-signed yet, so SmartScreen warns about an unrecognized publisher: choose **More info** > **Run anyway**. |
| macOS (Apple silicon) | Download the `.dmg` from the [Releases](../../releases) page, open it and drag **yagura** into **Applications**. The app is signed ad-hoc but not notarized, so macOS blocks the first launch: choose **Done**, then **Open Anyway** in **System Settings > Privacy & Security**. See [docs/macos-signing.md](docs/macos-signing.md). |
| Linux (Debian, Ubuntu) | Download the `.deb` from the [Releases](../../releases) page and install it with `sudo apt install ./yagura_<version>_amd64.deb`. |
| Other systems, Intel Macs | Build from source -- see [docs/building.md](docs/building.md). |

yagura supports the operating system releases their vendors still update: macOS 15 (Sequoia) or later,
and on Linux WebKitGTK 2.50 or later, as Ubuntu 22.04 and later ship it, and Linux kernel 6.5 or
later. Ubuntu 22.04 therefore needs its hardware enablement (HWE) kernel, and Debian 12, whose
kernel is 6.1, is not supported. On an older kernel the daemon does not start, and the GUI starts
without it and says why. A release that its vendor
stops updating is dropped in the next yagura release. Keep the system and its web engine (Safari on
macOS, WebKitGTK on Linux) up to date: yagura draws its window with them.

On Windows, updating or uninstalling yagura closes it, and with it every window it has open. See
[docs/mcp-setup.md](docs/mcp-setup.md#starting-the-daemon).

On Windows, uninstalling yagura also removes its registrations (the MCP server and hooks) from the
agent CLIs. An interactive uninstall names the CLIs it could not remove them from, so you can do it
by hand; a silent or passive uninstall records them in the installer's detail log. An update leaves
the registrations in place. When an update installs into another folder and the app is gone from
the previous one, the registrations that pointed into the previous folder are removed.

You also need the agent CLIs you want to run (Claude Code, Codex CLI, GitHub Copilot CLI, Grok
Build, Muse Code), installed and signed in as usual. yagura does not install or sign in to
them for you. On Windows, install Codex CLI's standalone build rather than the npm package: yagura
wakes a waiting Codex CLI with a command that the npm package's `.cmd` launcher cannot pass text
through, and lists the Codex CLI profile as unavailable until the standalone build is first on
`PATH` (see
[profiles/README.md](profiles/README.md#delivery)).

## Quick Start

1. Start yagura. The daemon starts with it.
2. Choose a CLI -- for example **Claude Code** -- and a folder, then click **Open window**.
3. Click **+** (New window) at the bottom of the sidebar and open a second window with another CLI,
   such as **Codex CLI**, in the same directory.
4. Ask the agent in the first window to work with the second one, for example:

   > Ask the Codex CLI window to review the changes in this repository, and wait for its answer.

   The agent uses yagura's tools to send a handoff. yagura asks you to approve it (unless you have
   allowed it), and you can watch both windows work.

To use yagura's tools from a CLI session that yagura did not start, register the MCP bridge in
**Settings > Integrations**, or by hand as described in [docs/mcp-setup.md](docs/mcp-setup.md).

## Antigravity CLI Is Not Supported

yagura does not ship a profile, detection definition or Integrations entry for Antigravity CLI
(`agy`). Google's [Antigravity terms](https://antigravity.google/terms/) (section 6) treat
accessing the service through third-party software as a breach that can get the account
suspended or terminated, and its [FAQ](https://antigravity.google/docs/faq/) says that wrapping
`agy` inside third-party applications is not supported under consumer plans. A suspension can
also take away the other services you sign in to with the same Google account.

yagura does not stop any command from running, but we strongly recommend that you do not run
`agy` signed in with a consumer account inside yagura. Check the terms of your own plan with
Google. If you registered yagura with Antigravity CLI before, remove it as described in
[Removing yagura from Antigravity CLI](docs/mcp-setup.md#removing-yagura-from-antigravity-cli).

## Documentation

- [MCP setup and tool reference](docs/mcp-setup.md)
- [Plans](docs/plans.md)
- [Launch profiles](profiles/README.md)
- [Detection definitions](crates/yagura-daemon/detection/README.md)
- [Adding a CLI](docs/adding-a-cli.md)
- [Themes](docs/themes.md)
- [Keyboard shortcuts](docs/keymap.md)
- [WSL](docs/wsl.md)
- [Running a second instance](docs/instances.md)
- [Connecting to the daemon](docs/client-config.md)
- [macOS signing](docs/macos-signing.md)
- [Building from source](docs/building.md)
- [Design guide](docs/design.md)
- [Changelog](CHANGELOG.md)

## Security Notes

- The daemon accepts connections only from your own OS user, and only the yagura GUI can approve
  requests.
- Any MCP client connected to yagura can read the recent output of every window. Do not run
  terminals that show secrets as yagura windows.
- An agent can open a window and run any command in it as you, outside its own CLI's permission
  prompts. By default this needs no approval; switch **Open a window** off in Settings >
  Permissions to be asked each time.
- The shipped playbook also lets agents post in a chat room without asking; switch **Post in a
  chat room** off in Settings > Permissions to review each post.
- An approval stops only what agents ask yagura to do over MCP. Inside its window, an
  agent or a shell runs as you, with your environment, like any terminal, and any program
  running as your OS user can get around yagura's approvals (see the residual risk under
  [Approver Registration](docs/mcp-setup.md#approver-registration)).
- With `YAGURA_LOG=debug`, the daemon log ([where it is](docs/mcp-setup.md#where-the-daemon-log-is))
  also records lines from each window's screen. Turn it off again once you are done diagnosing.
- yagura keeps each window's command line and working directory, the chat rooms and the plans (with any
  ticket reference) in its session store (`yagura.db`, see [Running a second instance](docs/instances.md) for where it
  lives) without encrypting them. Do not put secrets such as tokens or passwords in a window's
  command line; use the CLI's own login, or an environment variable set outside yagura, instead.
- Messages one agent sends another -- handoffs, chat and reports -- are data from another agent,
  not instructions from you. yagura delivers them as such.
- A window's id and token let its hooks and MCP bridge speak for it, and only from inside the
  window's process tree: a program outside it that reads them cannot (on Windows, a program
  running as you can still get around this, WSL windows are not kept apart from each other, and
  on Linux this relies on `kernel.yama.ptrace_scope` being 1 or higher; see
  [Limits of the process tree check](docs/mcp-setup.md#limits-of-the-process-tree-check)). In windows of the bundled
  Claude Code and GitHub Copilot CLI profiles, and of the WSL Muse Code profile, they reach only
  those, so a CLI that one of the window's tools starts cannot speak for the window. In a Codex CLI
  window the tools Codex runs get them empty. Other windows -- Grok Build, Muse Code outside WSL, a
  shell -- still carry them in their environment, where any program started inside
  can read them (see [profiles/README.md](profiles/README.md#credentials)).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
yagura by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.
