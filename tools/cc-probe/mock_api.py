#!/usr/bin/env python3
"""Simulated Messages API, on the loopback interface only.

Used to test the real `claude` binary without a model, without quota and without credentials:
ANTHROPIC_BASE_URL points here and the model follows a pre-written scenario.

A user message containing `SCENARIO:<name>` selects the scenario. The current step is
the number of assistant replies already present after that message.
Without a tag (titles, suggestions, internal summaries), the reply is generic.
"""
import argparse
import json
import os
import re
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# `anthropic-ratelimit-unified-*` headers to attach to every response, to see what Claude Code does with them (`rate_limit_event`
# event in stream-json). MOCK_RATELIMIT variable: a JSON object {header: value}. Empty by default.
RATELIMIT = json.loads(os.environ.get("MOCK_RATELIMIT") or "{}")

TAG = re.compile(r"SCENARIO:([A-Za-z0-9_.-]+)")


def text_of(content):
    if isinstance(content, str):
        return content
    out = []
    for block in content or []:
        if isinstance(block, dict) and block.get("type") == "text":
            out.append(block.get("text", ""))
    return "\n".join(out)


def find_tag(messages):
    for index in range(len(messages) - 1, -1, -1):
        message = messages[index]
        if message.get("role") != "user":
            continue
        match = None
        for match in TAG.finditer(text_of(message.get("content"))):
            pass
        if match:
            return match.group(1), index
    return None, None


def last_user_text(messages):
    for message in reversed(messages):
        if message.get("role") == "user":
            text = text_of(message.get("content"))
            if text:
                return text
    return ""


class State:
    def __init__(self, scenarios_path, log_dir):
        self.scenarios_path = scenarios_path
        self.log_dir = log_dir
        self.lock = threading.Lock()
        self.count = 0
        os.makedirs(os.path.join(log_dir, "requests"), exist_ok=True)
        self.log = open(os.path.join(log_dir, "mock.jsonl"), "a", buffering=1)

    def scenarios(self):
        try:
            with open(self.scenarios_path) as handle:
                return json.load(handle)
        except (OSError, ValueError):
            return {}

    def record(self, entry, body=None):
        with self.lock:
            self.count += 1
            entry["n"] = self.count
            self.log.write(json.dumps(entry, ensure_ascii=False) + "\n")
            if body is not None:
                path = os.path.join(self.log_dir, "requests", "%04d.json" % self.count)
                with open(path, "w") as handle:
                    json.dump(body, handle, ensure_ascii=False, indent=1)


def plan_response(state, body):
    """Returns (blocks, stop_reason, delay, stream parameters)."""
    messages = body.get("messages") or []
    system_text = json.dumps(body.get("system") or "")
    if "decide which of four states" in system_text:
        # End-of-turn classification of a background session (side request from Claude Code).
        verdict = {"state": "done", "detail": "simulated trial finished", "tempo": "idle", "output": {"result": "simulated trial"}}
        return [{"type": "text", "text": json.dumps(verdict)}], "end_turn", 0.0, {}, "side:state-classifier", None
    if not body.get("tools") and (body.get("max_tokens") or 0) <= 4096:
        # Other side requests (title, line summary, suggestion): never a scenario here.
        return [{"type": "text", "text": "Simulated side reply."}], "end_turn", 0.0, {}, "side:other", None
    name, index = find_tag(messages)
    scenario = state.scenarios().get(name) if name else None
    if scenario is None:
        last = last_user_text(messages).lower()
        if "summary" in last or "summar" in text_of(body.get("system") if isinstance(body.get("system"), str) else "").lower():
            text = "<analysis>simulated</analysis>\n<summary>Simulated summary of the conversation.</summary>"
        else:
            text = "OK (simulated reply)."
        return [{"type": "text", "text": text}], "end_turn", 0.0, {}, name, None
    step = sum(1 for m in messages[index + 1 :] if m.get("role") == "assistant")
    steps = scenario.get("steps", [])
    if step < len(steps):
        current = steps[step]
        blocks = current.get("blocks", [])
        stop = "tool_use" if any(b.get("type") == "tool_use" for b in blocks) else "end_turn"
        return blocks, stop, current.get("delay", 0.0), current.get("stream", {}), name, step
    text = scenario.get("final", "Done (simulated reply).")
    return [{"type": "text", "text": text}], "end_turn", 0.0, {}, name, step


def estimate_tokens(body):
    return max(1, len(json.dumps(body.get("messages") or [])) // 4)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "mock"

    def log_message(self, *args):
        return

    def _read(self):
        length = int(self.headers.get("content-length") or 0)
        raw = self.rfile.read(length) if length else b""
        try:
            return json.loads(raw or b"{}")
        except ValueError:
            return {}

    def _json(self, code, payload):
        data = json.dumps(payload).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.send_header("request-id", "req_mock_" + uuid.uuid4().hex[:12])
        for k, v in RATELIMIT.items():
            self.send_header(k, str(v))
        self.send_header("connection", "close")
        self.end_headers()
        self.wfile.write(data)
        self.close_connection = True

    def do_HEAD(self):
        self.send_response(200)
        self.send_header("content-length", "0")
        self.end_headers()

    def do_GET(self):
        self.server.state.record({"t": time.time(), "method": "GET", "path": self.path})
        self._json(404, {"type": "error", "error": {"type": "not_found_error", "message": "mock"}})

    def do_POST(self):
        state = self.server.state
        body = self._read()
        path = self.path.split("?")[0]
        if path.endswith("/messages/count_tokens"):
            state.record({"t": time.time(), "method": "POST", "path": self.path, "kind": "count_tokens"})
            self._json(200, {"input_tokens": estimate_tokens(body)})
            return
        if not path.endswith("/messages"):
            state.record({"t": time.time(), "method": "POST", "path": self.path, "kind": "other"})
            self._json(404, {"type": "error", "error": {"type": "not_found_error", "message": "mock"}})
            return
        blocks, stop, delay, stream_opts, name, step = plan_response(state, body)
        tools = body.get("tools") or []
        state.record(
            {
                "t": time.time(),
                "method": "POST",
                "path": self.path,
                "kind": "messages",
                "model": body.get("model"),
                "stream": bool(body.get("stream")),
                "max_tokens": body.get("max_tokens"),
                "n_messages": len(body.get("messages") or []),
                "tool_names": [t.get("name") for t in tools],
                "scenario": name,
                "step": step,
                "stop": stop,
                "last_user": last_user_text(body.get("messages") or [])[:300],
                "auth_scheme": (self.headers.get("authorization") or "").split(" ")[0],
                "has_x_api_key": bool(self.headers.get("x-api-key")),
                "beta": self.headers.get("anthropic-beta"),
            },
            body,
        )
        if delay:
            time.sleep(delay)
        message_id = "msg_mock_" + uuid.uuid4().hex[:16]
        usage_in = estimate_tokens(body)
        content = []
        for block in blocks:
            if block.get("type") == "tool_use":
                content.append(
                    {
                        "type": "tool_use",
                        "id": "toolu_mock_" + uuid.uuid4().hex[:16],
                        "name": block["name"],
                        "input": block.get("input", {}),
                    }
                )
            else:
                content.append({"type": "text", "text": block.get("text", "")})
        usage_out = 12 + sum(len(json.dumps(c)) // 4 for c in content)
        if not body.get("stream"):
            self._json(
                200,
                {
                    "id": message_id,
                    "type": "message",
                    "role": "assistant",
                    "model": body.get("model"),
                    "content": content,
                    "stop_reason": stop,
                    "stop_sequence": None,
                    "usage": {
                        "input_tokens": usage_in,
                        "output_tokens": usage_out,
                        "cache_creation_input_tokens": 0,
                        "cache_read_input_tokens": 0,
                    },
                },
            )
            return
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("cache-control", "no-cache")
        self.send_header("request-id", "req_mock_" + uuid.uuid4().hex[:12])
        for k, v in RATELIMIT.items():
            self.send_header(k, str(v))
        self.send_header("connection", "close")
        self.end_headers()
        self.close_connection = True

        def emit(event, data):
            self.wfile.write(("event: %s\ndata: %s\n\n" % (event, json.dumps(data))).encode())
            self.wfile.flush()

        chunk_count = int(stream_opts.get("chunks", 3))
        interval = float(stream_opts.get("interval", 0.03))
        try:
            emit(
                "message_start",
                {
                    "type": "message_start",
                    "message": {
                        "id": message_id,
                        "type": "message",
                        "role": "assistant",
                        "model": body.get("model"),
                        "content": [],
                        "stop_reason": None,
                        "stop_sequence": None,
                        "usage": {
                            "input_tokens": usage_in,
                            "output_tokens": 1,
                            "cache_creation_input_tokens": 0,
                            "cache_read_input_tokens": 0,
                        },
                    },
                },
            )
            for index, block in enumerate(content):
                if block["type"] == "text":
                    emit(
                        "content_block_start",
                        {"type": "content_block_start", "index": index, "content_block": {"type": "text", "text": ""}},
                    )
                    text = block["text"]
                    size = max(1, len(text) // max(1, chunk_count))
                    for start in range(0, len(text), size):
                        emit(
                            "content_block_delta",
                            {
                                "type": "content_block_delta",
                                "index": index,
                                "delta": {"type": "text_delta", "text": text[start : start + size]},
                            },
                        )
                        time.sleep(interval)
                else:
                    emit(
                        "content_block_start",
                        {
                            "type": "content_block_start",
                            "index": index,
                            "content_block": {"type": "tool_use", "id": block["id"], "name": block["name"], "input": {}},
                        },
                    )
                    raw = json.dumps(block["input"])
                    middle = len(raw) // 2
                    for part in (raw[:middle], raw[middle:]):
                        emit(
                            "content_block_delta",
                            {
                                "type": "content_block_delta",
                                "index": index,
                                "delta": {"type": "input_json_delta", "partial_json": part},
                            },
                        )
                emit("content_block_stop", {"type": "content_block_stop", "index": index})
            emit(
                "message_delta",
                {
                    "type": "message_delta",
                    "delta": {"stop_reason": stop, "stop_sequence": None},
                    "usage": {"output_tokens": usage_out},
                },
            )
            emit("message_stop", {"type": "message_stop"})
        except (BrokenPipeError, ConnectionResetError):
            state.record({"t": time.time(), "kind": "client_disconnected", "scenario": name, "step": step})


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--scenarios", required=True)
    parser.add_argument("--log-dir", required=True)
    parser.add_argument("--port-file", required=True)
    args = parser.parse_args()
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.state = State(args.scenarios, args.log_dir)
    server.daemon_threads = True
    parent = os.getppid()

    def watchdog():
        # The server never outlives the script that launched it.
        while os.getppid() == parent:
            time.sleep(1)
        os._exit(0)

    threading.Thread(target=watchdog, daemon=True).start()
    with open(args.port_file + ".tmp", "w") as handle:
        handle.write(str(server.server_address[1]))
    os.replace(args.port_file + ".tmp", args.port_file)
    server.serve_forever()


if __name__ == "__main__":
    main()
