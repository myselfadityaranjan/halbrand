"""A quick look at the scripted model without any agent program: python3 check_model.py"""

import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
PORT = 19321


def post(path, body, raw=False):
    request = urllib.request.Request(
        f"http://127.0.0.1:{PORT}/v1{path}",
        json.dumps(body).encode(),
        {"content-type": "application/json"},
    )
    with urllib.request.urlopen(request) as answer:
        text = answer.read().decode()
    return text if raw else json.loads(text)


def chat_tools(*names):
    schema = {"properties": {"path": {"type": "string"}}, "required": ["path"]}
    return [
        {"type": "function", "function": {"name": name, "parameters": schema}} for name in names
    ]


def play_chat(play):
    messages = [
        {"role": "system", "content": "x"},
        {"role": "user", "content": f"do [play:{play}]"},
    ]
    tools, turns = chat_tools("read_file", "mcp_search_text", "edit_file", "run_command"), []
    while True:
        message = post("/chat/completions", {"model": "m", "messages": messages, "tools": tools})[
            "choices"
        ][0]["message"]
        calls = message.get("tool_calls") or []
        turns.append([c["function"]["name"] for c in calls])
        messages.append(message)
        if not calls:
            return turns
        messages += [{"role": "tool", "tool_call_id": c["id"], "content": "r"} for c in calls]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        server = subprocess.Popen(
            [sys.executable, f"{HERE}/fake_model.py", str(PORT), f"{folder}/log"], cwd=HERE
        )
        try:
            time.sleep(0.7)
            assert play_chat("parallel") == [
                ["read_file", "mcp_search_text", "read_file"],
                ["edit_file"],
                ["run_command"],
                [],
            ]
            assert len(play_chat("single")) == 7
            tools = [
                {"type": "function", "name": n, "parameters": {}}
                for n in ("transfer_to_fixer", "search_text")
            ]
            body = {
                "model": "m",
                "instructions": "[play:hand_first]",
                "input": "hi",
                "tools": tools,
            }
            first = post("/responses", body)
            back = [
                {
                    "type": "function_call_output",
                    "call_id": first["output"][0]["call_id"],
                    "output": "x",
                }
            ]
            second = post(
                "/responses", {**body, "input": back, "previous_response_id": first["id"]}
            )
            assert second["output"][0]["name"] == "transfer_to_fixer", second
            stream = post("/responses", {**body, "stream": True}, raw=True)
            assert "response.completed" in stream
            stream = post(
                "/chat/completions",
                {
                    "model": "m",
                    "messages": [{"role": "user", "content": "[play:first]"}],
                    "tools": chat_tools("read_file"),
                    "stream": True,
                },
                raw=True,
            )
            assert stream.rstrip().endswith("[DONE]")
            try:
                post("/responses", {"model": "m", "input": "[play:model_error_500]"})
                raise SystemExit("no error came")
            except urllib.error.HTTPError as error:
                assert error.code == 500
            print("the scripted model works")
        finally:
            server.kill()
