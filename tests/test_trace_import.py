"""Step cutoffs, and importers that keep only what an agent did and in which order."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand.adapters import mini_swe_agent, openhands, shell_action, to_observations
from halbrand.storage import RunBundle
from study_factory import event, study_toml


def step_toml(views: tuple[str, ...] = ("order_v1",), cutoffs: tuple[int, ...] = (2, 3)) -> str:
    return study_toml(views=views, cutoffs=cutoffs).replace("cutoffs_ms", "cutoffs_steps")


def test_a_study_uses_one_kind_of_cutoff() -> None:
    assert hb.parse_study_toml(step_toml())["cutoffs_steps"] == [2, 3]
    both = step_toml().replace("primary", "cutoffs_ms = [800]\nprimary")
    neither = step_toml().replace("cutoffs_steps = [2, 3]\n", "")
    for text in (both, neither):
        with pytest.raises(ValueError, match="either cutoffs_ms or cutoffs_steps"):
            hb.parse_study_toml(text)
    with pytest.raises(ValueError, match="cutoffs_steps"):
        hb.parse_study_toml(step_toml(cutoffs=(2, 2)))


def test_steps_and_clock_times_never_mix(tmp_path: Path) -> None:
    steps = RunBundle.init(tmp_path / "steps.hb", step_toml())
    timed = RunBundle.init(tmp_path / "timed.hb", study_toml())
    with pytest.raises(ValueError, match="step_order"):
        steps.write_observations([event("t", 0, "read", 100)])
    with pytest.raises(ValueError, match="step_order"):
        timed.write_observations([event("t", 0, "read", 100, clock_domain="step_order")])


@pytest.mark.parametrize("stored", ["steps", "times"])
def test_stored_events_must_match_a_changed_cutoff_unit(tmp_path: Path, stored: str) -> None:
    """Otherwise step 800 would quietly be read as 800 milliseconds, or the reverse."""
    in_steps = study_toml().replace("cutoffs_ms", "cutoffs_steps")
    before, after = (in_steps, study_toml()) if stored == "steps" else (study_toml(), in_steps)
    bundle = RunBundle.init(tmp_path / "s.hb", before)
    clock = {"clock_domain": "step_order"} if stored == "steps" else {}
    bundle.write_observations([event("t", 0, "read", 100, **clock)])
    bundle.study_toml_path.write_text(after)
    study = hb.Study(bundle.root)
    with pytest.raises(ValueError, match="step_order"):
        study.plan()
    with pytest.raises(ValueError, match="study.toml has changed"):
        study.audit()


@pytest.mark.parametrize("view", ["timing_v1", "typing_v1", "scroll_v1"])
def test_timing_views_need_real_times(tmp_path: Path, view: str) -> None:
    with pytest.raises(ValueError, match=f"{view} measures time"):
        RunBundle.init(tmp_path / "s.hb", step_toml(views=(view,)))


def test_a_step_cutoff_hides_later_steps(tmp_path: Path) -> None:
    """A and B differ only in their third step."""
    bundle = RunBundle.init(tmp_path / "s.hb", step_toml())
    paths = {"A": ["read", "edit", "test"], "B": ["read", "edit", "run"], "C": ["run"] * 3}
    rows = [(f"b{i}", agent) for i in range(3) for agent in paths]
    ids = {(b, a): f"{b}/{a}" for b, a in rows}
    bundle.write_assignments(
        [
            {
                "trial_id": ids[b, a],
                "block_id": b,
                "planned_role": "outsider" if a == "C" else "known",
            }
            for b, a in rows
        ]
    )
    bundle.write_observations(
        [
            o
            for (b, a), tid in ids.items()
            for o in to_observations(tid, [(n, kind) for n, kind in enumerate(paths[a], 1)])
        ]
    )
    bundle.write_context(
        [{"trial_id": t, "task_lineage": b, "runner": "X"} for (b, _), t in ids.items()]
    )
    bundle.write_labels(
        [{"trial_id": t, "target": a, "source": "verified_lab"} for (_, a), t in ids.items()]
    )
    bundle.write_splits(
        [
            {
                "trial_id": t,
                "group_id": f"{b}/{a == 'C'}",
                "role": "outsider_dev" if a == "C" else "fit",
            }
            for (b, a), t in ids.items()
        ]
    )
    audit = hb.Study(bundle.root).audit()
    assert audit["cutoff_unit"] == "steps"
    curves = {
        name: [p["minimum"] for p in view["frontier"]["curve"]]
        for name, view in audit["views"].items()
    }
    assert curves == {"order_v1@2": [0, None, None, None], "order_v1@3": [0, 0, 0, 0]}


@pytest.mark.parametrize(
    ("command", "action"),
    [
        ("grep -rn 'def f' src | head -20", "search"),
        ("cd /repo && find . -name '*.py' | xargs grep -l 'x; rm y'", "search"),
        ("cat a.py", "read"),
        ("nl -ba a.py | sed -n '1,80p'", "read"),
        ("ls -la && git diff", "read"),
        ("git grep -n foo", "search"),
        ("git stash", "edit"),
        ("sed -i 's/a/b/' a.py", "edit"),
        ("sed -i.bak -e 's/a/b/' a.py", "edit"),
        ("sed -n '1,5p' a.py", "read"),
        ("cat > a.py <<'EOF'\nimport pytest\ngrep it's\nEOF", "edit"),
        ("cat <<'EOF' > a.py\nx\nEOF\npython a.py", "edit"),
        ("echo hi > note.txt", "edit"),
        ("applypatch <<'PATCH'\n*** Begin\nPATCH", "edit"),
        ("rm -f a.py", "edit"),
        ("python reproduce.py 2>/dev/null | grep Error", "run"),
        ("python - <<'PY'\nprint('pytest')\nPY", "run"),
        ("pip show numpy", "run"),
        ("./manage.py check", "run"),
        ("python -m pytest -q tests/test_a.py", "test"),
        ("cd /repo && PYTHONPATH=. timeout 60 python tests/runtests.py admin", "test"),
        ("bin/test sympy/core", "test"),
        ("python manage.py test app", "test"),
        ("# look first\npytest -k x", "test"),
        ("for f in a b; do cat $f; done", "read"),
        ("C-c", "other"),
        ("", "other"),
        ("cd /repo", "other"),
        ("python -c \"unbalanced", "run"),
        ("cat a.py  # then we could run; pytest", "read"),
        ("cat a.py # it's fine; rm b.py", "read"),
        ("ls;# rm b.py", "read"),
        ("grep '# TODO; rm x' a.py && cat b.py", "search"),
        ("echo a\\ #b; pytest", "test"),
        ("cat a#b.py; pytest", "test"),
        ('python -c "\n# comment\nimport pytest" && rm a.py', "edit"),
    ],
)
def test_shell_commands_map_to_shared_actions(command: str, action: str) -> None:
    assert shell_action(command) == action


def call(name: str, **arguments: Any) -> dict[str, Any]:
    return {
        "role": "assistant",
        "content": [{"type": "text", "text": "private reasoning"}],
        "tool_calls": [{"function": {"name": name, "arguments": json.dumps(arguments)}}],
    }


def bash(command: str) -> dict[str, Any]:
    return {"role": "assistant", "content": f"THOUGHT: private\n\n```bash\n{command}\n```"}


def test_openhands_traces() -> None:
    trace = [
        {"role": "system", "content": "s"},
        call("think", thought="private"),
        call("str_replace_editor", command="view", path="/secret"),
        {"role": "tool", "content": "private output"},
        call("execute_bash", command="grep secret -r ."),
        call("str_replace_editor", command="str_replace", path="/secret"),
        call("execute_bash", command="C-c", is_input="true"),
        call("finish", message="done"),
    ]
    actions = openhands(trace)
    assert actions.tools == [
        (1, "think"),
        (2, "str_replace_editor"),
        (3, "execute_bash"),
        (4, "str_replace_editor"),
        (5, "execute_bash"),
    ]
    assert actions.shared == [(2, "read"), (3, "search"), (4, "edit"), (5, "other")]
    stored = to_observations("t", actions.shared)
    assert [(o["seq"], o["available_ms"]) for o in stored] == [(0, 2), (1, 3), (2, 4), (3, 5)]
    assert "secret" not in json.dumps(stored) and "private" not in json.dumps(stored)


def test_openhands_event_logs_match_message_lists() -> None:
    """One reply made two calls here. Each has an action event, then its result."""
    calls = [
        {**call(name, **arguments)["tool_calls"][0], "id": name}
        for name, arguments in (
            ("str_replace_editor", {"command": "view", "path": "/secret"}),
            ("execute_bash", {"command": "pytest", "is_input": "false"}),
        )
    ]
    reply = {"choices": [{"message": {"tool_calls": calls}}]}
    log: list[dict[str, Any]] = [
        {"source": "agent", "action": "system"},
        {"source": "user", "action": "message"},
    ]
    for c in calls:
        made = {"tool_call_id": c["id"], "model_response": reply}
        log += [
            {"source": "agent", "action": "x", "tool_call_metadata": made},
            {"source": "agent", "observation": "x", "tool_call_metadata": made},
        ]
    from_log = openhands(log)
    assert from_log == openhands([{"role": "assistant", "tool_calls": calls}])
    assert from_log.shared == [(1, "read"), (2, "test")]


def test_openhands_traces_without_commands_are_refused() -> None:
    """Some published runs replaced every action with this placeholder."""
    trace = [
        {"role": "assistant", "content": "Action: unknown"},
        {"role": "assistant", "content": "[terminal] [{'text': 'output'}]"},
    ]
    with pytest.raises(ValueError, match="does not say what the agent did"):
        openhands(trace)


def test_mini_swe_agent_traces() -> None:
    trace = {
        "info": {"exit_status": "Submitted"},
        "messages": [
            {"role": "system", "content": "s"},
            bash("ls"),
            {"role": "assistant", "content": "no command at all"},
            {"role": "assistant", "content": bash("ls")["content"] + bash("cat a")["content"]},
            {"role": "assistant", "content": [{"type": "text", "text": bash("pytest")["content"]}]},
            bash("echo COMPLETE_TASK_AND_SUBMIT_FINAL_OUTPUT && git add -A"),
        ],
    }
    actions = mini_swe_agent(trace)
    assert actions.tools == [(1, "bash"), (2, "bash")]
    assert actions.shared == [(1, "read"), (2, "test")]


def test_labels_nobody_verified_need_an_opt_in_and_a_warning(tmp_path: Path) -> None:
    """Published traces say which model ran, but nobody here checked it."""
    study = hb.Study.synthetic(tmp_path / "s.hb", preset="nine_agents")
    assert not any("not verified" in w for w in study.plan()["warnings"])
    published = [{**r, "source": "self_declared"} for r in study.bundle.read_labels()]
    with pytest.raises(ValueError, match="SelfDeclared"):
        study.bundle.write_labels(published)
    with pytest.raises(ValueError, match="SelfDeclared"):
        study.bundle.write_labels(published, allow_inferred=True)
    study.bundle.write_labels(published, allow_self_declared=True)
    warnings = study.plan()["warnings"]
    assert f"{len(published)} labels are self_declared, not verified" in " ".join(warnings)


def test_other_files_are_not_mistaken_for_traces() -> None:
    with pytest.raises(ValueError, match="not a mini-swe-agent trace"):
        mini_swe_agent({"astropy__astropy-1": {"model_patch": "x"}})
    with pytest.raises(ValueError, match="not an OpenHands trace"):
        openhands({"messages": []})
