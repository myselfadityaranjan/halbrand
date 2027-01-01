"""A model service that plays a script. It speaks OpenAI's Chat Completions and Responses.

    python3 fake_model.py PORT LOGFILE [--count-asked]

It keeps no conversation. Which play a request belongs to stands in the request, as a mark
such as [play:single], first in the instructions, then in the newest message that has one.
How far the play is follows from the ids of calls that the request brings back.
With --count-asked, every call that was asked for counts as done, because smolagents does
not bring back the ids of calls that failed. Then a play can be played only once.
It asks no real model, and it needs no key.
"""

import json
import random
import re
import string
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import plays

MARK = re.compile(r"\[play:(\w+)\]")
LETTERS = string.ascii_letters + string.digits
random_ids = random.Random()  # not the global one, a program may seed that

lock = threading.Lock()
play_of_id = {}  # id of a call -> play that asked for it
ids_of_response = {}  # id of a response -> ids of calls known up to it
play_of_response = {}  # id of a response -> its play, for programs that send only what is new
log_path = None
count_asked = False


def new_id(prefix):
    return prefix + "".join(random_ids.choice(LETTERS) for _ in range(24))


def log(**fields):
    line = json.dumps({"time_ns": time.time_ns(), **fields}, ensure_ascii=False)
    with lock, open(log_path, "a", encoding="utf-8") as out:
        out.write(line + "\n")


def texts(value):
    """All strings in a piece of JSON."""
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for item in value.values():
            yield from texts(item)
    elif isinstance(value, list):
        for item in value:
            yield from texts(item)


def find_play(body):
    messages = body.get("messages") or body.get("input") or []
    if isinstance(messages, str):
        messages = [{"role": "user", "content": messages}]
    systems = [body.get("instructions")]
    systems += [m for m in messages if m.get("role") in ("system", "developer")]
    for group in (systems[::-1], messages[::-1]):
        for message in group:
            marks = [m for text in texts(message) for m in MARK.findall(text)]
            if marks:
                return marks[-1]
    return None


def offered_tools(body):
    tools = {}
    for tool in body.get("tools") or []:
        spec = tool.get("function") or tool
        if spec.get("name"):
            tools[spec["name"]] = spec.get("parameters") or {}
    return tools


def plain(name):
    return re.sub(r"[^a-z0-9]", "", name.lower())


def offered_name(tool, offered):
    """The name under which the program offers a tool, which may have a prefix."""
    if tool in offered:
        return tool
    for name in offered:
        if plain(name).endswith(plain(tool)):
            return name
    return None


def fill(schema, text, target=None):
    """Arguments for a tool of the framework: the text in every argument that it needs."""
    arguments = {}
    properties = schema.get("properties") or {}
    for name in schema.get("required") or list(properties):
        kind = (properties.get(name) or {}).get("type", "string")
        if target and ("agent" in name or "member" in name or name in ("coworker", "to")):
            arguments[name] = target
        elif kind == "string":
            arguments[name] = text
    return arguments


def fit(call, offered):
    """The call as this program wants to see it: (name, arguments), or None."""
    if "handoff_to" in call:
        target = call["handoff_to"]
        for name, schema in offered.items():
            if plain(name) in (plain("transfer_to_" + target), plain("handoff_to_" + target)):
                return name, fill(schema, "Please go on.", target)
        for name, schema in offered.items():
            if plain(name) in ("transfertoagent", "handofftoagent", "handoff"):
                return name, fill(schema, "Please go on.", target)
        return None
    name = offered_name(call["tool"], offered)
    if call["tool"] == "ask_helper" and name is None:
        name = next(
            (n for n in offered if re.search("helper|delegate_work|delegate_task", n)), None
        )
    if name is None:
        return None
    if "text" in call:
        return name, fill(offered[name], call["text"], "helper")
    return name, call["arguments"]


def next_step(play, body):
    """What the model does now: ("calls", turn, calls), ("text", ...), ("error", ...)."""
    turns = plays.PLAYS[play]
    raw = json.dumps(body)
    with lock:
        known = set(ids_of_response.get(body.get("previous_response_id"), ()))
        known |= {i for i, p in play_of_id.items() if p == play and i in raw}
        issued = any(p == play for p in play_of_id.values())
    done = len({i for i in known if play_of_id.get(i) == play})
    if count_asked:
        done = sum(p == play for p in play_of_id.values())
    if issued and not done:  # a program that makes ids of its own
        items = body.get("messages") or body.get("input") or []
        done = sum(
            1
            for m in items
            if isinstance(m, dict)
            and (m.get("role") == "tool" or m.get("type") == "function_call_output")
        )
    for number, turn in enumerate(turns):
        if isinstance(turn, str):
            return turn, number, [], known
        if done <= 0:
            return "calls", number, turn, known
        done -= len(turn)
    return "text", len(turns), [], known


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *arguments):
        pass

    def send_json(self, status, value):
        data = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def send_events(self, events, with_names):
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        for event in events:
            if with_names:
                self.wfile.write(f"event: {event['type']}\n".encode())
            self.wfile.write(f"data: {json.dumps(event)}\n\n".encode())
            self.wfile.flush()
            time.sleep(0.002)
        if not with_names:
            self.wfile.write(b"data: [DONE]\n\n")
        self.close_connection = True

    def do_GET(self):
        self.send_json(
            200,
            {
                "object": "list",
                "data": [
                    {"id": "scripted-1", "object": "model", "created": 0, "owned_by": "nobody"}
                ],
            },
        )

    def do_POST(self):
        length = int(self.headers.get("content-length") or 0)
        body = json.loads(self.rfile.read(length) or b"{}")
        responses = self.path.rstrip("/").endswith("/responses")
        if not responses and not self.path.rstrip("/").endswith("/chat/completions"):
            log(event="unknown path", path=self.path)
            return self.send_json(404, {"error": {"message": "not here"}})
        play = find_play(body) or play_of_response.get(body.get("previous_response_id"))
        offered = offered_tools(body)
        common = {
            "api": "responses" if responses else "chat",
            "stream": bool(body.get("stream")),
            "play": play,
        }
        if play in plays.PLAYS and not offered and next_step(play, body)[0] == "calls":
            # The program wants an answer without tools, for example after its last step.
            log(event="answer without tools", **common)
            step, turn, calls, known = "text", 0, [], set()
        elif play not in plays.PLAYS:
            log(event="no play", offered=list(offered), **common)
            step, turn, calls, known = "text", 0, [], set()
        else:
            step, turn, calls, known = next_step(play, body)
        time.sleep(0.03)  # a model needs a moment
        if step == plays.HANG:
            log(event="hang", turn=turn, **common)
            time.sleep(120)
            return
        if step in (plays.ERROR_429, plays.ERROR_500):
            status = int(step.split()[1])
            log(event="error", status=status, turn=turn, **common)
            kind = "rate_limit_exceeded" if status == 429 else "server_error"
            return self.send_json(
                status,
                {
                    "error": {
                        "message": f"The scripted service fails with {status}.",
                        "type": kind,
                        "param": None,
                        "code": kind,
                    }
                },
            )

        asked = []
        for call in calls:
            fitted = fit(call, offered)
            if fitted is None:
                log(event="tool not offered", tool=call["tool"], offered=list(offered), **common)
                continue
            asked.append(
                {
                    "id": new_id("call_"),
                    "tool": call["tool"],
                    "asked_as": fitted[0],
                    "arguments": fitted[1],
                }
            )
        # Some programs want the answer itself as the call of a tool.
        last = next((n for n in ("final_answer", "final_result") if n in offered), None)
        if step == "text" and last:
            asked.append(
                {
                    "id": new_id("call_"),
                    "tool": last,
                    "asked_as": last,
                    "arguments": fill(offered[last], "All done."),
                }
            )
        with lock:
            for call in asked:
                play_of_id[call["id"]] = play
        text = None if asked else "All done."
        log(event="answer", turn=turn, calls=asked, text=text, **common)
        response_id = new_id("resp_" if responses else "chatcmpl-")
        with lock:
            ids_of_response[response_id] = known | {c["id"] for c in asked}
            play_of_response[response_id] = play
        make = self.answer_responses if responses else self.answer_chat
        make(body, response_id, asked, text)

    # Chat Completions

    def answer_chat(self, body, response_id, asked, text):
        base = {
            "id": response_id,
            "created": int(time.time()),
            "model": body.get("model"),
            "system_fingerprint": None,
        }
        calls = [
            {
                "id": c["id"],
                "type": "function",
                "function": {"name": c["asked_as"], "arguments": json.dumps(c["arguments"])},
            }
            for c in asked
        ]
        reason = "tool_calls" if calls else "stop"
        usage = {"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120}
        if not body.get("stream"):
            message = {"role": "assistant", "content": text, "refusal": None}
            if calls:
                message["tool_calls"] = calls
            choice = {"index": 0, "message": message, "logprobs": None, "finish_reason": reason}
            return self.send_json(
                200, {**base, "object": "chat.completion", "choices": [choice], "usage": usage}
            )

        def chunk(delta, finish=None):
            return {
                **base,
                "object": "chat.completion.chunk",
                "choices": [
                    {"index": 0, "delta": delta, "logprobs": None, "finish_reason": finish}
                ],
            }

        events = [chunk({"role": "assistant", "content": "" if text else None})]
        if text:
            events += [chunk({"content": part}) for part in ("All ", "done.")]
        for index, item in enumerate(calls):
            name, arguments = item["function"]["name"], item["function"]["arguments"]
            half = len(arguments) // 2
            events.append(
                chunk(
                    {
                        "tool_calls": [
                            {
                                "index": index,
                                "id": item["id"],
                                "type": "function",
                                "function": {"name": name, "arguments": ""},
                            }
                        ]
                    }
                )
            )
            for part in (arguments[:half], arguments[half:]):
                events.append(
                    chunk({"tool_calls": [{"index": index, "function": {"arguments": part}}]})
                )
        events.append(chunk({}, reason))
        if (body.get("stream_options") or {}).get("include_usage"):
            events.append(
                {**base, "object": "chat.completion.chunk", "choices": [], "usage": usage}
            )
        self.send_events(events, with_names=False)

    # Responses

    def answer_responses(self, body, response_id, asked, text):
        output = [
            {
                "type": "function_call",
                "id": new_id("fc_"),
                "call_id": c["id"],
                "name": c["asked_as"],
                "arguments": json.dumps(c["arguments"]),
                "status": "completed",
            }
            for c in asked
        ]
        if text:
            part = {"type": "output_text", "text": text, "annotations": [], "logprobs": []}
            output.append(
                {
                    "type": "message",
                    "id": new_id("msg_"),
                    "role": "assistant",
                    "status": "completed",
                    "content": [part],
                }
            )
        response = {
            "id": response_id,
            "object": "response",
            "created_at": int(time.time()),
            "status": "completed",
            "error": None,
            "incomplete_details": None,
            "instructions": body.get("instructions"),
            "max_output_tokens": None,
            "model": body.get("model"),
            "output": output,
            "parallel_tool_calls": True,
            "previous_response_id": body.get("previous_response_id"),
            "reasoning": {"effort": None, "summary": None},
            "store": True,
            "temperature": 1.0,
            "text": {"format": {"type": "text"}},
            "tool_choice": "auto",
            "tools": body.get("tools") or [],
            "top_p": 1.0,
            "truncation": "disabled",
            "user": None,
            "metadata": {},
            "usage": {
                "input_tokens": 100,
                "input_tokens_details": {"cached_tokens": 0, "cache_write_tokens": 0},
                "output_tokens": 20,
                "output_tokens_details": {"reasoning_tokens": 0},
                "total_tokens": 120,
            },
        }
        if not body.get("stream"):
            return self.send_json(200, response)
        started = {**response, "status": "in_progress", "output": [], "usage": None}
        events = [
            {"type": "response.created", "response": started},
            {"type": "response.in_progress", "response": started},
        ]
        for index, item in enumerate(output):
            where = {"item_id": item["id"], "output_index": index}
            if item["type"] == "function_call":
                events.append(
                    {
                        "type": "response.output_item.added",
                        "output_index": index,
                        "item": {**item, "arguments": "", "status": "in_progress"},
                    }
                )
                events.append(
                    {
                        "type": "response.function_call_arguments.delta",
                        **where,
                        "delta": item["arguments"],
                    }
                )
                events.append(
                    {
                        "type": "response.function_call_arguments.done",
                        **where,
                        "name": item["name"],
                        "arguments": item["arguments"],
                    }
                )
            else:
                part = item["content"][0]
                inside = {**where, "content_index": 0}
                events.append(
                    {
                        "type": "response.output_item.added",
                        "output_index": index,
                        "item": {**item, "content": [], "status": "in_progress"},
                    }
                )
                events.append(
                    {"type": "response.content_part.added", **inside, "part": {**part, "text": ""}}
                )
                events.append(
                    {
                        "type": "response.output_text.delta",
                        **inside,
                        "delta": part["text"],
                        "logprobs": [],
                    }
                )
                events.append(
                    {
                        "type": "response.output_text.done",
                        **inside,
                        "text": part["text"],
                        "logprobs": [],
                    }
                )
                events.append({"type": "response.content_part.done", **inside, "part": part})
            events.append(
                {"type": "response.output_item.done", "output_index": index, "item": item}
            )
        events.append({"type": "response.completed", "response": response})
        self.send_events(
            [{**e, "sequence_number": n} for n, e in enumerate(events)], with_names=True
        )


class Server(ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 64


if __name__ == "__main__":
    log_path = sys.argv[2]
    count_asked = "--count-asked" in sys.argv
    Server(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
