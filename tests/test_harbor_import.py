"""Runs made with Harbor can be imported, whichever harness it used."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand.adapters import Actions, import_traces, read_trace
from halbrand.cli import main

AGENT_FAULT = {"exception_type": "AgentTimeoutError", "policy": {"has_valid_reward": True}}
API_FAULT = {"exception_type": "ApiRateLimitError", "policy": {"has_valid_reward": False}}
GRADING_FAULT = {"exception_type": "VerifierTimeoutError", "policy": {"has_valid_reward": False}}


def step(*calls: tuple[str, dict[str, Any]], **more: Any) -> dict[str, Any]:
    made = [{"tool_call_id": "1", "function_name": n, "arguments": a} for n, a in calls]
    return {"step_id": 1, "source": "agent", "message": "private", "tool_calls": made} | more


def log(harness: str, *steps: dict[str, Any]) -> dict[str, Any]:
    start = {"step_id": 1, "source": "user", "message": "private task"}
    agent = {"name": harness, "version": "1"}
    return {"schema_version": "ATIF-v1.7", "agent": agent, "steps": [start, *steps]}


def shell(tool: str, *commands: str) -> list[dict[str, Any]]:
    return [step((tool, {"command": c})) for c in commands]


def trial(
    jobs: Path, harness: str, model: str, task: str, trace: Any, error: Any = None, version="1"
) -> Path:
    """One trial folder. Its name is not enough to tell what ran, but its result.json is."""
    folder = jobs / "job" / f"trial{len(list(jobs.rglob('result.json')))}"
    folder.mkdir(parents=True)
    info = {"name": harness, "version": version}
    info["model_info"] = {"name": f"maker/{model}", "provider": "openrouter"}
    result = {"trial_name": folder.name, "task_name": task, "agent_info": info}
    (folder / "result.json").write_text(json.dumps(result | {"exception_info": error}))
    if trace is not None:
        trace["session_id"] = folder.name
        (folder / "agent").mkdir()
        (folder / "agent" / "trajectory.json").write_text(json.dumps(trace))
    return folder


@pytest.fixture
def jobs(tmp_path: Path) -> Path:
    root = tmp_path / "jobs"
    for task in ("org/t1", "org/t2"):
        for model, command in (("alpha", "cat private.py"), ("beta", "pytest")):
            mini = log("mini-swe-agent", *shell("bash", command, "ls"))
            trial(root, "mini-swe-agent", model, task, mini)
            trial(root, "opencode-v2", model, task, log("opencode-v2", *shell("shell", command)))
    (root / "job" / "result.json").write_text(json.dumps({"id": "job", "n_total_trials": 8}))
    return root


def read(trace: Any) -> Actions:
    actions = read_trace(json.dumps(trace))
    assert actions is not None
    return actions


def rows(study: Path) -> dict[str, tuple[str, str | None]]:
    found = hb.Study(study).bundle.read_assignments()
    return {a["trial_id"]: (a["terminal_status"], a["reason"]) for a in found}


def test_mini_swe_agent_runs_shell_commands() -> None:
    submit = "echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT && git diff"
    steps = shell("bash", "grep -r x .", "sed -i s/a/b/ f", submit)
    actions = read(log("mini-swe-agent", *steps))
    assert actions.shared == [(1, "search"), (2, "edit")]
    assert actions.requests == 3


def test_openhands_has_a_terminal_and_an_editor() -> None:
    steps = [
        step(("terminal", {"command": "pytest -q", "is_input": False})),
        step(("terminal", {"command": "y", "is_input": True})),
        step(("file_editor", {"command": "view", "path": "/private.py"})),
        step(("file_editor", {"command": "str_replace", "path": "/private.py"})),
        step(("think", {"thought": "private"})),
        step(("task_tracker", {"command": "plan"})),
        step(("invoke_skill", {"name": "x"})),
        step(("finish", {"message": "private"})),
    ]
    actions = read(log("openhands-sdk", *steps))
    assert actions.shared == [(1, "test"), (2, "other"), (3, "read"), (4, "edit"), (7, "other")]
    assert [name for _, name in actions.tools][4:] == ["think", "task_tracker", "invoke_skill"]


@pytest.mark.parametrize("harness", ["opencode", "opencode-v2"])
def test_opencode_has_a_tool_for_each_action(harness: str) -> None:
    used = ("read", "grep", "glob", "edit", "write", "patch", "todowrite", "subagent", "webfetch")
    calls = [(name, {"path": "private.py"}) for name in used]
    actions = read(log(harness, step(*calls), *shell("shell", "python x.py")))
    kinds = ["read", "search", "search", "edit", "edit", "edit", "other", "other", "run"]
    assert [kind for _, kind in actions.shared] == kinds
    assert [n for n, _ in actions.shared] == [1, 2, 3, 4, 5, 6, 8, 9, 10]


def test_steps_repeated_from_an_earlier_log_are_not_counted_twice() -> None:
    old = step(("bash", {"command": "ls"}), is_copied_context=True)
    assert len(read(log("mini-swe-agent", old, *shell("bash", "ls"))).tools) == 1


def test_an_agent_that_only_talked_was_idle_but_one_that_never_replied_is_not_a_run() -> None:
    talked = {"step_id": 2, "source": "agent", "message": "I cannot do this."}
    assert read(log("opencode-v2", talked)).tools == []
    with pytest.raises(ValueError, match="ended before the agent did anything"):
        read(log("opencode-v2"))


def test_the_tools_of_other_harnesses_are_asked_for() -> None:
    with pytest.raises(
        ValueError, match=r'\[goose\]\nshell = "\?"  # 1 call in 1 run, with command'
    ):
        read(log("goose", *shell("shell", "ls")))


def test_a_harbor_job_becomes_a_study(jobs: Path, tmp_path: Path) -> None:
    report = import_traces(jobs, tmp_path / "s.hb", layout="harbor")
    assert report["tasks"] == 2 and report["unreadable"] == []
    assert {(r["harness"], r["agent"], r["traces"]) for r in report["runs"]} == {
        (h, a, 2) for h in ("mini-swe-agent", "opencode-v2") for a in ("maker/alpha", "maker/beta")
    }
    bundle = hb.Study(tmp_path / "s.hb").bundle
    assert set(rows(tmp_path / "s.hb").values()) == {("completed", None)}
    stored = json.dumps([bundle.read_observations(), bundle.read_context(), bundle.read_labels()])
    assert "private" not in stored


def test_only_runs_that_harbor_or_the_api_broke_count_as_failed(jobs: Path, tmp_path: Path) -> None:
    done = log("mini-swe-agent", *shell("bash", "ls"))
    for task, trace, error in (
        ("t3", done, AGENT_FAULT),
        ("t4", done, GRADING_FAULT),
        ("t5", done, API_FAULT),
        ("t6", None, {"exception_type": "EnvironmentStartTimeoutError"}),
        ("t7", None, None),
    ):
        trial(jobs, "mini-swe-agent", "alpha", task, trace, error)
    report = import_traces(jobs, tmp_path / "s.hb", layout="harbor")
    found = rows(tmp_path / "s.hb")
    status = {t: found[f"{t}/mini-swe-agent/maker/alpha"][0] for t in ("t3", "t4")}
    assert set(status.values()) == {"completed"}
    status = {t: found[f"{t}/mini-swe-agent/maker/alpha"][0] for t in ("t5", "t6", "t7")}
    assert set(status.values()) == {"failed"}
    reasons = " ".join(u["reason"] for u in report["unreadable"])
    assert "ApiRateLimitError" in reasons and "EnvironmentStartTimeoutError" in reasons
    assert "no agent/trajectory.json" in reasons


def test_the_newer_log_format_is_read_too(jobs: Path, tmp_path: Path) -> None:
    folder = trial(jobs, "opencode-v2", "alpha", "t3", None)
    (folder / "agent").mkdir()
    agent = {"name": "opencode-v2"}
    call = {"name": "shell", "arguments": {"command": "pytest"}}
    rows = (
        {"type": "meta", "meta": {"schema_version": "ATIF-v2.0"}},
        {"type": "trajectory", "trajectory_id": "m", "trajectory": {"agent": agent}},
        {"type": "step", "trajectory_id": "m", "step": {"source": "agent", "actions": [call]}},
    )
    newer = folder / "agent" / "trajectory.atif.jsonl"
    newer.write_text("".join(json.dumps(row) + "\n" for row in rows))
    assert import_traces(jobs, tmp_path / "s.hb", layout="harbor")["unreadable"] == []
    events = hb.Study(tmp_path / "s.hb").bundle.read_observations()
    [kind] = [e["event_kind"] for e in events if e["trial_id"].startswith("t3/")]
    assert kind == "test"
    newer.write_text("{}\n")
    report = import_traces(jobs, tmp_path / "again.hb", layout="harbor")
    assert "trajectory.atif.jsonl is not a log of Harbor" in report["unreadable"][0]["reason"]


def test_a_damaged_result_file_leaves_its_run_missing(jobs: Path, tmp_path: Path) -> None:
    broken = trial(jobs, "mini-swe-agent", "alpha", "t3", None) / "result.json"
    broken.write_text('{"trial_name": ')
    trial(jobs, "opencode-v2", "alpha", "t3", log("opencode-v2", *shell("shell", "ls")))
    report = import_traces(jobs, tmp_path / "s.hb", layout="harbor")
    assert f"example {broken.relative_to(jobs).as_posix()}" in report["warnings"][0]
    assert rows(tmp_path / "s.hb")["t3/mini-swe-agent/maker/alpha"] == ("failed", "no_trace")


def test_models_that_share_a_short_name_stay_apart(jobs: Path, tmp_path: Path) -> None:
    folder = trial(jobs, "opencode-v2", "alpha", "t3", log("opencode-v2", *shell("shell", "ls")))
    result = (folder / "result.json").read_text()
    (folder / "result.json").write_text(result.replace("maker/alpha", "other/alpha:free"))
    report = import_traces(jobs, tmp_path / "s.hb", layout="harbor")
    assert {r["agent"] for r in report["runs"]} == {"maker/alpha", "maker/beta", "other/alpha:free"}


def test_repeated_runs_of_a_task_are_all_kept(jobs: Path, tmp_path: Path) -> None:
    again = log("mini-swe-agent", *shell("bash", "ls"), *shell("bash", "ls"))
    trial(jobs / "again", "mini-swe-agent", "alpha", "org/t1", again)
    report = import_traces(jobs, tmp_path / "s.hb", layout="harbor")
    assert report["runs"][0]["traces"] == 3
    assert "has 1 run of some tasks and 2 of others" in report["warnings"][0]
    found = rows(tmp_path / "s.hb")
    assert {f"org/t1/mini-swe-agent/maker/alpha{n}" for n in ("", "/2")} <= found.keys()


def test_a_trial_that_was_cut_off_is_pointed_out(jobs: Path, tmp_path: Path) -> None:
    (jobs / "job/cut").mkdir()
    (jobs / "job/cut/config.json").write_text(json.dumps({"trial_name": "cut"}))
    (jobs / "job/config.json").write_text(json.dumps({"job_name": "job"}))
    [warning] = import_traces(jobs, tmp_path / "s.hb", layout="harbor")["warnings"]
    assert "1 Harbor trial has no usable result.json" in warning and "job/cut" in warning


def test_a_folder_without_harbor_runs_says_so(tmp_path: Path) -> None:
    empty = tmp_path / "empty"
    with pytest.raises(ValueError, match="there is no folder"):
        import_traces(empty, tmp_path / "s.hb", layout="harbor")
    empty.mkdir()
    with pytest.raises(ValueError, match="there are no files"):
        import_traces(empty, tmp_path / "s.hb", layout="harbor")
    (empty / "notes.txt").write_text("x")
    with pytest.raises(ValueError, match="no Harbor runs"):
        import_traces(empty, tmp_path / "s.hb", layout="harbor")


def test_mixed_harness_versions_are_pointed_out(
    jobs: Path, tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    newer = log("mini-swe-agent", *shell("bash", "ls"))
    trial(jobs, "mini-swe-agent", "alpha", "t3", newer, version="2")
    args = ["import", str(jobs), "--layout", "harbor", "--out", str(tmp_path / "s.hb")]
    assert main([*args, "--json"]) == 0
    runs = json.loads(capfd.readouterr().out)["runs"]
    assert [r["versions"] for r in runs] == [{"1": 2, "2": 1}, {"1": 2}, {"1": 2}, {"1": 2}]
    assert main([*args[:-1], str(tmp_path / "again.hb")]) == 0
    shown = " ".join(capfd.readouterr().out.split())
    assert "1 (maker/alpha, maker/beta); 2 (maker/alpha)" in shown
    context = hb.Study(tmp_path / "s.hb").bundle.read_context()
    assert {r.get("harness_version") for r in context} == {"1", "2", None}


def test_the_usual_layout_points_harbor_users_to_theirs(jobs: Path, tmp_path: Path) -> None:
    with pytest.raises(ValueError, match="needs the layout 'harbor'"):
        import_traces(jobs, tmp_path / "s.hb")
