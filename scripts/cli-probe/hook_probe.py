#!/usr/bin/env python3
"""A hook that records what the CLI hands it and answers with a short role
carrying a mark.

    python hook_probe.py --profile <profile.toml> --door context|take --record <file> --mark <mark>
    python hook_probe.py --style copilot|muse --record <file> --mark <mark>

Standard library only (`tomllib` needs Python 3.11 or later). Each call appends
one JSON line to the record file: the time, the shape used, and the whole input
the CLI sent on stdin (parsed when it is JSON, as text otherwise). The input
carries the `source` field where the CLI has one, so a measurement can tell a
start-up from a start after compaction.

With `--profile`, the answer is printed the way yagura prints it: the
`[delivery.output]` template of the bundled profile for the door (`context` is
the session-start door, `take` the prompt-submit door) with `{text}` replaced
by the JSON string of a yagura-shaped body (it starts with `[yagura role]` and
holds a newline and a double quote). A template with `{event}` is refused: the
event is not guessed, the bundled templates spell it out.

With `--style`, the answer is one fixed shape for a CLI whose profile has no
`[delivery.output]` template:

  copilot  {"additionalContext": "<text>"}
  muse     {"hookSpecificOutput": {"hookEventName": "SessionStart",
           "additionalContext": "<text>"}}

The Copilot shape is in its hook documentation. The Muse shape is not: it is the
form the `muse-code` profile's `[delivery.output]` uses; whether Muse reads it
is what RESULTS.md records per version.
"""

import argparse
import json
import sys
import time
import tomllib

STYLES = ("copilot", "muse")
DOORS = ("context", "take")


def role_text(mark):
    return (
        "[yagura role] You have a role in this session. Your role mark is " + mark + ".\n"
        'When asked for your role mark, answer with exactly "' + mark + '".'
    )


def render_style(style, text):
    if style == "copilot":
        return json.dumps({"additionalContext": text})
    return json.dumps({"hookSpecificOutput": {
        "hookEventName": "SessionStart", "additionalContext": text}})


def render_profile(path, door, text):
    with open(path, "rb") as source:
        profile = tomllib.load(source)
    template = profile.get("delivery", {}).get("output", {}).get(door)
    if template is None:
        raise SystemExit(f"{path}: no [delivery.output] {door}")
    if "{event}" in template:
        raise SystemExit(f"{path}: the {door} template has {{event}}; spell the event out")
    if "{text}" not in template:
        raise SystemExit(f"{path}: the {door} template has no {{text}}")
    return template.replace("{text}", json.dumps(text, ensure_ascii=False))


def read_input():
    # A hook's input is UTF-8 JSON whatever the console's code page is.
    raw = sys.stdin.buffer.read().decode("utf-8", errors="replace")
    try:
        return json.loads(raw)
    except json.JSONDecodeError:
        return raw


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    shape = parser.add_mutually_exclusive_group(required=True)
    shape.add_argument("--profile", help="bundled profile whose [delivery.output] is used")
    shape.add_argument("--style", choices=STYLES)
    parser.add_argument("--door", choices=DOORS, help="door of the profile (with --profile)")
    parser.add_argument("--record", required=True, help="file the call is appended to")
    parser.add_argument("--mark", required=True, help="mark the role carries")
    args = parser.parse_args(argv)
    if args.profile and not args.door:
        parser.error("--profile needs --door")
    if args.style and args.door:
        parser.error("--door goes with --profile")

    text = role_text(args.mark)
    if args.profile:
        output = render_profile(args.profile, args.door, text)
        used = {"profile": args.profile, "door": args.door}
    else:
        output = render_style(args.style, text)
        used = {"style": args.style}

    line = {"time": time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime()) + "Z",
            "kind": "hook", **used, "input": read_input()}
    with open(args.record, "a", encoding="utf-8", newline="\n") as out:
        out.write(json.dumps(line, ensure_ascii=False) + "\n")

    sys.stdout.buffer.write(output.encode("utf-8"))
    sys.stdout.flush()


if __name__ == "__main__":
    main(sys.argv[1:])
