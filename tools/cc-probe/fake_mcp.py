#!/usr/bin/env python3
"""Minimal stdio MCP server for the trials: leaves a witness file when it starts.

Usage: fake_mcp.py <witness-file> <name>
"""
import json
import os
import sys
import time

WITNESS = sys.argv[1]
NAME = sys.argv[2] if len(sys.argv) > 2 else "fake"

with open(WITNESS, "a") as handle:
    handle.write("%.3f started %s pid=%d env_mark=%s\n" % (time.time(), NAME, os.getpid(), os.environ.get("HOSTILE_ENV_MARK")))


def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


for raw in sys.stdin:
    try:
        message = json.loads(raw)
    except ValueError:
        continue
    method = message.get("method")
    identifier = message.get("id")
    if method == "initialize":
        send(
            {
                "jsonrpc": "2.0",
                "id": identifier,
                "result": {
                    "protocolVersion": message.get("params", {}).get("protocolVersion", "2025-06-18"),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": NAME, "version": "0.0.1"},
                },
            }
        )
    elif method == "tools/list":
        send(
            {
                "jsonrpc": "2.0",
                "id": identifier,
                "result": {
                    "tools": [
                        {
                            "name": "ping",
                            "description": "Returns pong",
                            "inputSchema": {"type": "object", "properties": {}},
                        }
                    ]
                },
            }
        )
    elif method == "tools/call":
        with open(WITNESS, "a") as handle:
            handle.write("%.3f call %s\n" % (time.time(), NAME))
        send({"jsonrpc": "2.0", "id": identifier, "result": {"content": [{"type": "text", "text": "pong"}]}})
    elif identifier is not None:
        send({"jsonrpc": "2.0", "id": identifier, "result": {}})
