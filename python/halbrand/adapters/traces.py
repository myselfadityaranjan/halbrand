"""Reads OpenHands and mini-swe-agent trajectories."""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, field
from typing import Any

from halbrand.adapters._shell import shell_action

SHARED_ACTIONS = ("read", "search", "edit", "run", "test", "other")

_EDITOR = {"view": "read"} | dict.fromkeys(("create", "str_replace", "insert", "undo_edit"), "edit")
_SUBMIT = ("COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT", "MINI_SWE_AGENT_FINAL_OUTPUT")
_BASH_BLOCK = re.compile(r"```bash\s*\n(.*?)\n```", re.DOTALL)


@dataclass
class Actions:
    """What an agent did, as (step number, name) pairs counted from 1.

    `tools` uses the harness's own tool names. `shared` uses `SHARED_ACTIONS`, and leaves out steps
    that touch neither the code nor the machine, so its step numbers can skip. `requests` counts
    everything the agent asked for in the harness's format, including what the harness refused. If
    it is zero, the trace is probably in another format.
    """

    tools: list[tuple[int, str]] = field(default_factory=list)
    shared: list[tuple[int, str]] = field(default_factory=list)
    requests: int = 0

    def _add(self, tool: str, action: str | None) -> None:
        step = len(self.tools) + 1
        self.tools.append((step, tool))
        if action is not None:
            self.shared.append((step, action))


def openhands(trace: Any) -> Actions:
    """Reads one OpenHands trajectory, either its message list or its raw event log."""
    if not isinstance(trace, list):
        raise ValueError("not an OpenHands trace: expected a list of messages or events")
    actions = Actions()
    for entry in trace:
        for call in _openhands_calls(entry):
            actions.requests += 1
            name = call["function"]["name"]
            if name != "finish":
                actions._add(name, _openhands_action(name, _arguments(call)))
    if not actions.tools and any(_text(m).startswith("Action: unknown") for m in trace):
        raise ValueError(
            "this OpenHands trace does not say what the agent did: its actions are all recorded "
            "as 'Action: unknown'"
        )
    return actions


def mini_swe_agent(trace: Any) -> Actions:
    """Reads one mini-swe-agent v1 trajectory. Its only tool is `bash`."""
    if not isinstance(trace, dict) or "messages" not in trace:
        raise ValueError("not a mini-swe-agent trace: it has no messages")
    actions = Actions()
    for message in trace["messages"]:
        if message.get("role") != "assistant":
            continue
        blocks = _BASH_BLOCK.findall(_text(message))
        actions.requests += len(blocks)
        # The harness runs a reply only if it holds exactly one command.
        if len(blocks) == 1 and not any(marker in blocks[0] for marker in _SUBMIT):
            actions._add("bash", shell_action(blocks[0]))
    return actions


def to_observations(trial_id: str, actions: list[tuple[int, str]]) -> list[dict[str, Any]]:
    """Events for a study with `cutoffs_steps`: the step number stands in for time."""
    return [
        {
            "trial_id": trial_id,
            "seq": seq,
            "event_kind": name,
            "occurred_ms": step,
            "available_ms": step,
            "clock_domain": "step_order",
        }
        for seq, (step, name) in enumerate(actions)
    ]


def _openhands_calls(entry: dict[str, Any]) -> list[dict[str, Any]]:
    """The tool calls made in one message, or the one behind one event of the raw log."""
    if entry.get("role") == "assistant":
        return entry.get("tool_calls") or []
    made = entry.get("tool_call_metadata")
    if "action" not in entry or not made:
        return []
    # A reply can make several calls, and each of them has its own event.
    return [
        call
        for choice in made["model_response"]["choices"]
        for call in choice["message"].get("tool_calls") or []
        if call["id"] == made["tool_call_id"]
    ]


def _openhands_action(tool: str, arguments: dict[str, Any]) -> str | None:
    if tool == "think":
        return None
    if tool == "str_replace_editor":
        return _EDITOR.get(arguments.get("command", ""), "other")
    if tool == "execute_ipython_cell":
        return "run"
    if tool == "execute_bash" and str(arguments.get("is_input", "")).lower() != "true":
        return shell_action(str(arguments.get("command", "")))
    return "other"


def _arguments(call: dict[str, Any]) -> dict[str, Any]:
    try:
        arguments = json.loads(call["function"].get("arguments") or "{}")
    except ValueError:
        return {}
    return arguments if isinstance(arguments, dict) else {}


def _text(message: dict[str, Any]) -> str:
    content = message.get("content") or ""
    if isinstance(content, str):
        return content
    return "\n".join(part.get("text") or "" for part in content if isinstance(part, dict))
