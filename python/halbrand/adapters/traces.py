"""Reads OpenHands and mini-swe-agent trajectories, and the logs that Harbor writes."""

from __future__ import annotations

import json
import re
from collections.abc import Callable, Mapping
from dataclasses import dataclass, field
from typing import Any

from halbrand.adapters._shell import shell_action

SHARED_ACTIONS = ("read", "search", "edit", "run", "test", "other")

_SUBMIT = ("COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT", "MINI_SWE_AGENT_FINAL_OUTPUT")
_BASH_BLOCK = re.compile(r"```bash\s*\n(.*?)\n```", re.DOTALL)

_EDITOR = {"view": "read"} | dict.fromkeys(("create", "str_replace", "insert", "undo_edit"), "edit")
# These touch neither the code nor the machine.
_PLANNING = ("think", "task_tracker", "todowrite", "todoread")


def _shell(arguments: dict[str, Any]) -> str:
    if str(arguments.get("is_input", "")).lower() == "true":
        return "other"  # typed into a program that is already running
    return shell_action(str(arguments.get("command", "")))


def _editor(arguments: dict[str, Any]) -> str:
    return _EDITOR.get(arguments.get("command", ""), "other")


# What a harness's tools do. A tool that is not listed counts as `other`.
_Tools = Mapping[str, str | Callable[[dict[str, Any]], str]]
_OPENHANDS: _Tools = {
    "execute_bash": _shell,
    "execute_ipython_cell": "run",
    "str_replace_editor": _editor,
}
_OPENCODE: _Tools = {
    **dict.fromkeys(("bash", "shell"), _shell),
    **dict.fromkeys(("list", "read"), "read"),
    **dict.fromkeys(("glob", "grep"), "search"),
    **dict.fromkeys(("apply_patch", "edit", "multiedit", "patch", "write"), "edit"),
}
HARBOR_TOOLS: Mapping[str, _Tools] = {
    "mini-swe-agent": {"bash": _shell},
    "opencode": _OPENCODE,
    "opencode-v2": _OPENCODE,
    "openhands-sdk": {"terminal": _shell, "file_editor": _editor},
}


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


def harbor(trace: Any) -> Actions:
    """Reads one log written by Harbor (ATIF version 1), for the harnesses in `HARBOR_TOOLS`.

    What a subagent did is not included, only that it was started.
    """
    if not is_harbor_log(trace):
        raise ValueError("not a Harbor log: it has no ATIF version 1 schema_version")
    harness = trace["agent"]["name"]
    if harness not in HARBOR_TOOLS:
        raise ValueError(
            f"{harness} is not supported yet; Harbor logs can be read for {', '.join(HARBOR_TOOLS)}"
        )
    actions = Actions()
    for step in trace["steps"]:
        if step["source"] != "agent" or step.get("is_copied_context"):
            continue
        calls = step.get("tool_calls") or []
        # The format is known here, so a reply without a call means an idle agent.
        actions.requests += len(calls) or 1
        for call in calls:
            name, arguments = call["function_name"], call["arguments"]
            command = str(arguments.get("command", ""))
            if name != "finish" and not any(marker in command for marker in _SUBMIT):
                actions._add(name, _shared_action(HARBOR_TOOLS[harness], name, arguments))
    return actions


def is_harbor_log(trace: Any) -> bool:
    return isinstance(trace, dict) and str(trace.get("schema_version")).startswith("ATIF-v1")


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
                actions._add(name, _shared_action(_OPENHANDS, name, _arguments(call)))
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


def _shared_action(tools: _Tools, name: str, arguments: dict[str, Any]) -> str | None:
    if name in _PLANNING:
        return None
    action = tools.get(name, "other")
    return action if isinstance(action, str) else action(arguments)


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
