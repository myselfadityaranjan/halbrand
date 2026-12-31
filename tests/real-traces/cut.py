"""Takes the chosen scenarios out of a folder of results and cuts what no reader looks at.

    python3 cut.py RESULTS...

A folder of results holds PROGRAM/SCENARIO/truth.json and the files that the program wrote beside
it. Long texts, such as system prompts, are cut to a few words. The files go to the fixtures of the
crate halbrand-traces, whose test `real` checks what is read from them.
"""

import json
import shutil
import sys
from fnmatch import fnmatch
from pathlib import Path

FIXTURES = Path(__file__).parents[2] / "crates/halbrand-traces/tests/fixtures/real"
CHOSEN = {
    "agent-framework": "handoff killed",
    "agno": "subagent",
    "ai-sdk": "invalid_call mcp_traced_server subagent",
    "autogen": "crew model_error single",
    "codex": "code_mode killed subagent two_turns",
    "codex-otel": "subagent",
    "crewai-openinference": "crew mcp model_error subagent",
    "crewai-openinference-model": "parallel",
    "crewai-openllmetry": "mcp parallel",
    "crewai-own": "crew",
    "gemini-cli": "killed subagent",
    "google-adk": "handoff single_default subagent",
    "google-adk-schema-1": "handoff",
    "harbor": "codex opencode terminus_tasks",
    "inspect": "killed single workflow",
    "langgraph-langsmith": "model_error",
    "langgraph-official": "graph handoff job subagent",
    "langgraph-openinference": "handoff subagent",
    "langgraph-openllmetry": "step_limit",
    "llamaindex-openinference": "parallel",
    "mini-swe-agent-2": "killed single",
    "mini-swe-agent-3": "compact format_error textbased",
    "openai-agents-official": "handoff mcp model_error subagent two_runs_same_time",
    "openai-agents-openinference": "handoff",
    "openai-agents-openllmetry": "handoff subagent",
    "openhands-otel": "subagent",
    "openhands-sdk": "confused killed subagent",
    "pydantic-ai": "bad_arguments subagent",
    "pydantic-ai-logfire": "parallel",
    "smolagents": "parallel subagent",
    "strands": "parallel",
    "swe-agent": "killed two_calls",
}
# What a program writes beside its trace, such as logs and settings.
OTHER_FILES = [
    "*.cast", "*.lock", "*.log", "*.marker", "*.pane", "*.patch", "*.pred", "*.txt", "*.yaml",
    "*/agent/*/*", "*/agent/*.trajectory.json*", "*/artifacts/*", "*/config.json", "*/lock.json",
    "*/preds.json", "*/verifier/*", "jobs/*.atif*.jsonl", "*/base_state.json",
]  # fmt: skip
LONG = 200
# Values whose JSON a reader looks into, so only the texts in it are cut.
READ = ("arguments", "args", "input", "input.value")
# Gemini CLI writes calls and their arguments into its messages.
CALLS_OF_GEMINI = ('"functionCall":', '"callId":')
# A state of a whole graph is longer than the arguments of any tool here.
LONGEST_READ = 600
TOOLS_OF_CODEX = {"tool_name", "codex.tool.phase"}
ABOUT_CODE = ("code.", "thread.", "target", "busy_ns", "idle_ns")


def short(text, name):
    """The first words of a long text, or its JSON with shorter texts if a reader can need it."""
    if len(text) <= LONG:
        return text
    has_calls = any(sign in text for sign in CALLS_OF_GEMINI)
    if (name.endswith(READ) or has_calls) and text[0] in "[{":
        try:
            kept = compact(cut(json.loads(text)))
        except ValueError:
            kept = ""
        if kept and (has_calls or len(kept) <= LONGEST_READ):
            return kept
    return text[:40] + "..."


def is_later_part(attribute):
    """Whether this is a message or a tool after the first one in a list with an attribute for each
    value, such as llm.input_messages.3.message.role."""
    name = attribute.get("key", "") if isinstance(attribute, dict) else ""
    return any(part.isdecimal() and int(part) > 0 for part in str(name).split("."))


def compact(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False)


def cut(value, name=""):
    if isinstance(value, str):
        return short(value, name)
    if isinstance(value, list):
        return [cut(one, name) for one in value if not is_later_part(one)]
    if isinstance(value, dict):
        if value.keys() == {"key", "value"}:
            kept = cut(value["value"], value["key"])
            is_unread = "stringValue" not in kept and not value["key"].endswith(READ)
            if is_unread and len(compact(kept)) > LONG:
                kept = {"stringValue": compact(kept)[:40] + "..."}
            return {"key": value["key"], "value": kept}
        return {key: cut(one, name if key.endswith("Value") else key) for key, one in value.items()}
    return value


def without_repeated(exports):
    """Codex writes thousands of spans about its own work. This keeps the first ones, all that
    name a tool, and what stands around these. It leaves out where in the code they come from."""
    scopes = [s for e in exports for r in e["resourceSpans"] for s in r["scopeSpans"]]
    parents = {span["spanId"]: span.get("parentSpanId") for s in scopes for span in s["spans"]}
    kept = set()
    for span in (span for scope in scopes for span in scope["spans"]):
        names = {attribute["key"] for attribute in span.get("attributes", [])}
        if len(kept) < 50 or names & TOOLS_OF_CODEX:
            at = span["spanId"]
            while at in parents and at not in kept:
                kept.add(at)
                at = parents[at]
    for scope in scopes:
        scope["spans"] = [span for span in scope["spans"] if span["spanId"] in kept]
        for span in scope["spans"]:
            span.pop("events", None)
            attributes = span.get("attributes", [])
            span["attributes"] = [a for a in attributes if not a["key"].startswith(ABOUT_CODE)]
    return exports


def write(source, target, program):
    target.parent.mkdir(parents=True, exist_ok=True)
    if source.suffix == ".eval":  # packed, and small enough
        shutil.copyfile(source, target)
        return
    text = source.read_text(encoding="utf-8")
    has_lines = source.suffix == ".jsonl"
    values = [json.loads(line) for line in text.splitlines()] if has_lines else [json.loads(text)]
    if program == "codex-otel" and source.name != "truth.json":
        values = without_repeated(values)
    target.write_text("".join(compact(cut(v)) + "\n" for v in values), encoding="utf-8")


def main(results):
    for program, scenarios in CHOSEN.items():
        for scenario in scenarios.split():
            found = [Path(r) / program / scenario for r in results]
            folder = next(f for f in found if f.is_dir())
            target = FIXTURES / program / scenario
            shutil.rmtree(target, ignore_errors=True)
            for file in sorted(folder.rglob("*")):
                name = file.relative_to(folder)
                if file.is_file() and not any(fnmatch(str(name), o) for o in OTHER_FILES):
                    write(file, target / name, program)


if __name__ == "__main__":
    main(sys.argv[1:])
