"""The pages about recognising agents say what the code does.

`crates/halbrand/tests/pages.rs` runs the commands on these pages. This file checks the rest: the
tables that repeat something from the code, the Python examples, and what the text says about the
nine agents.
"""

from __future__ import annotations

import re
import subprocess
import sys
import tomllib
from collections import Counter, defaultdict
from pathlib import Path
from typing import Any, get_args, get_type_hints

import pytest

import halbrand as hb
from halbrand import reports
from halbrand.hollin import RobustContinuityComparator
from halbrand.niniel import write_harness_traces
from study_factory import make_study, trial

ROOT = Path(__file__).parent.parent


def page(name: str) -> str:
    return (ROOT / "docs" / f"{name}.md").read_text(encoding="utf-8")


def table(name: str, first_header: str) -> list[list[str]]:
    """The rows of the table whose first column has this header."""
    lines = page(name).splitlines()
    start = next(i for i, line in enumerate(lines) if line.startswith(f"| {first_header} |"))
    rows = []
    for line in lines[start + 2 :]:
        if not line.startswith("|"):
            break
        rows.append([cell.strip() for cell in line.strip("|").split("|")])
    return rows


def names(name: str, first_header: str, column: int = 0) -> list[str]:
    return [row[column].strip("`") for row in table(name, first_header)]


def python_block(name: str) -> str:
    (block,) = re.findall(r"^```python\n(.*?)^```$", page(name), re.M | re.S)
    return str(block)


def test_the_tables_name_every_value() -> None:
    audit = get_type_hints(reports.AuditRecommendation)["status"]
    view = get_type_hints(reports.AuditAnswer)["status"]
    for shown, values in (
        (names("concepts", "`state`"), reports.AssessmentState),
        (names("concepts", "`claim`"), reports.ClaimLevel),
        (names("plan", "Answer", 1), reports.CoverageStatus),
        (names("protocols", "Model"), reports.EstimatorName),
        (names("protocols", "Status"), reports.GateStatus),
        (names("protocols", "Reason"), reports.SelectedBecause),
        (names("feasibility", "Status"), audit),
    ):
        assert sorted(shown) == sorted(get_args(values))
    # What only a single view can say is in the text below the table.
    for status in set(get_args(view)) - set(get_args(audit)):
        assert f"`{status}`" in page("feasibility")


def test_the_options_of_the_audit_have_the_defaults_in_the_table(tmp_path: Path) -> None:
    study = hb.Study.synthetic(tmp_path / "s.hb", preset="companion")
    asked = study.audit()["recommendation"]
    shown = {name: int(default) for name, _, default in table("feasibility", "Option")}
    assert shown == {
        "`--target`": asked["target"],
        "`--budget`": asked["budget"],
        "`--max-known-errors`": asked["max_known_errors"],
    }


@pytest.mark.parametrize("tasks", [1, 2, 3, 4, 5, 6, 30])
def test_the_parts_of_a_study_have_the_sizes_on_the_page(tmp_path: Path, tasks: int) -> None:
    rows = [trial(f"t{t:02}", agent, "X", ["read"]) for t in range(tasks) for agent in "AB"]
    extra = "outside_candidate_test = false"
    study = make_study(tmp_path / "s.hb", rows, write_splits=False, extra=extra)
    study.plan()
    parts = Counter({(row["group_id"], row["role"]) for row in study.bundle.read_splits()})
    found = Counter(role for _, role in parts)
    shown = {
        int(row[0]): [int(cell) for cell in row[1:]] for row in table("plan", "Independent tasks")
    }
    text = page("plan")
    sizes = re.search(
        r"Out of 30 tasks, (\d+) are used to learn from, (\d+) to choose a model, (\d+) to "
        r"calibrate it and (\d+) to test it",
        text,
    )
    assert sizes
    shown[30] = [int(size) for size in sizes.groups()]
    assert [found[role] for role in ("fit", "selection", "calibration", "test")] == shown[tasks]


@pytest.mark.parametrize("name", ["feasibility", "continuity"])
def test_the_python_example_runs(name: str, tmp_path: Path) -> None:
    done = subprocess.run(
        [sys.executable, "-c", python_block(name)],
        cwd=tmp_path,
        capture_output=True,
        text=True,
        check=True,
    )
    assert done.stderr == ""
    if name == "feasibility":
        assert f"# {done.stdout.strip()}\n" in python_block(name)


def test_the_example_with_a_new_device_prints_what_the_page_shows() -> None:
    done = subprocess.run(
        [sys.executable, ROOT / "examples/continuity_device_shift.py"],
        capture_output=True,
        text=True,
        check=True,
    )
    (shown,) = re.findall(r"^```text\n(.*?)^```$", page("continuity"), re.M | re.S)
    assert shown in done.stdout


def test_the_table_of_east_and_west_is_what_the_example_prints() -> None:
    done = subprocess.run(
        [sys.executable, ROOT / "examples/east_west_feasibility.py"],
        capture_output=True,
        text=True,
        check=True,
    )
    shown = [
        [*re.findall(r"`(\w+)` at (\d+)", first)[0], *cells]
        for first, *cells in table("feasibility", "What the rule sees")
    ]
    printed = [
        [view, cutoff, *re.findall(r"\[(.*?)\]", rest)]
        for view, cutoff, rest in re.findall(r"^  (\w+) +at (\d+) ms +(.*)$", done.stdout, re.M)
    ]
    assert sorted(shown) == sorted(printed)


def test_the_reasons_for_no_distance_are_the_ones_in_the_table() -> None:
    names_and_units: dict[str, Any] = {"feature_names": ["a", "b"], "units": ["count", "count"]}
    rows = [[float(i), float(i * i)] for i in range(40)]
    valid = [[True, True]] * 40
    comparator = RobustContinuityComparator(
        min_feature_overlap=2, allowed_input_modes=("mouse_keyboard", "touch")
    ).fit_population(rows, valid, **names_and_units, people=range(40))
    profile = comparator.enroll("p", rows[:5], valid[:5], **names_and_units)
    other: list[dict[str, Any]] = [
        {"feature_names": ["b", "a"]},
        {"units": ["count", "ratio"]},
        {"probe_input_mode": "touch"},
        {"probe_input_mode": "programmatic"},
        {"probe_samples": rows[:1], "probe_mask": valid[:1]},
        {"probe_mask": [[True, False]] * 5},
    ]
    usual = {"probe_samples": rows[:5], "probe_mask": valid[:5], **names_and_units}
    results = [
        comparator.compare(profile, is_genuine=True, **{**usual, **change}) for change in other
    ]
    shown = [(row[0].strip("`"), row[1].strip("`")) for row in table("continuity", "`state`")]
    for result, (state, reason) in zip(results, shown, strict=True):
        assert result.state == state
        assert re.fullmatch(re.escape(reason).replace(r"\.\.\.", ".+"), result.reason)


@pytest.fixture(scope="module")
def nine(tmp_path_factory: pytest.TempPathFactory) -> hb.Study:
    study = hb.Study.synthetic(tmp_path_factory.mktemp("nine") / "nine.hb", preset="nine_agents")
    study.train()
    study.evaluate()
    return study


def actions_of(study: hb.Study) -> dict[str, tuple[str, ...]]:
    actions: dict[str, list[tuple[int, str]]] = defaultdict(list)
    for row in study.bundle.read_observations():
        if row["event_kind"] != "point":
            actions[row["trial_id"]].append((row["seq"], row["event_kind"]))
    return {t: tuple(kind for _, kind in sorted(found)) for t, found in actions.items()}


def test_the_nine_agents_do_what_the_table_says(nine: hb.Study) -> None:
    shown = {row[0].strip("`"): tuple(row[1:]) for row in table("recognise", "Agent")}
    runs: dict[str, Counter[tuple[str, ...]]] = defaultdict(Counter)
    for trial_id, actions in actions_of(nine).items():
        runs[trial_id.split("/")[1]][actions] += 1
    assert set(shown) == set(nine.bundle.read_study_config()["candidates"])
    for agent, usual in shown.items():
        first, second, third = usual
        assert runs[agent].most_common(1)[0][0] == usual
        assert set(runs[agent]) <= {usual, (second, first, third)}
    settings = re.search(r"^```toml\n(.*?)^```$", page("recognise"), re.M | re.S)
    assert settings
    assert tomllib.loads(settings[1]).items() <= nine.bundle.read_study_config().items()


def test_the_text_about_each_agent_is_true(nine: hb.Study) -> None:
    text = page("recognise")
    actions = actions_of(nine)
    evaluation = nine.report()["evaluation"]
    assert evaluation
    known = evaluation["models"]["logistic"]["known_predictions"]
    by_agent: dict[str, Counter[str | None]] = defaultdict(Counter)
    for prediction in known:
        by_agent[prediction["true_label"]][prediction["pred_label"]] += 1
    assert by_agent["agent-03"] == {None: 18}
    assert "**`agent-03`**: silent in all 18 runs" in text
    assert by_agent["agent-01"] == {None: 15, "agent-01": 3}
    assert "**`agent-01`**: right in only 3 of 18 runs" in text
    assert by_agent["agent-08"] == {"agent-08": 15, "agent-07": 3}
    assert "**`agent-08`**: wrong in 3 of 18 runs" in text
    usual = {row[0].strip("`"): tuple(row[1:]) for row in table("recognise", "Agent")}
    for prediction in known:
        agent, given = prediction["true_label"], prediction["pred_label"]
        swapped = actions[prediction["trial_id"]] != usual[agent]
        if agent == "agent-01":
            assert swapped == (given is not None)
        if given not in (None, agent):
            assert (agent, given, swapped) == ("agent-08", "agent-07", True)


def test_training_is_refused_with_the_words_on_the_page(tmp_path: Path) -> None:
    write_harness_traces(tmp_path / "all")
    for harness, agent in (("terminal", "careful"), ("editor", "quick")):
        (tmp_path / "apart" / harness).mkdir(parents=True)
        source = tmp_path / "all" / harness / agent
        source.rename(tmp_path / "apart" / harness / agent)
    study = hb.Study.from_traces(tmp_path / "apart", tmp_path / "s.hb")
    with pytest.raises(hb.HalbrandError) as refused:
        study.train()
    (shown,) = re.findall(r"^> (refusing to train: .*)$", page("recognise"), re.M)
    assert str(refused.value).split(". Collect")[0] == shown.split(". Collect")[0]
