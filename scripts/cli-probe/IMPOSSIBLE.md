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
