"""A small MCP server over stdin and stdout, without any package. Its tools note each call in $TOOL_LOG."""

import json
import os
import sys
import time

TOOLS = [
    {
        "name": "price",
        "description": "The price of an item in the shop",
        "inputSchema": {
            "type": "object",
            "properties": {"item": {"type": "string"}},
            "required": ["item"],
        },
    },
    {
        "name": "stock",
        "description": "How many of an item are left",
        "inputSchema": {
            "type": "object",
            "properties": {"item": {"type": "string"}, "shop": {"type": "string"}},
            "required": ["item"],
        },
    },
]
PRICES = {"lamp": 30, "chair": 80}


def call(name, given):
    with open(os.environ.get("TOOL_LOG", "/dev/null"), "a") as log:
        log.write(
            json.dumps({"time": time.time(), "by": "mcp server", "tool": name, "arguments": given})
            + "\n"
        )
    time.sleep(0.02)
    item = given.get("item")
    if item not in PRICES:
        return {"content": [{"type": "text", "text": f"unknown item {item}"}], "isError": True}
    text = f"{item}: {PRICES[item]} euros" if name == "price" else f"{item}: 4 left"
    return {"content": [{"type": "text", "text": text}], "isError": False}


for line in sys.stdin:
    if not line.strip():
        continue
    asked = json.loads(line)
    if "id" not in asked:
        continue
    method, given = asked.get("method"), asked.get("params") or {}
    answer = {"jsonrpc": "2.0", "id": asked["id"]}
    if method == "initialize":
        answer["result"] = {
            "protocolVersion": given.get("protocolVersion", "2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "shop", "version": "1.0.0"},
        }
    elif method == "tools/list":
        answer["result"] = {"tools": TOOLS}
    elif method == "tools/call":
        answer["result"] = call(given["name"], given.get("arguments") or {})
    elif method == "ping":
        answer["result"] = {}
    else:
        answer["error"] = {"code": -32601, "message": f"unknown method {method}"}
    print(json.dumps(answer), flush=True)
