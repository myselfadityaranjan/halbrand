"""A model service that knows nothing and plays a script.

It speaks four dialects: OpenAI chat completions, OpenAI responses, Gemini generateContent
and Anthropic messages, each with and without a stream.

The address says which play is on: http://127.0.0.1:8900/s/<play>/v1/... reads plays/<play>.json:

  {"side": "text for requests without tools (titles, summaries)",
   "agents": [{"key": "main", "match": "TASK-MAIN", "steps": [
      {"text": "...", "calls": [{"tool": "bash", "arguments": {...}}]},
      {"calls": [{"tool": "apply_patch", "input": "free text"}]},
      {"error": 429, "times": 2},      # without "times": for ever
      {"hang": true},                  # tells the runner that it is time to kill the program
      {"text": "done"}]}]}

An agent is known by a word in the last user message that holds one (or in its system prompt, with
"system"). The step is found from the ids of the calls that come back in the request, so that a
repeated request gets the same answer. "by": "count" counts the answers instead.
A value "${json:agent_id}" is replaced with that field from an earlier output of a tool.

Everything that was asked and answered goes to logs/<play>.jsonl. This is the evidence for truth.json.
"""

import json
import os
import random
import re
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HOME = os.environ.get("REAL_HOME", os.path.dirname(os.path.abspath(__file__)))
LOCK = threading.Lock()
SERVED = {}
CALL_ID = re.compile(r"call_([a-z0-9]+)x(\d+)x(\d+)x[0-9a-f]{12}")


def log(play, **entry):
    with LOCK, open(f"{HOME}/logs/{play}.jsonl", "a") as out:
        out.write(json.dumps({"time": time.time(), **entry}) + "\n")


def flat(content):
    """The text of a message, whatever its shape."""
    if content is None:
        return ""
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(flat(part) for part in content)
    if isinstance(content, dict):
        for name in ("text", "content", "output", "parts"):
            if name in content:
                return flat(content[name])
        return json.dumps(content)
    return str(content)


def read_request(dialect, body):
    """(user messages, system text, tool outputs by call id, names of tools, number of model turns)"""
    users, system, outputs, tools, turns = [], [], {}, [], 0
    if dialect == "chat":
        for m in body.get("messages", []):
            role = m.get("role")
            if role == "user":
                users.append(flat(m.get("content")))
            elif role in ("system", "developer"):
                system.append(flat(m.get("content")))
            elif role == "tool":
                outputs[m.get("tool_call_id")] = flat(m.get("content"))
            elif role == "assistant":
                turns += 1
        tools = [
            (t.get("function") or t.get("custom") or {}).get("name")
            for t in body.get("tools") or []
        ]
    elif dialect == "responses":
        system.append(flat(body.get("instructions")))
        items = body.get("input", [])
        items = [{"role": "user", "content": items}] if isinstance(items, str) else items
        for item in items:
            kind = item.get("type", "message")
            if kind == "message" and item.get("role") == "user":
                users.append(flat(item.get("content")))
            elif kind == "message" and item.get("role") in ("system", "developer"):
                system.append(flat(item.get("content")))
            elif kind.endswith("_output"):
                outputs[item.get("call_id")] = flat(item.get("output"))
            elif kind == "agent_message":
                users.append(flat(item.get("content")))
        for t in body.get("tools") or []:
            tools.append(t.get("name") or t.get("type"))
            tools += [f"{t.get('name')}/{inner.get('name')}" for inner in t.get("tools") or []]
    elif dialect == "gemini":
        system.append(flat(body.get("systemInstruction")))
        for c in body.get("contents", []):
            parts = c.get("parts", [])
            if c.get("role") == "model":
                turns += any("functionCall" in p for p in parts)
            else:
                text = [p["text"] for p in parts if "text" in p]
                if text:
                    users.append("\n".join(text))
                for p in parts:
                    if "functionResponse" in p:
                        r = p["functionResponse"]
                        outputs[r.get("id") or f"no-id-{len(outputs)}"] = json.dumps(
                            r.get("response")
                        )
        for t in body.get("tools") or []:
            tools += [f.get("name") for f in t.get("functionDeclarations") or []]
    elif dialect == "anthropic":
        system.append(flat(body.get("system")))
        for m in body.get("messages", []):
            parts = m.get("content")
            parts = [{"type": "text", "text": parts}] if isinstance(parts, str) else parts
            if m.get("role") == "assistant":
                turns += 1
                continue
            text = [p["text"] for p in parts if p.get("type") == "text"]
            if text:
                users.append("\n".join(text))
            for p in parts:
                if p.get("type") == "tool_result":
                    outputs[p.get("tool_use_id")] = flat(p.get("content"))
        tools = [t.get("name") for t in body.get("tools") or []]
    return users, "\n".join(system), outputs, tools, turns


def pick(play, users, system):
    for agent in play["agents"]:
        if agent.get("system") and agent["system"] in system:
            return agent
    for text in reversed(users):
        found = [
            (text.rfind(a["match"]), a)
            for a in play["agents"]
            if a.get("match") and a["match"] in text
        ]
        if found:
            return max(found, key=lambda pair: pair[0])[1]
    return None


def fill(value, outputs):
    if isinstance(value, dict):
        return {k: fill(v, outputs) for k, v in value.items()}
    if isinstance(value, list):
        return [fill(v, outputs) for v in value]
    if isinstance(value, str) and "${json:" in value:
        everything = "\n".join(outputs.values()).replace('\\"', '"')

        def look(match):
            seen = re.findall(
                r'"?%s"?\s*[:=]\s*"?([A-Za-z0-9_./-]+)' % re.escape(match[1]), everything
            )
            return seen[-1] if seen else "unknown"

        return re.sub(r"\$\{json:([A-Za-z_ ]+)\}", look, value)
    return value


class Service(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def reply(self, status, body, kind="application/json", headers=()):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(data)))
        for name, value in headers:
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if "/models" in self.path:
            one = {
                "id": "scripted-model",
                "object": "model",
                "created": 1700000000,
                "owned_by": "nobody",
            }
            return self.reply(200, {"object": "list", "data": [one], "models": []})
        self.reply(404, {"error": {"message": "nothing here", "type": "not_found"}})

    def do_POST(self):
        length = int(self.headers.get("content-length") or 0)
        raw = self.rfile.read(length) if length else self.read_chunks()
        if self.headers.get("content-encoding") == "zstd":
            return self.reply(415, {"error": {"message": "send it unpacked"}})
        if self.headers.get("content-encoding") == "gzip":
            import gzip

            raw = gzip.decompress(raw)
        if self.path.startswith("/reset/"):
            with LOCK:
                for name in [n for n in SERVED if n[0] == self.path[7:]]:
                    del SERVED[name]
            return self.reply(200, {})
        found = re.match(r"/s/([^/]+)(/.*)", self.path)
        try:
            body = json.loads(raw or b"{}")
        except ValueError:
            return self.reply(400, {"error": {"message": "not JSON"}})
        if not found:
            return self.reply(404, {"error": {"message": f"no play in {self.path}"}})
        name, path = found[1], found[2].split("?")[0]
        if path.endswith("/chat/completions"):
            dialect = "chat"
        elif path.endswith("/responses"):
            dialect = "responses"
        elif path.endswith("/messages"):
            dialect = "anthropic"
        elif "enerateContent" in path:
            dialect = "gemini"
        elif path.endswith(":countTokens"):
            return self.reply(200, {"totalTokens": max(1, len(raw) // 4)})
        else:
            log(name, unknown=path)
            return self.reply(404, {"error": {"message": f"unknown address {path}"}})
        stream = bool(body.get("stream")) or "streamGenerateContent" in path
        try:
            self.play(name, dialect, body, stream, len(raw))
        except (BrokenPipeError, ConnectionResetError):
            log(name, broken="the program closed the connection")

    def read_chunks(self):
        if "chunked" not in (self.headers.get("transfer-encoding") or ""):
            return b""
        data = b""
        while True:
            size = int(self.rfile.readline().split(b";")[0] or b"0", 16)
            part = self.rfile.read(size)
            self.rfile.readline()
            if not size:
                return data
            data += part

    def play(self, name, dialect, body, stream, size):
        with open(f"{HOME}/plays/{name}.json") as file:
            play = json.load(file)
        users, system, outputs, tools, turns = read_request(dialect, body)
        about = {
            "dialect": dialect,
            "stream": stream,
            "tools": tools,
            "bytes": size,
            "outputs": {k: str(v)[:400] for k, v in outputs.items()},
        }
        agent = pick(play, users, system)
        wants_json = body.get("generationConfig", {}).get("responseMimeType") == "application/json"
        if agent is None or (not tools and "side" in play) or (wants_json and dialect == "gemini"):
            text = play.get("side", "A short title")
            if wants_json:
                text = json.dumps({"reasoning": "The model has finished.", "next_speaker": "user"})
            log(name, agent=None, side=text, last_user=(users or [""])[-1][:200], **about)
            return self.speak(dialect, body, stream, {"text": text}, [], size)
        key, steps = agent["key"], agent["steps"]
        ids = [m for m in map(CALL_ID.fullmatch, filter(None, outputs)) if m and m[1] == key]
        with LOCK:
            count = SERVED.setdefault((name, key), {"steps": 0, "errors": 0})
            if agent.get("by") == "count":
                step = count["steps"]
            elif dialect == "gemini" and not ids:
                step = turns
            else:
                step = max((int(m[2]) for m in ids), default=-1) + 1
            chosen = steps[min(step, len(steps) - 1)]
            if "error" in chosen:
                count["errors"] += 1
                if count["errors"] > chosen.get("times", 10**9):
                    step += 1
                    chosen = steps[min(step, len(steps) - 1)]
            if "error" not in chosen:
                count["steps"] = step + 1
        if "error" in chosen:
            log(name, agent=key, step=step, error=chosen["error"], **about)
            message = chosen.get("message", "Rate limit reached for scripted-model")
            kinds = {
                429: ("rate_limit_exceeded", "RESOURCE_EXHAUSTED"),
                500: ("server_error", "INTERNAL"),
            }
            code, status = kinds.get(chosen["error"], ("error", "UNKNOWN"))
            error = {"message": message, "type": code, "code": code, "param": None}
            if dialect == "gemini":
                error = {"code": chosen["error"], "message": message, "status": status}
            return self.reply(chosen["error"], {"error": error})
        if chosen.get("hang"):
            log(name, agent=key, step=step, hang=True, **about)
            open(f"{HOME}/logs/{name}.kill", "w").close()
            time.sleep(chosen.get("seconds", 60))
            return self.reply(500, {"error": {"message": "too late", "type": "server_error"}})
        calls = []
        for i, call in enumerate(chosen.get("calls", [])):
            call = fill(call, outputs)
            call["id"] = "call_%sx%dx%dx%012x" % (key, step, i, random.getrandbits(48))
            calls.append(call)
        # "meant" are calls that a program reads out of the text, as Terminus 2 does.
        log(
            name,
            agent=key,
            step=step,
            text=chosen.get("text"),
            calls=calls,
            meant=chosen.get("meant"),
            **about,
        )
        time.sleep(random.uniform(0.03, 0.12))
        self.speak(dialect, body, stream, chosen, calls, size)

    def speak(self, dialect, body, stream, step, calls, size):
        used = {"in": step.get("tokens", max(1, size // 4)), "out": 20 + 15 * len(calls)}
        make = {"chat": chat, "responses": responses, "gemini": gemini, "anthropic": anthropic}[
            dialect
        ]
        whole, events = make(body, step.get("text"), calls, used)
        if not stream:
            return self.reply(200, whole)
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("cache-control", "no-cache")
        self.send_header("connection", "close")
        self.end_headers()
        for event in events:
            if isinstance(event, str):
                self.wfile.write(f"data: {event}\n\n".encode())
            else:
                kind = f"event: {event['type']}\n" if dialect in ("responses", "anthropic") else ""
                self.wfile.write(f"{kind}data: {json.dumps(event)}\n\n".encode())
            self.wfile.flush()
            time.sleep(0.002)
        self.close_connection = True


def arguments(call):
    return json.dumps(call.get("arguments", {}))


def chat(body, text, calls, used):
    head = {
        "id": "chatcmpl-%016x" % random.getrandbits(64),
        "created": int(time.time()),
        "model": body.get("model", "scripted-model"),
    }
    usage = {
        "prompt_tokens": used["in"],
        "completion_tokens": used["out"],
        "total_tokens": used["in"] + used["out"],
    }
    asked = [
        {
            "id": c["id"],
            "type": "function",
            "function": {"name": c["tool"], "arguments": arguments(c)},
        }
        for c in calls
    ]
    message = {"role": "assistant", "content": text}
    if asked:
        message["tool_calls"] = asked
    reason = "tool_calls" if asked else "stop"
    whole = {
        **head,
        "object": "chat.completion",
        "usage": usage,
        "choices": [{"index": 0, "message": message, "finish_reason": reason, "logprobs": None}],
    }

    def chunk(delta, reason=None):
        return {
            **head,
            "object": "chat.completion.chunk",
            "choices": [{"index": 0, "delta": delta, "finish_reason": reason}],
        }

    events = [chunk({"role": "assistant", "content": ""})]
    for piece in re.findall(r"\S+\s*", text or ""):
        events.append(chunk({"content": piece}))
    for i, call in enumerate(asked):
        given = call["function"]["arguments"]
        events.append(
            chunk(
                {
                    "tool_calls": [
                        {
                            "index": i,
                            **call,
                            "function": {"name": call["function"]["name"], "arguments": ""},
                        }
                    ]
                }
            )
        )
        for start in range(0, len(given), 40):
            events.append(
                chunk(
                    {
                        "tool_calls": [
                            {"index": i, "function": {"arguments": given[start : start + 40]}}
                        ]
                    }
                )
            )
    events += [
        chunk({}, reason),
        {**head, "object": "chat.completion.chunk", "choices": [], "usage": usage},
        "[DONE]",
    ]
    return whole, events


def responses(body, text, calls, used):
    rid = "resp_%024x" % random.getrandbits(96)
    items = []
    if text:
        items.append(
            {
                "type": "message",
                "id": "msg_%024x" % random.getrandbits(96),
                "role": "assistant",
                "status": "completed",
                "content": [{"type": "output_text", "text": text, "annotations": []}],
            }
        )
    for c in calls:
        item = {"call_id": c["id"], "name": c["tool"], "status": "completed"}
        if "namespace" in c:
            item["namespace"] = c["namespace"]
        if "input" in c:
            item = {
                "type": "custom_tool_call",
                "id": "ctc_%024x" % random.getrandbits(96),
                **item,
                "input": c["input"],
            }
        else:
            item = {
                "type": "function_call",
                "id": "fc_%024x" % random.getrandbits(96),
                **item,
                "arguments": arguments(c),
            }
        items.append(item)
    usage = {
        "input_tokens": used["in"],
        "input_tokens_details": {"cached_tokens": 0},
        "output_tokens": used["out"],
        "output_tokens_details": {"reasoning_tokens": 0},
        "total_tokens": used["in"] + used["out"],
    }
    whole = {
        "id": rid,
        "object": "response",
        "created_at": int(time.time()),
        "status": "completed",
        "error": None,
        "incomplete_details": None,
        "instructions": None,
        "model": body.get("model", "scripted-model"),
        "output": items,
        "parallel_tool_calls": True,
        "tool_choice": "auto",
        "tools": [],
        "usage": usage,
        "metadata": {},
    }
    events = [
        {
            "type": "response.created",
            "response": {**whole, "status": "in_progress", "output": [], "usage": None},
        }
    ]
    for i, item in enumerate(items):
        empty = {**item, "status": "in_progress"}
        for field in ("content", "arguments", "input"):
            if field in empty:
                empty[field] = [] if field == "content" else ""
        events.append({"type": "response.output_item.added", "output_index": i, "item": empty})
        if item["type"] == "message":
            place = {"item_id": item["id"], "output_index": i, "content_index": 0}
            events.append(
                {
                    "type": "response.content_part.added",
                    **place,
                    "part": {"type": "output_text", "text": "", "annotations": []},
                }
            )
            for piece in re.findall(r"\S+\s*", text):
                events.append({"type": "response.output_text.delta", **place, "delta": piece})
            events.append({"type": "response.output_text.done", **place, "text": text})
            events.append(
                {"type": "response.content_part.done", **place, "part": item["content"][0]}
            )
        elif item["type"] == "function_call":
            events.append(
                {
                    "type": "response.function_call_arguments.delta",
                    "item_id": item["id"],
                    "output_index": i,
                    "delta": item["arguments"],
                }
            )
            events.append(
                {
                    "type": "response.function_call_arguments.done",
                    "item_id": item["id"],
                    "output_index": i,
                    "arguments": item["arguments"],
                }
            )
        events.append({"type": "response.output_item.done", "output_index": i, "item": item})
    events.append({"type": "response.completed", "response": whole})
    for number, event in enumerate(events):
        event["sequence_number"] = number
    return whole, events


def gemini(body, text, calls, used):
    parts = [{"text": text}] if text else []
    parts += [
        {"functionCall": {"id": c["id"], "name": c["tool"], "args": c.get("arguments", {})}}
        for c in calls
    ]
    usage = {
        "promptTokenCount": used["in"],
        "candidatesTokenCount": used["out"],
        "totalTokenCount": used["in"] + used["out"],
    }

    def piece(parts, **more):
        return {
            "candidates": [{"content": {"role": "model", "parts": parts}, "index": 0, **more}],
            "usageMetadata": usage,
            "modelVersion": "scripted-model",
            "responseId": "%016x" % random.getrandbits(64),
        }

    whole = piece(parts, finishReason="STOP")
    return whole, [piece([part]) for part in parts[:-1]] + [piece(parts[-1:], finishReason="STOP")]


def anthropic(body, text, calls, used):
    blocks = [{"type": "text", "text": text}] if text else []
    blocks += [
        {"type": "tool_use", "id": c["id"], "name": c["tool"], "input": c.get("arguments", {})}
        for c in calls
    ]
    reason = "tool_use" if calls else "end_turn"
    usage = {"input_tokens": used["in"], "output_tokens": used["out"]}
    whole = {
        "id": "msg_%024x" % random.getrandbits(96),
        "type": "message",
        "role": "assistant",
        "model": body.get("model"),
        "content": blocks,
        "stop_reason": reason,
        "stop_sequence": None,
        "usage": usage,
    }
    events = [{"type": "message_start", "message": {**whole, "content": [], "stop_reason": None}}]
    for i, block in enumerate(blocks):
        empty = {"type": "text", "text": ""} if block["type"] == "text" else {**block, "input": {}}
        delta = (
            {"type": "text_delta", "text": block["text"]}
            if block["type"] == "text"
            else {"type": "input_json_delta", "partial_json": json.dumps(block["input"])}
        )
        events += [
            {"type": "content_block_start", "index": i, "content_block": empty},
            {"type": "content_block_delta", "index": i, "delta": delta},
            {"type": "content_block_stop", "index": i},
        ]
    events += [
        {
            "type": "message_delta",
            "delta": {"stop_reason": reason, "stop_sequence": None},
            "usage": {"output_tokens": used["out"]},
        },
        {"type": "message_stop"},
    ]
    return whole, events


if __name__ == "__main__":
    for folder in ("plays", "logs"):
        os.makedirs(f"{HOME}/{folder}", exist_ok=True)
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8900
    # Containers of Harbor reach it over the address of the bridge, so it listens on all of them.
    ThreadingHTTPServer((os.environ.get("FAKE_HOST", "127.0.0.1"), port), Service).serve_forever()
