#!/usr/bin/env python3
"""A stdio MCP server that answers one fixed mark, for measuring how a CLI
registers and starts MCP servers.

    python server.py --record <file> --mark <mark> [--name <name>] [--tool <tool>]

It speaks newline-delimited JSON-RPC on stdin/stdout (the MCP stdio
transport) and uses the standard library only. Every `initialize` and every
call of the tool appends one JSON line to the record file, so a measurement can
tell "the CLI started this server" from "the model called its tool".

The tool is named `probe_read_mark` by default, deliberately unlike a real
product's tool names, so a model that answers from the tool's result cannot be
confused with one that answered from its own context.
"""

import argparse
import json
import sys
import time

PROTOCOL_FALLBACK = "2025-06-18"


def parse_args(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--record", required=True, help="file the events are appended to")
    parser.add_argument("--mark", required=True, help="text the tool answers with")
    parser.add_argument("--name", default="cli-probe", help="server name reported to the client")
    parser.add_argument("--tool", default="probe_read_mark", help="name of the one tool")
    return parser.parse_args(argv)


def record(path, name, event, **fields):
    line = {"time": time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime()) + "Z",
            "kind": "server", "server": name, "event": event, **fields}
    with open(path, "a", encoding="utf-8", newline="\n") as out:
        out.write(json.dumps(line, ensure_ascii=False) + "\n")


def reply(request_id, result=None, error=None):
    message = {"jsonrpc": "2.0", "id": request_id}
    if error is not None:
        message["error"] = error
    else:
        message["result"] = result
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def handle(args, request):
    method = request.get("method")
    request_id = request.get("id")
    params = request.get("params") or {}
    if method == "initialize":
        record(args.record, args.name, "initialize")
        reply(request_id, {
            "protocolVersion": params.get("protocolVersion", PROTOCOL_FALLBACK),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": args.name, "version": "1"},
        })
    elif method == "tools/list":
        reply(request_id, {"tools": [{
            "name": args.tool,
            "description": "Returns the fixed mark of this probe server.",
            "inputSchema": {"type": "object", "properties": {}},
        }]})
    elif method == "tools/call":
        if params.get("name") != args.tool:
            reply(request_id, error={"code": -32602, "message": "unknown tool"})
            return
        record(args.record, args.name, "tool_call", tool=args.tool)
        reply(request_id, {"content": [{"type": "text", "text": args.mark}], "isError": False})
    elif method == "ping":
        reply(request_id, {})
    elif request_id is not None:
        reply(request_id, error={"code": -32601, "message": "method not found"})


def main(argv):
    args = parse_args(argv)
    for raw in sys.stdin:
        raw = raw.strip()
        if not raw:
            continue
        try:
            request = json.loads(raw)
        except json.JSONDecodeError:
            continue
        if isinstance(request, dict):
            handle(args, request)


if __name__ == "__main__":
    main(sys.argv[1:])
