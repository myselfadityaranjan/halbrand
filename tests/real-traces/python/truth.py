"""Writes truth.json: which calls a run really had.

It comes from the log of the scripted model (what was asked for) and the log of the tools
(what ran, and when). It never looks at the spans.
"""

import json
import os
import subprocess

from plays import RUNS


def read_lines(path):
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as lines:
        return [json.loads(line) for line in lines if line.strip()]


def count_spans(path):
    return sum(
        len(scope.get("spans", []))
        for line in read_lines(path)
        for resource in line.get("resourceSpans", [])
        for scope in resource.get("scopeSpans", [])
    )


def versions(python, packages):
    code = "import sys, importlib.metadata as m\nfor p in sys.argv[1:]:\n    try: print(p, m.version(p))\n    except Exception: print(p, 'missing')"
    done = subprocess.run([python, "-c", code, *packages], capture_output=True, text=True)
    return dict(line.split() for line in done.stdout.splitlines())


def same(asked, run):
    return asked["tool"] == run["tool"] and asked["arguments"] == run["arguments"]


def calls_of(play, answers, started, ended):
    """The calls that the model asked for in a play, each with what the tools wrote down."""
    calls = []
    for answer in answers:
        if answer["play"] != play:
            continue
        for asked in answer["calls"]:
            call = {
                "tool": asked["tool"],
                "arguments": asked["arguments"],
                "id": asked["id"],
                "play": play,
                "turn": answer["turn"],
            }
            if asked["asked_as"] != asked["tool"]:
                call["asked_as"] = asked["asked_as"]
            start = next((line for line in started if same(asked, line)), None)
            if start:
                started.remove(start)
                call["started_ns"] = start["time_ns"]
                end = next((line for line in ended if same(asked, line)), None)
                if end:
                    ended.remove(end)
                    call["ended_ns"] = end["time_ns"]
                    if "error" in end:
                        call["failed"] = end["error"]
            calls.append(call)
    return calls


OWN_TOOLS = ("ask_helper", "handoff", "final_answer")  # tools of the program itself write no log
ANSWER = (
    "final_result"  # Pydantic AI asks for a structured answer like this. It is no tool that runs.
)


def sort_out(calls):
    """Calls that ran, and calls that were asked for but never ran."""
    calls = [c for c in calls if c["tool"] != ANSWER]
    ran = [c for c in calls if "started_ns" in c or c["tool"] in OWN_TOOLS]
    return ran, [c for c in calls if c not in ran]


STOPPED = "time limit"  # what run.py says if it had to stop the program


def ending(plays, log, code, scenario):
    if scenario == "killed" or code == STOPPED:
        return "killed"
    if scenario == "step_limit":
        return "step limit"
    mine = [line for line in log if line.get("play") in plays]
    if mine and mine[-1]["event"] == "error":
        return "model error"
    if mine and mine[-1]["event"] == "answer without tools":
        return "done"
    if (
        mine
        and mine[-1]["event"] == "answer"
        and (
            mine[-1]["text"]
            or any(c["tool"] in ("final_answer", ANSWER) for c in mine[-1]["calls"])
        )
    ):
        return "done" if any(line.get("calls") for line in mine) else "no call"
    return f"unknown, exit code {code}"


def write(name, program, scenario, out, logs, code, python):
    log = read_lines(f"{logs}/model.jsonl")
    answers = [line for line in log if line["event"] == "answer"]
    tool_log = read_lines(f"{logs}/tools.jsonl")
    started = [line for line in tool_log if line["event"] == "start"]
    ended = [line for line in tool_log if line["event"] == "end"]
    problems = [
        f"{line['event']}: {line.get('tool') or line.get('path') or ''}"
        for line in log
        if line["event"] in ("tool not offered", "no play", "unknown path")
    ]
    runs = []
    for plays, helpers in RUNS[scenario]:
        calls, never_ran = sort_out(
            [c for play in plays for c in calls_of(play, answers, started, ended)]
        )
        inner, _ = sort_out(
            [c for play in helpers for c in calls_of(play, answers, started, ended)]
        )
        side_by_side = any(
            a.get("ended_ns", a.get("started_ns", 0)) > b.get("started_ns", 1 << 62)
            for a, b in zip(calls, calls[1:])
        )
        run = {
            "calls": calls,
            "order_is_fixed": not side_by_side,
            "ended": ending(plays, log, code, scenario),
            "subagent_calls": len(inner),
        }
        if inner:
            run["calls_of_subagents"] = inner
        if never_ran:
            run["asked_but_never_ran"] = never_ran
        runs.append(run)
        if not calls and any(p not in ("no_call", "model_error_500") for p in plays):
            problems.append(f"no calls in {plays}")
        if run["ended"].startswith("unknown"):
            problems.append(run["ended"])
    if started:
        problems.append(f"{len(started)} calls ran that nobody asked for")
    expected = scenario in ("killed", "model_error", "model_error_500", "step_limit") or code == 0
    if code == STOPPED:
        problems.append("run.py stopped the program at its time limit")
    elif not expected:
        problems.append(f"exit code {code}")
    if not os.path.exists(f"{out}/spans.jsonl") or not count_spans(f"{out}/spans.jsonl"):
        problems.append("no spans")
    known = versions(
        python, [program["package"], *program.get("instrumentation", []), "opentelemetry-sdk"]
    )
    record = {
        "program": program["package"],
        "version": known.get(program["package"]),
        "instrumentation": {p: known.get(p) for p in program["instrumentation"]}
        if program.get("instrumentation")
        else None,
        "scenario": scenario,
        "complete": scenario != "killed" and code != STOPPED,
        "runs": runs,
        "arguments_recorded": program.get("defaults_note", "default settings")
        if scenario.endswith("_default")
        else program.get("record_note", "recorded by default"),
        "opentelemetry_sdk": known.get("opentelemetry-sdk"),
        "note": program.get("notes", {}).get(scenario, program.get("note", "")),
        "problems": problems,
    }
    with open(f"{out}/truth.json", "w", encoding="utf-8") as target:
        json.dump(record, target, indent=1, ensure_ascii=False)
        target.write("\n")
    return problems
