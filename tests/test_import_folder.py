"""`halbrand import` turns a folder of traces into a study without hiding what went wrong."""

from __future__ import annotations

import itertools
import json
import os
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand.adapters import import_traces
from halbrand.cli import main
from halbrand.storage import RunBundle

SECRET = "cat private_notes.py"


def openhands_trace(*commands: str) -> list[dict[str, Any]]:
    calls = [
        {"function": {"name": "execute_bash", "arguments": json.dumps({"command": c})}}
        for c in commands
    ]
    return [{"role": "assistant", "content": "thinking", "tool_calls": [c]} for c in calls]


def mini_trace(*commands: str) -> dict[str, Any]:
    replies = [f"THOUGHT: x\n\n```bash\n{c}\n```" for c in commands]
    return {"messages": [{"role": "assistant", "content": r} for r in replies]}


def write(root: Path, name: str, content: Any) -> None:
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content if isinstance(content, str) else json.dumps(content))


@pytest.fixture
def folder(tmp_path: Path) -> Path:
    """Two agents on two harnesses over three tasks, with one run missing."""
    root = tmp_path / "traces"
    for task in ("t1", "t2", "t3"):
        for agent, command in (("alpha", SECRET), ("beta", "pytest")):
            write(root, f"openhands/{agent}/{task}.json", openhands_trace(command, "ls"))
            write(root, f"mini/{agent}/{task}.json", mini_trace(command, "ls"))
    (root / "mini/beta/t3.json").unlink()
    return root


def test_every_planned_run_is_in_the_study(folder: Path, tmp_path: Path) -> None:
    report = import_traces(folder, tmp_path / "s.hb")
    assert report["tasks"] == 3
    counts = {(r["harness"], r["agent"]): (r["traces"], r["missing"]) for r in report["runs"]}
    assert counts == {
        ("mini", "alpha"): (3, 0),
        ("mini", "beta"): (2, 1),
        ("openhands", "alpha"): (3, 0),
        ("openhands", "beta"): (3, 0),
    }
    bundle = hb.Study(tmp_path / "s.hb").bundle
    assert bundle.read_study_config()["candidates"] == ["alpha", "beta"]
    status = {a["trial_id"]: (a["terminal_status"], a["reason"]) for a in bundle.read_assignments()}
    assert len(status) == 12
    assert status.pop("t3/mini/beta") == ("failed", "no_trace")
    assert set(status.values()) == {("completed", None)}
    kinds = [o["event_kind"] for o in bundle.read_observations() if "beta" in o["trial_id"]]
    assert kinds == ["test", "read"] * 5


def test_nothing_private_is_stored(folder: Path, tmp_path: Path) -> None:
    import_traces(folder, tmp_path / "s.hb")
    bundle = hb.Study(tmp_path / "s.hb").bundle
    stored = json.dumps([bundle.read_observations(), bundle.read_context(), bundle.read_labels()])
    assert "private" not in stored and "thinking" not in stored


def test_unreadable_traces_fail_and_other_files_are_ignored(folder: Path, tmp_path: Path) -> None:
    unknown = [{"role": "assistant", "content": "Action: unknown"}]
    write(folder, "openhands/alpha/t1.json", unknown)
    write(folder, "mini/alpha/t2.json", '{"messages": [')
    write(folder, "mini/alpha/preds.json", {"t1": {"patch": "x"}})
    write(folder, "README.md", "about these runs")
    report = import_traces(folder, tmp_path / "s.hb")
    assert [(u["traces"], u["examples"]) for u in report["unreadable"]] == [
        (1, ["mini/alpha/t2.json"]),
        (1, ["openhands/alpha/t1.json"]),
    ]
    broken, unknown_actions = (u["reason"] for u in report["unreadable"])
    assert broken == "not valid JSON" and "Action: unknown" in unknown_actions
    assert report["ignored_examples"] == ["README.md", "mini/alpha/preds.json"]
    assert report["tasks"] == 3
    rows = hb.Study(tmp_path / "s.hb").bundle.read_assignments()
    failed = {a["trial_id"]: a["reason"] for a in rows if a["terminal_status"] == "failed"}
    assert failed == {
        "t1/openhands/alpha": "unreadable_trace",
        "t2/mini/alpha": "unreadable_trace",
        "t3/mini/beta": "no_trace",
    }


@pytest.mark.parametrize(
    ("trace", "reason"),
    [
        ([{"role": "assistant", "tool_calls": [{"id": "1"}]}], "unexpected structure"),
        ({"messages": ["hello"]}, "unexpected structure"),
        # A newer mini-swe-agent calls tools instead of writing a bash block.
        ({"messages": [{"role": "assistant", "content": "", "tool_calls": [{}]}]}, "no action"),
        ([{"role": "user", "content": "hi"}], "no action"),
    ],
)
def test_traces_from_other_versions_are_reported_not_counted_as_idle(
    folder: Path, tmp_path: Path, trace: Any, reason: str
) -> None:
    write(folder, "openhands/alpha/t1.json", trace)
    report = import_traces(folder, tmp_path / "s.hb")
    [found] = report["unreadable"]
    assert (found["harness"], found["agent"]) == ("openhands", "alpha")
    assert reason in found["reason"]
    rows = hb.Study(tmp_path / "s.hb").bundle.read_assignments()
    [row] = [a for a in rows if a["trial_id"] == "t1/openhands/alpha"]
    assert (row["terminal_status"], row["reason"]) == ("failed", "unreadable_trace")


def test_an_agent_that_got_nothing_done_still_completed_its_run(
    folder: Path, tmp_path: Path
) -> None:
    """Real Kimi K2 runs: the harness refused replies with two commands, then the agent gave up."""
    refused = "```bash\nls\n```\n```bash\ncat a.py\n```"
    gave_up = "```bash\necho COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT\n```"
    replies = [{"role": "assistant", "content": text} for text in (refused, gave_up)]
    write(folder, "mini/alpha/t1.json", {"messages": replies})
    finish = {"id": "1", "function": {"name": "finish", "arguments": "{}"}}
    write(folder, "openhands/alpha/t1.json", [{"role": "assistant", "tool_calls": [finish]}])
    assert import_traces(folder, tmp_path / "s.hb")["unreadable"] == []
    rows = hb.Study(tmp_path / "s.hb").bundle.read_assignments()
    found = {a["trial_id"]: a["terminal_status"] for a in rows}
    assert found["t1/mini/alpha"] == found["t1/openhands/alpha"] == "completed"


@pytest.mark.skipif(
    os.name == "nt" or not hasattr(os, "geteuid") or os.geteuid() == 0,
    reason="needs file permissions",
)
def test_a_file_that_cannot_be_opened_is_a_failed_run_but_a_folder_stops_the_import(
    folder: Path, tmp_path: Path
) -> None:
    locked = folder / "openhands/alpha/t1.json"
    locked.chmod(0)
    [found] = import_traces(folder, tmp_path / "s.hb")["unreadable"]
    assert found["reason"] == "the file could not be opened (Permission denied)"
    locked.parent.chmod(0)
    try:
        with pytest.raises(ValueError, match="openhands/alpha cannot be opened: Permission denied"):
            import_traces(folder, tmp_path / "again.hb")
    finally:
        locked.parent.chmod(0o755)
    assert not (tmp_path / "again.hb").exists()


@pytest.mark.skipif(os.name == "nt", reason="links need extra rights on Windows")
def test_linked_folders_are_read_like_any_other(folder: Path, tmp_path: Path) -> None:
    (folder / "mini").rename(tmp_path / "elsewhere")
    (folder / "mini").symlink_to(tmp_path / "elsewhere")
    (folder / "mini/alpha/loop").symlink_to(folder)
    report = import_traces(folder, tmp_path / "s.hb")
    assert [r["harness"] for r in report["runs"]] == ["mini", "mini", "openhands", "openhands"]


def test_repeated_runs_and_versions_are_kept_apart(folder: Path, tmp_path: Path) -> None:
    other = tmp_path / "other"
    for path in folder.rglob("*.json"):
        harness, agent, name = path.relative_to(folder).parts
        for run in ("1", "2"):
            write(other, f"{harness}-v{run}/{agent}/run{run}/{name}", path.read_text())
    layout = "{harness}-v{version}/{agent}/run{run}/{task}.json"
    report = import_traces(other, tmp_path / "s.hb", layout=layout)
    assert report["runs"][0] == {
        "harness": "mini",
        "agent": "alpha",
        "traces": 6,
        "unreadable": 0,
        "missing": 0,
        "versions": {"1": 3, "2": 3},
    }
    assert "mini did not run in the same version" in report["warnings"][0]
    context = {r["trial_id"]: r for r in hb.Study(tmp_path / "s.hb").bundle.read_context()}
    assert context["t1/mini/alpha/2"]["harness_version"] == "2"
    assert len(context) == 22 + 1  # Nobody ran t3 with beta in mini, which counts once.


def test_a_study_with_repeated_runs_can_be_planned_and_checked(tmp_path: Path) -> None:
    traces = tmp_path / "traces"
    for task, run in itertools.product(range(12), ("1", "2")):
        for agent, command in (("alpha", "cat a.py"), ("beta", "pytest")):
            write(traces, f"openhands/{agent}/{run}/t{task}.json", openhands_trace(command, "ls"))
            write(traces, f"mini/{agent}/{run}/t{task}.json", mini_trace(command, "ls"))
    import_traces(traces, tmp_path / "s.hb", layout="{harness}/{agent}/{run}/{task}.json")
    study = hb.Study(tmp_path / "s.hb")
    coverage = study.plan()["coverage"]
    assert (coverage["complete_blocks"], coverage["missing_count"]) == (8, 0)
    assert study.check()["comparisons"][0]["agents"] == ["alpha", "beta"]


def test_a_stopped_import_removes_only_what_it_wrote(
    folder: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    mine = tmp_path / f".s.hb.{os.getpid()}"
    write(mine, "notes.txt", "mine")

    def stop(*_: Any, **__: Any) -> None:
        raise KeyboardInterrupt

    monkeypatch.setattr(RunBundle, "write_labels", stop)
    with pytest.raises(KeyboardInterrupt):
        import_traces(folder, tmp_path / "s.hb")
    assert (mine / "notes.txt").read_text() == "mine"
    assert {p.name for p in tmp_path.iterdir()} == {"traces", mine.name}


def test_a_place_that_holds_files_is_left_alone(folder: Path, tmp_path: Path) -> None:
    notes = tmp_path / "s.hb" / "study.toml"
    notes.parent.mkdir()
    notes.write_text("mine")
    with pytest.raises(ValueError, match="not an empty folder"):
        import_traces(folder, notes.parent)
    assert notes.read_text() == "mine"
    notes.unlink()
    import_traces(folder, notes.parent)
    with pytest.raises(ValueError, match="already holds a study"):
        import_traces(folder, notes.parent)


def test_an_interrupted_import_leaves_nothing_behind(
    folder: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def interrupt(*_: Any, **__: Any) -> None:
        raise KeyboardInterrupt

    monkeypatch.setattr(RunBundle, "write_labels", interrupt)
    with pytest.raises(KeyboardInterrupt):
        import_traces(folder, tmp_path / "s.hb")
    assert [p.name for p in tmp_path.iterdir()] == ["traces"]


def test_a_harness_an_agent_never_used_is_not_a_failure(folder: Path, tmp_path: Path) -> None:
    for path in (folder / "mini/beta").iterdir():
        path.unlink()
    import_traces(folder, tmp_path / "s.hb")
    ids = {a["trial_id"] for a in hb.Study(tmp_path / "s.hb").bundle.read_assignments()}
    assert len(ids) == 9 and not any("mini/beta" in i for i in ids)


def test_names_of_any_length_and_spelling_can_be_imported(folder: Path, tmp_path: Path) -> None:
    """Ids hold 64 plain characters, but real names of tasks and models can need more."""
    task, twin = "a-project-with-a-long-name__" + "x" * 60 + "-1", "t 1"
    for path in list(folder.rglob("t[12].json")):
        path.rename(path.with_name(f"{task if path.stem == 't1' else twin}.json"))
    for runner in ("mini", "openhands"):
        (folder / runner / "alpha").rename(folder / runner / "maker alpha (free)")
    assert import_traces(folder, tmp_path / "s.hb")["tasks"] == 3
    study = hb.Study(tmp_path / "s.hb")
    rows = study.bundle.read_assignments()
    assert len({a["trial_id"] for a in rows}) == 12 and len({a["block_id"] for a in rows}) == 3
    assert {row["target"] for row in study.bundle.read_labels()} == {"maker alpha (free)", "beta"}
    assert "t3/mini/beta" in {a["trial_id"] for a in rows}
    assert study.check()["comparisons"][0]["verdict"] == "too_few_tasks"


def test_layout_says_where_the_names_are(folder: Path, tmp_path: Path) -> None:
    other = tmp_path / "other"
    for path in folder.rglob("*.json"):
        runner, agent, task = path.relative_to(folder).with_suffix("").parts
        write(other, f"{agent}_on_{runner}/{task}/{task}.traj.json", path.read_text())
    layout = "{agent}_on_{runner}/{task}/{task}.traj.json"
    report = import_traces(other, tmp_path / "s.hb", layout=layout)
    assert report["tasks"] == 3 and len(report["runs"]) == 4


@pytest.mark.parametrize(
    ("options", "message"),
    [
        ({"layout": "{agent}/{task}.json"}, "must say where {harness}"),
        ({"layout": "{runner}/{agent}/{task}/{seed}.json"}, "uses {seed}"),
        ({"layout": "{runner}/{agent}/{task}.traj"}, "for example mini/alpha/t1.json"),
        ({"cutoffs": [5, 5]}, "different whole numbers"),
        ({"outsiders": ["gamma"]}, "no traces of outsider gamma; found alpha, beta"),
        ({"outsiders": ["beta"]}, "at least two agents, but only alpha"),
    ],
)
def test_unusable_requests_say_what_to_change(
    folder: Path, tmp_path: Path, options: dict[str, Any], message: str
) -> None:
    with pytest.raises(ValueError, match=message):
        import_traces(folder, tmp_path / "s.hb", **options)
    assert not (tmp_path / "s.hb").exists()


def test_outsiders_are_kept_apart(folder: Path, tmp_path: Path) -> None:
    for path in (folder / "openhands/alpha").iterdir():
        write(folder, f"openhands/gamma/{path.name}", path.read_text())
    import_traces(folder, tmp_path / "s.hb", outsiders=iter(["gamma"]))
    bundle = hb.Study(tmp_path / "s.hb").bundle
    assert bundle.read_study_config()["outside_candidate_test"] is True
    roles = {a["trial_id"].split("/")[2]: a["planned_role"] for a in bundle.read_assignments()}
    assert roles == {"alpha": "known", "beta": "known", "gamma": "outsider"}


def test_import_from_the_command_line(
    folder: Path, tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    out = str(tmp_path / "s.hb")
    assert main(["import", str(folder), "--out", out]) == 0
    shown = capsys.readouterr().out
    assert "Imported 3 tasks" in shown and "Missing" in shown
    assert main(["import", str(folder), "--out", out]) == 2
    assert "already holds a study" in capsys.readouterr().err
    assert main(["plan", out, "--json"]) == 3  # one run is missing
    assert json.loads(capsys.readouterr().out)["warnings"]
    assert main(["audit", out, "--json"]) == 0
