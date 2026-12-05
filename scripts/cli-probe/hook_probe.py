#!/usr/bin/env python3
"""A session-start hook that records what the CLI hands it and answers with a
short role carrying a mark, in the output shape of the chosen CLI.

    python hook_probe.py --style <claude|codex|copilot|muse> --record <file> --mark <mark>

Standard library only. Each call appends one JSON line to the record file: the
time, the style, and the whole input the CLI sent on stdin (parsed when it is
JSON, as text otherwise). The input carries the `source` field where the CLI
has one, so a measurement can tell a start-up from a start after compaction.

Output shapes (what a session-start hook may print to add context):

  claude   plain text on stdout (Claude Code adds a SessionStart hook's
           plain-text stdout to the model's context)
  codex    plain text on stdout (Codex adds it as extra developer context)
  copilot  {"additionalContext": "<text>"} (the only field a sessionStart hook
           output is read for)
  muse     {"hookSpecificOutput": {"hookEventName": "SessionStart",
           "additionalContext": "<text>"}}

The Claude Code, Codex and Copilot shapes are in those CLIs' hook
documentation. The Muse shape is not: no documentation was found, so it is the
form the `muse-code` profile's `[delivery.output]` uses; whether Muse reads it
is what RESULTS.md records per version.
"""

import argparse
import json
import sys
import time

STYLES = ("claude", "codex", "copilot", "muse")


def role_text(mark):
    return (
        "You have a role in this session. Your role mark is " + mark + ". "
        "When asked for your role mark, answer with exactly that text."
    )


def render(style, text):
    if style in ("claude", "codex"):
        return text
    if style == "copilot":
        return json.dumps({"additionalContext": text})
    return json.dumps({"hookSpecificOutput": {
        "hookEventName": "SessionStart", "additionalContext": text}})


def read_input():
    raw = sys.stdin.read()
    try:
        return json.loads(raw)
    except json.JSONDecodeError:
        return raw


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--style", required=True, choices=STYLES)
    parser.add_argument("--record", required=True, help="file the call is appended to")
    parser.add_argument("--mark", required=True, help="mark the role carries")
    args = parser.parse_args(argv)

    line = {"time": time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime()) + "Z",
            "kind": "hook", "style": args.style, "input": read_input()}
    with open(args.record, "a", encoding="utf-8", newline="\n") as out:
        out.write(json.dumps(line, ensure_ascii=False) + "\n")

    sys.stdout.write(render(args.style, role_text(args.mark)))
    sys.stdout.flush()


if __name__ == "__main__":
    main(sys.argv[1:])
