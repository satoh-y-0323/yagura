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

(No entries yet.)
