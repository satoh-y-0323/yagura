# Impossible so far

What a CLI could not do in a measurement, kept per CLI and version so a later version can be checked
against it. An entry is a fact about the version named; it is removed or marked fixed only by a
measurement of a later version.

Each entry has four parts:

- **Task**: what was to be achieved (for example, "the role is still known after compaction").
- **Prompt**: the exact request sent (a file in `steps/`, or the text).
- **Context**: how the CLI was started (the form from `README.md`), the OS, and what the hook or
  server record showed.
- **Failed check**: which check failed (the mark missing from the answer, no `hook` line after
  `/compact`, an `initialize` line for a server that was meant to be off, ...).

Template:

```
## <CLI> <version> (<OS>, <date>)

- Task:
- Prompt:
- Context:
- Failed check:
- Returns when: <the version change or documented event that would make it worth measuring again>
```

## Copilot 1.0.121 (Linux under WSL2, 2026-12-06)

- Task: the session-start hook runs again after the conversation is compacted, so a role given by the
  hook is given again.
- Prompt: a neutral turn ("Without using any tool, reply with the single word OK."), `/compact`, then
  `steps/3-after-compaction.txt`, then the same request without the "without any tool" clause.
- Context: `copilot --plugin-dir <plugin> --model auto`, the plugin holding `hooks.json` with a
  `sessionStart` entry that runs `hook_probe.py --style copilot`. The hook record had one line (source
  `new`) before `/compact` and still one line after the compaction and the two later requests; the
  CLI's own event log had one `sessionStart` hook run in the session.
- Failed check: no second `hook` line after `/compact`. The role was still answered afterwards because
  the compaction summary carried the mark; when the mark was not in the summary (the notice-only run
  in `RESULTS.md`) the model fetched it again with the tool by itself.
- Returns when: the Copilot version changes, or its hooks documentation lists an event or a `source`
  value for the start after compaction.

## Grok Build 1.0.106 (Windows and Linux under WSL2, 2026-12-10)

- Task: wake a Grok Build window that is waiting for input from a process outside the window, in a
  form where the host owns what the path needs (the leader) per window and can clean it up when the
  window ends.
- Prompt: a short request sent with `session/prompt` by a separate ACP client (not kept in `steps/`).
- Context: the window ran `grok --leader --leader-socket <path> -s <session>`; the sender was a
  separate process, `grok agent --leader --leader-socket <path> stdio`, sending `initialize`,
  `session/resume` and `session/prompt`. Measured on Windows (1.0.106) and Linux under WSL2 (1.0.104 at
  the first run, updated to 1.0.106 by itself during the measurements). On macOS (1.0.106) only how
  the leader outlives the window, `grok leader kill`, a connect-and-close on the leader socket (the
  leader stayed up) and the absence of a `{socket}.daemon` file were measured; the wake path itself
  was not measured on macOS. What held:
  - The waiting window woke, and the request and the answer appeared in the window (Windows, WSL2).
    On Windows the window's `user_prompt_submit` and `stop` hooks also ran; on WSL2 the hooks were not
    recorded.
  - On Windows, `session/resume` and `session/prompt` were accepted before the session's first turn.
  - Acceptance shows as the ACP-standard `user_message_chunk`; a queued request does not show it until
    it starts running (OS not recorded).
  - The turn ran to the end when the sender disconnected after acceptance (Windows, WSL2). On Windows
    a queued request stayed queued after the sender disconnected and ran after the earlier turn.
  - On Windows, when the woken turn asked for permission, the card appeared in the window and the user
    could answer it; a sender still connected also received the permission request.
  - On Windows the leader socket is a named pipe whose DACL gives the owner, SYSTEM and Administrators
    full access and Everyone and ANONYMOUS LOGON read only. A read-only connection could not register
    (it received only a `Registration timeout` error and was closed) and no session content reached it
    while other requests ran; a read-write open was denied. This was simulated with a restricted token
    that made the own user SID and Administrators deny-only; another user's account was not measured.
  - On WSL2 (1.0.104) `session/resume` returned `-32602` (session load was superseded), and the
    following `session/prompt` was still accepted and ran.

  yagura did not adopt this path: each fix to contain the leader added a new mechanism, and every gap
  found came from the long-lived sender process. A Grok Build window stays without an outside wake; a
  message waits until the user sends the next turn.
- Failed check:
  - The bundled guides document leader mode and the ACP session methods, but not a separate ACP client
    sending to a session open in a TUI window and the turn running in that window. `--leader-socket`
    and the socket naming are described in the CLI help.
  - With a sender connected, when the window's leader was killed, which process started the next
    leader differed between two runs (WSL2, by the new leader's parent PID): the sender the first time,
    the window the second time.
  - A leader started by the sender has no `YAGURA_WINDOW_ID` in its environment (WSL2, read from
    `/proc/<pid>/environ`).
  - On Windows, when a leader outside the window was listening first, the window connected to it and
    the window's hooks ran in that leader without `YAGURA_WINDOW_ID` (Windows, from the hook record;
    which leader runs the hooks was not measured on Linux).
  - `grok leader kill --leader-socket <A>` also stopped leaders other than A (WSL2, macOS, with sockets
    named `~/.grok/leader-*.sock`).
  - A leader the window started on a socket with another name was not found by `grok leader list` or
    `kill` (WSL2). On Windows, with the socket named as the help suggests, `grok leader list` showed it
    as Stale and `info` reported it unreachable.
  - On Windows, passing `\\.\pipe\<name>` to the window started no leader, and the window ran without
    one and showed no error.
  - A sender started on a socket nobody listened on created a resident leader
    (`--no-exit-on-disconnect`) (Windows, WSL2). On Windows, after the window closed, a sender still
    connected started a new leader as its own child.
  - The leader outlived the window on WSL2 (the window closed, or stopped with SIGTERM) and on macOS
    (the leader had its own process group and stayed with parent PID 1 after the window got SIGHUP).
    On Windows the leader ended with the window.
- Returns when: the official documentation describes sending from another client to a session open in
  a window, or documents which process restarts the leader, or `grok leader kill` can stop the leader
  of one socket only.
