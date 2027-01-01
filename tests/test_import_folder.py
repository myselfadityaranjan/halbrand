"""`halbrand import` turns a folder of traces into a study without hiding what went wrong."""

from __future__ import annotations

import itertools
import json
import os
import signal
import subprocess
import sys
import threading
import zipfile
from pathlib import Path
from random import Random
from typing import Any

import pytest

import halbrand as hb
from halbrand.adapters import import_traces, list_tools, read_trace
from halbrand.cli import main
from halbrand.reports import ImportedRuns

SECRET = "cat private_notes.py"


def openhands_trace(*commands: str) -> list[dict[str, Any]]:
    calls = [
        {"function": {"name": "execute_bash", "arguments": json.dumps({"command": c})}}
        for c in commands
    ]
    return [{"role": "assistant", "content": "thinking", "tool_calls": [c]} for c in calls]


def mini_trace(*commands: str) -> dict[str, Any]:
    return mini_replies(*(f"THOUGHT: x\n\n```bash\n{c}\n```" for c in commands))


def mini_replies(*replies: str) -> dict[str, Any]:
    messages = [{"role": "assistant", "content": reply} for reply in replies]
    info = {"exit_status": "LimitsExceeded"}
    return {"trajectory_format": "mini-swe-agent-1", "info": info, "messages": messages}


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


def test_an_error_about_one_agent_mentions_outsiders_only_if_there_are_any(tmp_path: Path) -> None:
    write(tmp_path, "traces/mini/alpha/t1.json", mini_trace("ls"))
    with pytest.raises(ValueError, match="but only alpha was found$"):
        import_traces(tmp_path / "traces", tmp_path / "s.hb")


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
        (mini_replies() | {"messages": ["hello"]}, "unexpected structure"),
        ({"messages": [{"role": "assistant", "content": "```bash\nls\n```"}]}, "no action"),
        ({"messages": [{"role": "assistant", "tool_calls": [{}]}]}, "unexpected structure"),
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
    trace = mini_replies(refused, gave_up)
    trace["info"]["exit_status"] = "Submitted"
    write(folder, "mini/alpha/t1.json", trace)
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
        "runs_per_task": [2, 2],
        "versions": {"1": 3, "2": 3},
        "unknown_versions": 0,
        "unknown_ends": 0,
        "copies": 5,
        "copy_example": ["mini-v1/alpha/run1/t1.json", "mini-v2/alpha/run2/t1.json"],
        "other_model": None,
        "steps": 12,
        "other_steps": 0,
        "commands": 12,
        "unclear_commands": 0,
        "unknown_programs": {},
        "spans": None,
    }
    assert report["runs"][0].keys() == ImportedRuns.__annotations__.keys()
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
    # Each of the 8 development tasks was run twice.
    assert (coverage["complete_blocks"], coverage["missing_count"]) == (16, 0)
    assert study.check()["comparisons"][0]["agents"] == ["alpha", "beta"]


@pytest.mark.usefixtures("ctrl_c_works")
def test_an_import_can_be_interrupted_and_leaves_nothing_behind(tmp_path: Path) -> None:
    trace = mini_trace(*["ls"] * 100_000)
    for agent in ("alpha", "beta"):
        write(tmp_path, f"traces/mini/{agent}/t0.json", trace)
        # The same file under many names takes long to read, but not to make.
        for task in range(1, 40):
            folder = tmp_path / "traces/mini" / agent
            os.link(folder / "t0.json", folder / f"t{task}.json")
    write(tmp_path, ".s.hb.unfinished.txt", "mine")
    # The timer can only go off during the import, which must let other threads work.
    timer = threading.Timer(0.1, signal.raise_signal, [signal.SIGINT])
    try:
        with pytest.raises(KeyboardInterrupt):
            timer.start()
            import_traces(tmp_path / "traces", tmp_path / "s.hb")
    finally:
        timer.cancel()
    assert {p.name for p in tmp_path.iterdir()} == {"traces", ".s.hb.unfinished.txt"}


def test_what_a_killed_import_left_behind_goes_away(folder: Path, tmp_path: Path) -> None:
    write(tmp_path, ".s.hb.unfinished/study/study.toml", "half")
    write(tmp_path, ".s.hb.unfinished/lock", "")
    import_traces(folder, tmp_path / "s.hb")
    assert {p.name for p in tmp_path.iterdir()} == {"traces", "s.hb"}
    assert hb.Study(tmp_path / "s.hb").check()["comparisons"]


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


def test_the_folder_that_you_are_in_can_become_the_study(
    folder: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    place = tmp_path / "place"
    place.mkdir()
    monkeypatch.chdir(place)
    assert main(["import", str(folder), "--out", "."]) == 0
    assert (Path.cwd() / "manifest.json").exists()
    assert sorted(path.name for path in tmp_path.iterdir()) == ["place", "traces"]


def test_a_study_can_be_made_in_the_current_folder(
    folder: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    here = tmp_path / "here"
    here.mkdir()
    monkeypatch.chdir(here)
    with pytest.raises(hb.HalbrandError, match="^out is empty; give the folder of the new study"):
        import_traces(folder, "")
    assert os.listdir(".") == []
    assert import_traces(folder, ".")["bundle"] == "."
    assert "manifest.json" in os.listdir(".") and hb.Study(".").plan()["status"] == "collect"
    assert sorted(os.listdir(tmp_path)) == ["here", "traces"]


def test_the_report_has_the_plain_path_of_the_study(folder: Path, tmp_path: Path) -> None:
    for name in ("a.hb/", "b.hb/.", "./c.hb"):
        found = import_traces(folder, f"{tmp_path}/{name}")
        assert found["bundle"] == str(tmp_path / name)
        assert Path(found["bundle"], "manifest.json").exists()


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
        ({"layout": "*/{agent}/{task}.json"}, "must say where {harness}"),
        ({"layout": "{runner}/{agent}/{task}/{seed}.json"}, "uses {seed}"),
        ({"layout": "{runner}/{agent}/{task}.traj"}, "for example mini/alpha/t1.json"),
        ({"cutoffs": [5, 5]}, "different whole numbers"),
        ({"outsiders": ["gamma"]}, "no traces of outsider gamma; found alpha, beta"),
        ({"outsiders": ["beta"]}, "only alpha was found besides the outsiders$"),
        ({"outsiders": ["alpha", "beta"]}, "every agent that was found is an outsider$"),
    ],
)
def test_unusable_requests_say_what_to_change(
    folder: Path, tmp_path: Path, options: dict[str, Any], message: str
) -> None:
    with pytest.raises(ValueError, match=message):
        import_traces(folder, tmp_path / "s.hb", **options)
    assert not (tmp_path / "s.hb").exists()


TOOLS = """[openhands]
read_mail = "read"
send_mail = "other"
"""


def mail_trace(*tools: str) -> list[dict[str, Any]]:
    calls = [{"function": {"name": tool, "arguments": '{"to": "private"}'}} for tool in tools]
    return [{"role": "assistant", "tool_calls": calls}]


def test_unknown_tools_stop_the_import_until_a_file_says_what_they_do(
    folder: Path, tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    write(folder, "openhands/alpha/t1.json", mail_trace("read_mail", "send_mail", "send_mail"))
    out = tmp_path / "s.hb"
    assert main(["import", str(folder), "--out", str(out)]) == 2
    asked = capfd.readouterr().err
    assert '[openhands]\nread_mail = "?"  # 1 call in 1 run, with to\n' in asked
    assert "--tools tools.toml" in asked and "private" not in asked
    assert not out.exists()

    assert main(["import", str(folder), "--list-tools"]) == 0
    listed = capfd.readouterr().out
    assert 'send_mail = "?"  # 2 calls in 1 run, with to' in listed
    tools = tmp_path / "tools.toml"
    tools.write_text(listed)
    assert main(["import", str(folder), "--out", str(out), "--tools", str(tools)]) == 2
    said = capfd.readouterr().err
    assert f"the tools file {tools} cannot be used" in said and "Replace the question mark" in said

    tools.write_text(TOOLS, encoding="utf-16")
    assert main(["import", str(folder), "--out", str(out), "--tools", str(tools)]) == 0
    assert 'openhands: read_mail = "read"' in capfd.readouterr().out
    events = hb.Study(out).bundle.read_observations()
    kinds = [e["event_kind"] for e in events if e["trial_id"] == "t1/openhands/alpha"]
    assert kinds == ["read", "other", "other"]
    trace = json.dumps(mail_trace("read_mail"))
    with pytest.raises(ValueError, match="does not know what some tools"):
        read_trace(trace)
    actions = read_trace(trace, tools=tools)
    assert actions is not None and actions.shared == [(1, "read")]


def test_an_import_needs_a_place_or_only_lists_the_tools(
    folder: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    assert main(["import", str(folder)]) == 2
    assert "not provided: --out <STUDY>" in capfd.readouterr().err
    assert list_tools(folder).startswith("[mini]\nbash = ")


def test_repeats_do_not_count_as_more_tasks(tmp_path: Path) -> None:
    """Three copies of each run say no more than one, even if one agent has a fourth."""

    def check(copies: dict[str, int]) -> dict[str, Any]:
        random = Random(1)
        name = f"copies{copies['alpha']}"
        for task, harness in itertools.product(range(50), ("h1", "h2")):
            for agent, share in (("alpha", 0.8), ("beta", 0.3)):
                commands = ["cat a" if random.random() < share else "pytest" for _ in range(6)]
                for run in range(copies[agent]):
                    path = f"{name}/{harness}/{agent}/{run}/t{task}.json"
                    write(tmp_path, path, mini_trace(*commands))
        out = tmp_path / f"{name}.hb"
        layout = "{harness}/{agent}/{run}/{task}.json"
        import_traces(tmp_path / name, out, layout=layout, cutoffs=[3, 6])
        rows = hb.Study(out).bundle.read_assignments()
        assert len({row["block_id"] for row in rows}) == 50 * max(copies.values())
        assert {row["terminal_status"] for row in rows} == {"completed"}
        [comparison] = hb.Study(out).check()["comparisons"]
        return dict(comparison)

    once, often = check({"alpha": 1, "beta": 1}), check({"alpha": 4, "beta": 3})
    assert once["verdict"] == often["verdict"] == "holds"
    assert once["tasks"] == often["tasks"]

    def width(comparison: dict[str, Any]) -> float:
        rates = comparison["steps"][-1]["within"]
        return float(sum(rate["high"] - rate["low"] for rate in rates))

    assert width(often) > 0.9 * width(once)


def test_outsiders_are_kept_apart(folder: Path, tmp_path: Path) -> None:
    for path in (folder / "openhands/alpha").iterdir():
        write(folder, f"openhands/gamma/{path.name}", path.read_text())
    import_traces(folder, tmp_path / "s.hb", outsiders=iter(["gamma"]))
    bundle = hb.Study(tmp_path / "s.hb").bundle
    assert bundle.read_study_config()["outside_candidate_test"] is True
    roles = {a["trial_id"].split("/")[2]: a["planned_role"] for a in bundle.read_assignments()}
    assert roles == {"alpha": "known", "beta": "known", "gamma": "outsider"}


def test_import_from_the_command_line(
    folder: Path, tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    out = str(tmp_path / "s.hb")
    assert main(["import", str(folder), "--out", out]) == 0
    shown = capfd.readouterr().out
    assert "Imported 3 tasks" in shown and "Missing" in shown
    assert main(["import", str(folder), "--out", out]) == 2
    assert "already holds a study" in capfd.readouterr().err
    assert main(["plan", out, "--json"]) == 3  # one run is missing
    assert json.loads(capfd.readouterr().out)["warnings"]
    assert main(["audit", out, "--json"]) == 0


@pytest.mark.skipif(sys.platform == "win32", reason="Windows does not say how much was used")
def test_the_arguments_of_a_step_are_not_kept(tmp_path: Path) -> None:
    arguments = {"command": "ls", "small": [{"": 1}] * 14_000}
    run = {"harness": "openhands", "task": "t", "tool": "execute_bash", "arguments": arguments}
    lines = [json.dumps({"agent": agent, **run}) for agent in ("alpha", "beta")]
    write(tmp_path, "traces/runs.jsonl", "\n".join(lines * 60))
    code = """if True:
        import resource, sys
        from pathlib import Path
        from halbrand.adapters import import_traces
        import_traces(sys.argv[1], sys.argv[2])
        if sys.platform == "linux":
            # Here ru_maxrss also covers the program that started this one.
            lines = Path("/proc/self/status").read_text().splitlines()
            print(next(line.split()[1] for line in lines if line.startswith("VmHWM:")))
        else:
            print(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss)
    """
    command = [sys.executable, "-c", code, str(tmp_path / "traces"), str(tmp_path / "s.hb")]
    used = int(subprocess.run(command, check=True, capture_output=True, text=True).stdout)
    megabytes = used >> (20 if sys.platform == "darwin" else 10)
    # The values of all lines together need about 2,000 MB.
    assert megabytes < 500


def test_logs_of_inspect_can_stay_packed(tmp_path: Path) -> None:
    typed = {"id": "1", "function": "bash", "arguments": {"cmd": f"pytest  # {SECRET * 50}"}}
    samples = [
        {"id": task, "epoch": 1, "messages": [{"role": "assistant", "tool_calls": [typed]}] * 20}
        for task in ("t1", "t2")
    ]
    for model in ("a", "b"):
        about = {"eval": {"task": "shop", "model": model, "solver": "react"}, "status": "success"}
        parts = {f"samples/{s['id']}_epoch_1.json": json.dumps(s, indent=2) for s in samples}
        path = tmp_path / f"logs/{model}.eval"
        path.parent.mkdir(exist_ok=True)
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as log:
            for name, text in (parts | {"header.json": json.dumps(about)}).items():
                log.writestr(name, text)
    report = import_traces(tmp_path / "logs", tmp_path / "s.hb", layout="*.eval")
    assert [(r["harness"], r["agent"], r["traces"]) for r in report["runs"]] == [
        ("react", "a", 2),
        ("react", "b", 2),
    ]
    assert report["unreadable"] == []
    kinds = [o["event_kind"] for o in hb.Study(tmp_path / "s.hb").bundle.read_observations()]
    assert kinds == ["test"] * 80
