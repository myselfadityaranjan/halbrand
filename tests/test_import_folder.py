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


def test_a_harness_an_agent_never_used_is_not_a_failure(folder: Path, tmp_path: Path) -> None:
    for path in (folder / "mini/beta").iterdir():
        path.unlink()
    import_traces(folder, tmp_path / "s.hb")
    ids = {a["trial_id"] for a in hb.Study(tmp_path / "s.hb").bundle.read_assignments()}
    assert len(ids) == 9 and not any("mini/beta" in i for i in ids)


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
    import_traces(folder, tmp_path / "s.hb", outsiders=["gamma"])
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
