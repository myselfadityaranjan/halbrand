"""`halbrand import` turns a folder of traces into a study without hiding what went wrong."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand.adapters import import_traces
from halbrand.cli import main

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
    counts = {(r["runner"], r["agent"]): (r["traces"], r["missing"]) for r in report["runs"]}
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
    assert sorted(report["unreadable"].values()) == [1, 1]
    assert any("Action: unknown" in reason for reason in report["unreadable"])
    assert any("not valid JSON" in reason for reason in report["unreadable"])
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
    assert found.startswith("openhands/alpha") and reason in found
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
    assert import_traces(folder, tmp_path / "s.hb")["unreadable"] == {}
    rows = hb.Study(tmp_path / "s.hb").bundle.read_assignments()
    found = {a["trial_id"]: a["terminal_status"] for a in rows}
    assert found["t1/mini/alpha"] == found["t1/openhands/alpha"] == "completed"


def test_one_file_that_cannot_be_opened_does_not_stop_the_import(
    folder: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    read_text = Path.read_text

    def refuse_one(path: Path, *args: Any, **kwargs: Any) -> str:
        if path.as_posix().endswith("openhands/alpha/t1.json"):
            raise PermissionError(13, "Permission denied")
        return read_text(path, *args, **kwargs)

    monkeypatch.setattr(Path, "read_text", refuse_one)
    report = import_traces(folder, tmp_path / "s.hb")
    assert report["unreadable"] == {
        "openhands/alpha: the file could not be opened (Permission denied)": 1
    }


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
        ({"layout": "{agent}/{task}.json"}, "must say where {runner}"),
        ({"layout": "{runner}/{agent}/{task}/{run}.json"}, "uses {run}"),
        ({"layout": "{runner}/{agent}/{task}.traj"}, "no OpenHands or mini-swe-agent"),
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
