"""What other programs can rely on: the public names, their types, and the classes of errors."""

from __future__ import annotations

import doctest
import importlib
import inspect
import json
import pkgutil
import re
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Callable, Iterator
from functools import partial
from pathlib import Path
from typing import Any, Literal, get_args, get_origin, get_type_hints, is_typeddict

import pytest

import halbrand as hb
from halbrand import _bridge, _core, cli, reports
from halbrand._bridge import replay_bounded_queue, verify_bundle_compatibility
from halbrand.continuity import evaluate_continuity_cohort, select_continuity_threshold
from study_factory import event, make_study, trial

ROOT = Path(__file__).parent.parent

PUBLIC = {
    "__version__",
    "Study",
    "RunBundle",
    "import_traces",
    "list_tools",
    "compare_runs",
    "report_text",
    "HalbrandError",
    "InternalError",
    "NotReadyError",
    "StudyNotFoundError",
    "TracesError",
    "UnknownToolsError",
    "UnreadableStudyError",
    "WithdrawnError",
    "WrongTypeError",
    "analyze_coverage",
    "assign_grouped_splits",
    "brier_calibration",
    "clopper_pearson_ci",
    "compute_frontier",
    "descriptor_for_view",
    "empirical_ceiling",
    "extract_features",
    "grouped_bootstrap_ci",
    "grouped_interval",
    "parse_study_toml",
    "profile_threshold_gap",
    "replay_and_extract_batch",
    "to_server_clock",
    "validate_assignments",
    "validate_labels",
    "verify_disjoint_splits",
    "zero_budget_intersection",
    "zero_error_upper_bound",
}
LISTED = {
    "halbrand": PUBLIC,
    "halbrand.adapters": {
        "Actions",
        "SHARED_ACTIONS",
        "import_traces",
        "list_tools",
        "read_trace",
        "shell_action",
        "to_observations",
    },
    "halbrand.continuity": {
        "ContinuityComparison",
        "EnrolledReference",
        "RobustContinuityComparator",
        "evaluate_continuity_cohort",
        "select_continuity_threshold",
    },
    "halbrand.demo": {
        "DEFAULT_SEED",
        "companion_agent_cohort",
        "companion_continuity_cohort",
        "east_west_panel",
        "experiment_preset",
        "grey_havens_archive",
        "harness_study",
        "nine_agent_benchmark",
        "write_harness_traces",
    },
    "halbrand.models": {
        "ESTIMATORS",
        "EstimatorName",
        "compute_agent_scorecard",
        "estimators_for_input",
        "score_model",
    },
    "halbrand.plugins": {
        "ContrastiveMetricPlugin",
        "EstimatorPlugin",
        "GradientBoostedPlugin",
        "MlpPlugin",
        "OodMethod",
        "PluginGate",
        "calibrate_plugin_gate",
        "evaluate_study_plugin",
        "load_plugin",
        "train_study_plugin",
    },
    "halbrand.storage": {"RunBundle"},
}


def test_no_public_name_appears_or_goes_away_by_accident() -> None:
    found = [module.name for module in pkgutil.walk_packages(hb.__path__, "halbrand.")]
    public = [name for name in found if "._" not in name]
    modules = [hb, *map(importlib.import_module, public)]
    listed = {module.__name__: module.__all__ for module in modules if hasattr(module, "__all__")}
    assert {name: sorted(names) for name, names in listed.items()} == {
        name: sorted(names) for name, names in LISTED.items()
    }
    assert all(hasattr(sys.modules[name], one) for name, names in LISTED.items() for one in names)


def test_users_do_not_meet_the_names_of_the_crates() -> None:
    """Only the page for those who want to change Halbrand explains them."""
    kinds = ["docs/*.md", "examples/*", "studies/**/*.py", "studies/**/*.md"]
    kinds += ["python/**/*.py", "python/**/*.pyi"]
    pages = [
        ROOT / "README.md",
        ROOT / "KNOWN_ISSUES.md",
        ROOT / "packages/halbrand-browser/README.md",
    ]
    pages += [page for kind in kinds for page in ROOT.glob(kind) if page.is_file()]
    inner = re.compile(r"\b(anor|estel|gil|hollin|ithil|niniel|silvertine|westfold)\b")
    found = {page.name for page in pages if inner.search(page.read_text("utf-8"))}
    assert found == {"how-it-is-built.md"}


def test_the_page_lists_the_single_calculations() -> None:
    page = (ROOT / "docs/python.md").read_text("utf-8")
    table = page.split("\n## Single calculations\n")[1].split("\n## ")[0]
    listed = re.findall(r"^\| `(\w+)` \|", table, re.M)
    calculations = [name for name in PUBLIC if inspect.getmodule(getattr(hb, name)) is _bridge]
    assert sorted(listed) == sorted(calculations)


def trace(*replies: str) -> str:
    messages = [{"role": "assistant", "content": reply} for reply in replies]
    info = {"exit_status": "LimitsExceeded"}
    form = "mini-swe-agent-1"
    return json.dumps({"messages": messages, "info": info, "trajectory_format": form})


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


@pytest.fixture
def traces(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """Two agents that behave differently in the first harness only."""
    commands = {
        "harness-1/agent-a": "grep -r main .",
        "harness-1/agent-b": "pytest",
        "harness-2/agent-a": "cat main.py",
        "harness-2/agent-b": "cat main.py",
    }
    for runs, command in commands.items():
        for task in range(40):
            reply = f"{runs} on task {task}.\n```bash\n{command}\n```"
            write(tmp_path / f"traces/{runs}/{task}.json", trace(reply))
    call = {"function": {"name": "ask_the_boss", "arguments": '{"question": "why?"}'}}
    unknown = json.dumps([{"role": "assistant", "content": "", "tool_calls": [call]}])
    for agent in ("agent-a", "agent-b"):
        write(tmp_path / f"traces-with-an-own-tool/harness-1/{agent}/1.json", unknown)
    monkeypatch.chdir(tmp_path)
    return tmp_path / "traces"


@pytest.mark.usefixtures("traces")
@pytest.mark.parametrize("name", ["halbrand", *sorted(PUBLIC - {"__version__"})])
def test_every_public_name_has_an_example_that_works(name: str) -> None:
    thing = hb if name == "halbrand" else getattr(hb, name)
    [test] = doctest.DocTestFinder(recurse=False).find(thing, name)
    # Nobody can cause a bug on purpose.
    assert test.examples or name == "InternalError"
    said: list[str] = []
    result = doctest.DocTestRunner().run(test, out=said.append)
    assert result.failed == 0, "".join(said)


# The types that `flaws` has compared something with.
COMPARED: set[str] = set()


def flaws(value: Any, wanted: Any, place: str) -> Iterator[str]:
    """Every place where a value is not of the type that the package promises."""
    origin, arguments = get_origin(wanted), get_args(wanted)
    if wanted is Any:
        return
    if is_typeddict(wanted):
        fields = get_type_hints(wanted)
        if not isinstance(value, dict):
            yield f"{place} is not a dict"
            return
        COMPARED.add(wanted.__name__)
        yield from (f"{place}.{key} has no type" for key in value.keys() - fields.keys())
        yield from (f"{place}.{key} is missing" for key in wanted.__required_keys__ - value.keys())
        for key in value.keys() & fields.keys():
            yield from flaws(value[key], fields[key], f"{place}.{key}")
    elif origin is Literal:
        if value not in arguments:
            yield f"{place} is {value!r}"
    elif origin is dict:
        if not isinstance(value, dict):
            yield f"{place} is not a dict"
            return
        for key, inner in value.items():
            yield from flaws(key, arguments[0], f"a key of {place}")
            yield from flaws(inner, arguments[1], f"{place}[{key}]")
    elif origin is list:
        if not isinstance(value, list):
            yield f"{place} is not a list"
            return
        for index, inner in enumerate(value):
            yield from flaws(inner, arguments[0], f"{place}[{index}]")
    elif arguments:  # One of several types.
        if all(any(flaws(value, one, place)) for one in arguments):
            yield f"{place} is {value!r} and not {wanted}"
    elif type(value) is not wanted and not (wanted is float and type(value) is int):
        yield f"{place} is {value!r} and not {wanted.__name__}"


def test_the_search_for_flaws_finds_them() -> None:
    good = {"at_least": 1, "at_most": 2}
    assert not list(flaws(good, reports.BlocksInReach, "x"))
    for bad in ({"at_least": 1}, {**good, "more": 1}, {**good, "at_most": "2"}, [], None):
        assert list(flaws(bad, reports.BlocksInReach, "x"))
    assert list(flaws("perhaps", reports.Answer, "x"))
    assert list(flaws({"a": [1, "2"]}, dict[str, list[int]], "x"))
    assert list(flaws("2", int | None, "x")) and not list(flaws(None, int | None, "x"))


def study_with_a_factor(root: Path) -> hb.Study:
    """Machines did two of the training tasks each, or one later task. One agent missed a task."""
    trials = [
        trial(f"t{task}", agent, runner, kinds, split=part, context={"machine": f"m{machine}"})
        for task, part in enumerate(["fit"] * 6 + ["calibration"] * 3 + ["test"] * 21)
        for machine in [task // 2 if part == "fit" else task]
        for agent, kinds in (("A", ["read", "read"]), ("B", ["open", "wait"]))
        for runner in ("x", "y")
        if (task, agent, runner) != (0, "B", "y")
    ]
    return make_study(root, trials, extra='vary = ["runner", "machine"]')


def confounded_study(root: Path) -> hb.Study:
    """Each agent has a harness of its own."""
    trials = [
        trial(f"t{task}", agent, runner, [kind], split=part)
        for task, part in enumerate(["fit"] * 4 + ["calibration"] * 4 + ["test"] * 4)
        for agent, runner, kind in (("A", "x", "read"), ("B", "y", "open"))
    ]
    return make_study(root, trials)


def updated_study(root: Path) -> hb.Study:
    """The harnesses were updated after 10 tasks and again before the last one."""
    trials = [
        trial(f"t{task}", agent, runner, [kind], context={"harness_version": f"v{task // 10}"})
        for task in range(21)
        for agent, kind in (("A", "read"), ("B", "open"))
        for runner in ("x", "y")
    ]
    return make_study(root, trials)


def long_study(root: Path) -> hb.Study:
    """All runs go on after the only cutoff, and those of the first task failed."""
    trials = [
        trial(f"t{task}", agent, runner, [kind] * 20, status="completed" if task else "failed")
        for task in range(12)
        for agent, kind in (("A", "read"), ("B", "open"))
        for runner in ("x", "y")
    ]
    return make_study(root, trials)


def barely_scored_study(root: Path) -> hb.Study:
    """Only one task has scores."""
    study = updated_study(root)
    runs = [row["trial_id"] for row in study.bundle.read_assignments()]
    study.bundle.write_outcomes([{"trial_id": run, "score": 1} for run in runs[:4]])
    return study


def reports_of_steps(folder: Path, traces: Path) -> Iterator[tuple[Any, Any]]:
    """The type and the content of what the steps say about a few different studies."""
    write(traces / "harness-1/agent-a/40.json", "{")
    yield reports.ImportReport, hb.import_traces(traces, folder / "imported.hb")
    spans = (ROOT / "crates/halbrand-traces/tests/fixtures/otel_claude_code.jsonl").read_text()
    for agent in ("a", "b"):
        write(folder / f"spans/claude-code/{agent}/t.json", spans)
    yield reports.ImportReport, hb.import_traces(folder / "spans", folder / "spans.hb")
    imported = hb.Study(folder / "imported.hb")
    runs = [row["trial_id"] for row in imported.bundle.read_assignments()]
    scores = [1000, *(len(run) % 3 for run in runs[1:])]
    outcomes = [{"trial_id": run, "score": s} for run, s in zip(runs, scores, strict=True)]
    imported.bundle.write_outcomes(outcomes)
    tested = hb.Study.synthetic(folder / "tested.hb")
    tested.train()
    tested.evaluate()
    yield reports.EvaluationReport, smaller_test(folder)
    yield reports.TestUse, tested.bundle.record_test_opening(["logistic"])
    yield reports.AuditReport, stopped_audit(folder)
    yield reports.CheckReport, updated_study(folder / "updated.hb").check()
    yield reports.CheckReport, long_study(folder / "long.hb").check()
    yield reports.CheckReport, barely_scored_study(folder / "scored.hb").check()
    studies = [
        hb.Study.synthetic(folder / "companion.hb"),
        hb.Study.synthetic(folder / "nine.hb", preset="nine_agents"),
        study_with_a_factor(folder / "factor.hb"),
        confounded_study(folder / "confounded.hb"),
        imported,
    ]
    for study in studies:
        yield reports.StudyReport, study.report()
        yield reports.CheckReport, study.check()
        yield reports.PlanReport, study.plan()
        yield reports.AuditReport, study.audit()
        yield reports.AuditReport, study.audit(target=1, budget=100, max_known_errors=100)
        yield reports.FitReport, study.train(allow_negative_control=True)
        cells = study.train(challenger="cell_purity", allow_negative_control=True)
        yield reports.FitReport, cells
        yield reports.EvaluationReport, study.evaluate()
        yield reports.ComparisonReport, hb.compare_runs(tested.root, study.root)
        yield reports.StudyReport, study.report()
        yield reports.Withdrawal, study.withdraw(study.bundle.read_labels()[0]["trial_id"], "asked")
        yield reports.StudyReport, study.report()
        yield reports.Deletion, study.delete_withdrawn()


def smaller_test(folder: Path) -> reports.EvaluationReport:
    """A test that leaves out a trial of the one before."""
    study = hb.Study.synthetic(folder / "smaller.hb")
    study.train()
    study.evaluate()
    splits = study.bundle.read_splits()
    next(row for row in splits if row["role"] == "test")["excluded_reason"] = "looked odd"
    study.bundle.write_splits(splits)
    report = study.evaluate()
    assert len(report["test_set"]["left_out"]) == 1
    return report


def stopped_audit(folder: Path) -> reports.AuditReport:
    """An audit without a single step of work, so that a pass is found but not confirmed."""
    study = hb.Study.synthetic(folder / "stopped.hb")
    with open(study.root / "study.toml", "a") as settings:
        settings.write("\n[audit]\nsolver_work_limit = 0\n")
    study.plan()
    return study.audit(target=1, budget=100, max_known_errors=100)


def single_calculations(study: hb.Study) -> Iterator[tuple[Any, Any]]:
    events = study.bundle.read_observations()
    trials = [{"trial_id": events[0]["trial_id"], "observations": events[:3]}]
    yield list[reports.FeatureTable], hb.extract_features(trials, ["order_v1"], [800])
    yield reports.ViewDescriptor, hb.descriptor_for_view("order_v1")
    yield list[reports.SplitRow], hb.assign_grouped_splits([("run-1", "task-1")])
    slot = {"block_id": "task-1", "candidate": "A", "runner": "x"}
    yield reports.CollectionPlan, hb.analyze_coverage([slot], ["A", "B"], ["x"])
    groups = {"task-1": [("key-1", "A")]}
    yield reports.FrontierReport, hb.compute_frontier(groups, {"outsider-1": "key-1"})
    yield reports.ZeroBudgetReport, hb.zero_budget_intersection(groups, {"outsider-1": "key-1"})
    yield reports.CeilingReport, hb.empirical_ceiling([("key-1", "A")])
    pairs = {"assigned_pairs": 1, "assigned_nonmates": 1, "targets": [1]}
    yield reports.ProfileGapReport, hb.profile_threshold_gap({"a": [1]}, {"b": 2}, **pairs)
    yield reports.ConfidenceInterval, hb.clopper_pearson_ci(1, 2)
    yield reports.GroupedInterval, hb.grouped_interval([(1, 2), (2, 2)])
    yield reports.BootstrapInterval, hb.grouped_bootstrap_ci([(1, 2), (2, 2)])
    yield reports.CalibrationReport, hb.brier_calibration([0.5], [True])


def test_reports_are_what_their_types_say(tmp_path: Path, traces: Path) -> None:
    COMPARED.clear()
    demo = hb.Study.synthetic(tmp_path / "demo.hb")
    for wanted, report in [*reports_of_steps(tmp_path, traces), *single_calculations(demo)]:
        assert not list(flaws(report, wanted, str(wanted)))[:5]
    kinds = {name for name, kind in vars(reports).items() if is_typeddict(kind)}
    assert not kinds - COMPARED


@pytest.mark.parametrize(
    ("words", "crate", "enum"),
    [
        (reports.Answer, "check", "Answer"),
        (reports.Verdict, "check", "Verdict"),
        (reports.ScoreVerdict, "check", "ScoreVerdict"),
        (reports.CoverageStatus, "westfold", "CoverageStatus"),
        (reports.FactorStatus, "westfold", "FactorStatus"),
        (reports.SplitRole, "westfold", "SplitRole"),
        (reports.WarningCode, "westfold", "WarningCode"),
        (reports.ReasonLeftOut, "westfold", "LeftOut"),
        (reports.LimitedStep, "westfold", "Step"),
        (reports.EstimatorName, "hollin", "EstimatorName"),
        (reports.GateStatus, "hollin", "GateStatus"),
        (reports.SelectedBecause, "hollin", "SelectedBecause"),
        (reports.TrainingData, "hollin", "TrainingData"),
        (reports.InputKind, "estel", "InputKind"),
        (reports.FrontierStatus, "estel", "FrontierStatus"),
        (reports.FrontierPointStatus, "estel", "FrontierPointStatus"),
        (reports.FrontierMethod, "estel", "FrontierMethod"),
        (reports.StopReason, "estel", "StopReason"),
        (get_type_hints(reports.AuditAnswer)["status"], "estel", "Answer"),
        (get_type_hints(reports.AuditRecommendation)["status"], "estel", "Decision"),
        (reports.ClaimLevel, "anor", "ClaimLevel"),
        (reports.AssessmentState, "anor", "AssessmentState"),
    ],
)
def test_the_types_list_every_word_of_the_core(words: Any, crate: str, enum: str) -> None:
    sources = (ROOT / f"crates/halbrand-{crate}/src").rglob("*.rs")
    # A diff has words of its own under the same names, and Python does not offer it.
    sources = (s for s in sources if "diff" not in s.parts)
    found = [
        re.search(rf"pub enum {enum} {{\n(.*?)\n}}", s.read_text("utf-8"), re.S) for s in sources
    ]
    [body] = [match[1] for match in found if match]
    variants = re.findall(r"^    ([A-Z]\w*)", body, re.M)
    assert sorted(get_args(words)) == sorted(
        re.sub(r"(?<!^)(?=[A-Z])", "_", variant).lower() for variant in variants
    )


CONSUMER = """
from pathlib import Path

import halbrand as hb
from halbrand.reports import CheckReport


def answer(folder: Path) -> str:
    try:
        study = hb.Study.from_traces(folder, "study.hb", outsiders=["agent-c"])
        report: CheckReport = study.check()
    except (hb.TracesError, hb.NotReadyError) as error:
        return str(error)
    drops = [step["drop"]["value"] for found in report["comparisons"] for step in found["steps"]]
    print(max(drops, default=0.0) + 1.0)
    print(hb.report_text("check", report))
    text: str = study.report(as_markdown=True)
    plan = study.report()["plan"]
    blocks: int = plan["coverage"]["blocks"] if plan else 0
    lower: float = hb.grouped_interval([(3, 4), (4, 4)])["lower"]
    found = hb.import_traces(folder, "again.hb")
    print(text, blocks, lower, found["runs"][0]["agent"])
    study.audti()  # type: ignore[attr-defined]
    report["anwser"]  # type: ignore[typeddict-item]
    study.train(estimator="forest")  # type: ignore[arg-type]
    hb.report_text("chekc", report)  # type: ignore[arg-type]
    if report["answer"] == "maybe":  # type: ignore[comparison-overlap]
        print()
    return report["answer"]
"""


def test_a_type_checker_knows_the_package(tmp_path: Path) -> None:
    """Every line marked with `ignore` has a mistake, which must be found."""
    (tmp_path / "consumer.py").write_text(CONSUMER)
    command = [sys.executable, "-m", "mypy", "--strict", "--config-file=", "consumer.py"]
    done = subprocess.run(command, cwd=tmp_path, capture_output=True, text=True)
    assert done.returncode == 0, done.stdout + done.stderr


@pytest.mark.usefixtures("ctrl_c_works")
@pytest.mark.parametrize("can_stop", [False, True])
def test_a_bug_in_the_core_is_an_ordinary_exception(
    can_stop: bool, capfd: pytest.CaptureFixture[str]
) -> None:
    # A call that does not notice the bug would never end by itself.
    timer = threading.Timer(20, signal.raise_signal, [signal.SIGINT])
    timer.start()
    try:
        with pytest.raises(hb.InternalError) as caught:
            _core.panic_on_purpose("the sky fell", can_stop)
    finally:
        timer.cancel()
    assert isinstance(caught.value, Exception)
    assert str(caught.value) == (
        "Halbrand has a bug and could not go on: the sky fell. Please report it at "
        "https://github.com/myselfadityaranjan/halbrand/issues"
    )
    # Where it happened is on the error output, for the report.
    assert "panicked at" in capfd.readouterr().err


@pytest.mark.parametrize(
    ("call", "message"),
    [
        (lambda: replay_bounded_queue("t", [], -1, 5), "capacity is a whole number from 0 to"),
        (lambda: hb.zero_error_upper_bound(-1), "n is a whole number from 0 to"),
        (lambda: hb.clopper_pearson_ci(-1, 5), "k is a whole number from 0 to"),
        (lambda: hb.grouped_interval([(-1, 5)]), "successes is a whole number from 0 to"),
        (lambda: hb.brier_calibration([], [], num_bins=-1), "num_bins is a whole number from 0 to"),
        (
            lambda: hb.extract_features(
                [{"trial_id": "t", "observations": [{**event("t", 0, "a", 10), "seq": "x"}]}],
                ["order_v1"],
                [800],
            ),
            "trials[0].observations[0].seq: invalid type: string, expected u64",
        ),
        (lambda: hb.validate_labels([{"trial_id": 5}]), "labels[0].trial_id: invalid type: "),
        (lambda: hb.validate_assignments([{}]), "records[0]: missing field `trial_id`"),
        (lambda: hb.compute_frontier({"g": 5}, {}), "groups.g: invalid type: integer `5`, "),
        (lambda: hb.report_text("test", {}), "this is not a report of test, "),
        (lambda: hb.report_text("tset", {}), "there is no step 'tset'; expected one of: import, "),
        (lambda: hb.Study.synthetic("x.hb", preset="x"), "there is no made-up study called 'x'"),
    ],
)
def test_an_error_names_the_argument(call: Callable[[], Any], message: str) -> None:
    with pytest.raises(hb.HalbrandError) as caught:
        call()
    assert str(caught.value).startswith(message)


def halbrand(*arguments: str, folder: Path) -> subprocess.Popen[str]:
    command = [sys.executable, "-m", "halbrand", *arguments]
    pipe = subprocess.PIPE
    return subprocess.Popen(command, cwd=folder, stdout=pipe, stderr=pipe, text=True)


LAYOUT = "{agent}/{harness}/{task}.json"


@pytest.fixture
def unusual_traces(tmp_path: Path) -> tuple[Path, Path]:
    """Traces that only the right arguments can read, and the rules for their tool."""
    call = {"function": {"name": "ask_the_boss", "arguments": '{"question": "why?"}'}}
    for agent in ("alpha", "beta", "gamma"):
        reply = {"role": "assistant", "content": agent, "tool_calls": [call]}
        write(tmp_path / f"traces/{agent}/editor/1.json", json.dumps([reply]))
    rules = tmp_path / "tools.toml"
    rules.write_text('["*"]\nask_the_boss = "read"\n')
    return tmp_path / "traces", rules


def assert_read_as_told(study: hb.Study) -> None:
    assert study.bundle.read_study_config()["candidates"] == ["alpha", "beta"]
    assert {row["runner"] for row in study.bundle.read_context()} == {"editor"}
    assert {row["event_kind"] for row in study.bundle.read_observations()} == {"read"}


def test_every_argument_reaches_the_core(tmp_path: Path, unusual_traces: tuple[Path, Path]) -> None:
    folder, rules = unusual_traces
    imported = hb.Study.from_traces(
        folder,
        tmp_path / "imported.hb",
        layout=LAYOUT,
        outsiders=["gamma"],
        cutoffs=[3, 7],
        tools=rules,
    )
    assert_read_as_told(imported)
    assert imported.bundle.read_study_config()["cutoffs_steps"] == [3, 7]

    made = hb.Study.from_toml(
        imported.bundle.study_toml_path,
        tmp_path / "made.hb",
        study_revision="second",
        owner="someone",
    )
    manifest = made.bundle.read_manifest()
    assert (manifest["study_revision"], manifest["owner"]) == ("second", "someone")

    study = hb.Study.synthetic(tmp_path / "demo.hb")
    fit = study.train(estimator="logistic", challenger="majority")
    assert set(fit["models"]) == {"logistic", "majority"}
    assert set(study.evaluate(model_name="majority")["models"]) == {"majority"}


def test_every_option_reaches_the_study(
    tmp_path: Path, unusual_traces: tuple[Path, Path], capfd: pytest.CaptureFixture[str]
) -> None:
    folder, rules = map(str, unusual_traces)
    how = ["--layout", LAYOUT, "--tools", rules]
    assert cli.main(["import", folder, "--list-tools", *how]) == 0
    assert 'ask_the_boss = "read"' in capfd.readouterr().out
    out = str(tmp_path / "imported.hb")
    assert cli.main(["import", folder, "--out", out, "--outsider", "gamma", *how]) == 0
    assert_read_as_told(hb.Study(out))

    demo = str(hb.Study.synthetic(tmp_path / "demo.hb").root)
    assert cli.main(["fit", demo, "--model", "logistic", "--challenger", "majority"]) == 0
    capfd.readouterr()
    assert cli.main(["test", demo, "--model", "majority", "--json"]) == 0
    assert set(json.loads(capfd.readouterr().out)["models"]) == {"majority"}


def test_a_study_shows_where_it_is() -> None:
    study = hb.Study("runs/it's.hb")
    assert repr(study) == f"Study({str(study.root)!r})"
    assert repr(study.bundle) == f"RunBundle({str(study.root)!r})"
    assert "it's.hb" in repr(study)


def test_the_usual_exceptions_of_python_catch_them_too(tmp_path: Path) -> None:
    for usual in (ValueError, FileNotFoundError):
        with pytest.raises(usual, match="is not a Halbrand study"):
            hb.Study(tmp_path / "nowhere.hb").check()


def test_a_step_names_the_argument_that_it_cannot_use(tmp_path: Path) -> None:
    study = hb.Study(tmp_path / "s.hb")
    wrong_type: list[tuple[Callable[..., Any], str, Any]] = [
        (study.audit, "target", "1"),
        (study.audit, "budget", 1.5),
        (study.audit, "max_known_errors", [1]),
        (study.train, "estimator", None),
        (study.train, "challenger", 3),
        (study.train, "allow_negative_control", 1),
        (study.evaluate, "model_name", ["logistic"]),
        (partial(hb.import_traces, "x", "y"), "layout", None),
        (partial(hb.import_traces, "x", "y"), "outsiders", [3]),
        (partial(hb.import_traces, "x", "y"), "cutoffs", ["5"]),
        (partial(hb.import_traces, out="y"), "folder", 3),
        (partial(hb.import_traces, "x"), "out", 3),
        (hb.list_tools, "folder", None),
        (partial(hb.list_tools, "x"), "layout", 3),
        (partial(hb.compare_runs, run_b="x"), "run_a", 3),
        (partial(hb.compare_runs, "x"), "run_b", None),
        (partial(hb.report_text, report={}), "step", 3),
        (partial(select_continuity_threshold, []), "max_false_match_rate", "5%"),
        (partial(evaluate_continuity_cohort, []), "threshold", None),
    ]
    for step, name, value in wrong_type:
        # Callers may expect the usual exception, or the one of this package.
        with pytest.raises(TypeError, match=f"^{name}(: | is )") as caught:
            step(**{name: value})
        assert isinstance(caught.value, hb.WrongTypeError)
    out_of_range: list[tuple[Callable[..., Any], str, Any]] = [
        (study.audit, "target", 2**70),
        (study.audit, "budget", -(2**70)),
        (partial(hb.import_traces, "x", "y"), "cutoffs", [5, 2**70]),
        (partial(hb.Study.synthetic, tmp_path / "d.hb", preset="harness"), "seed", 2**70),
    ]
    for step, name, value in out_of_range:
        with pytest.raises(hb.HalbrandError) as caught_too:
            step(**{name: value})
        assert name in str(caught_too.value) and str(caught_too.value).endswith(f"(got {value})")


def test_a_model_that_does_not_fit_says_what_it_expected() -> None:
    model = {
        "model_id": "m",
        "view_name": "counts_v1",
        "view_revision": "1",
        "cutoff_ms": 800,
        "candidate_set_version": "A,B",
        "feature_names": ["count_read"],
        "units": ["count"],
        "supported_profiles": ["event_stream"],
    }
    with pytest.raises(hb.HalbrandError, match="'cutoff_ms': expected '800', found '400'"):
        verify_bundle_compatibility(model, {**model, "cutoff_ms": 400})


def test_each_kind_of_weak_label_needs_its_own_permission(tmp_path: Path) -> None:
    [label, *_] = hb.Study.synthetic(tmp_path / "s.hb").bundle.read_labels()
    inferred, declared = ([{**label, "source": s}] for s in ("inferred", "self_declared"))
    assert hb.validate_labels(inferred, allow_inferred=True)
    assert hb.validate_labels(declared, allow_self_declared=True)
    with pytest.raises(hb.HalbrandError, match="'inferred'"):
        hb.validate_labels(inferred, allow_self_declared=True)
    with pytest.raises(hb.HalbrandError, match="'self_declared'"):
        hb.validate_labels(declared, allow_inferred=True)


def test_the_package_runs_as_a_program(traces: Path) -> None:
    run = halbrand("import", str(traces), "--out", "study.hb", folder=traces.parent)
    said, problem = run.communicate()
    assert (run.returncode, problem) == (0, "")
    assert said.startswith("Imported 40 tasks into study.hb\n")
    run = halbrand("check", "study.hb", folder=traces.parent)
    said, problem = run.communicate()
    assert (run.returncode, problem) == (3, "")
    assert "YES. What sets these agents apart" in said


def test_a_reader_that_stops_early_is_no_error(traces: Path) -> None:
    hb.import_traces(traces, traces.parent / "study.hb")
    run = halbrand("check", "study.hb", folder=traces.parent)
    assert run.stdout and run.stderr
    run.stdout.close()
    assert run.stderr.read() == ""
    assert run.wait() == 3


@pytest.mark.skipif(sys.platform == "win32", reason="needs SIGINT")
@pytest.mark.usefixtures("ctrl_c_works")
@pytest.mark.parametrize(
    "command", [["plan", "s.hb"], ["withdraw", "s.hb", "fit-00000/A/X", "--reason", "asked"]]
)
def test_a_command_says_that_it_waits_for_another_program_and_can_be_stopped(
    tmp_path: Path, command: list[str]
) -> None:
    import fcntl

    study = hb.Study.synthetic(tmp_path / "s.hb")
    before = study.bundle.read_manifest()
    with (study.root / ".lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        with halbrand(*command, folder=tmp_path) as run:
            too_long = threading.Timer(60, run.kill)
            too_long.start()
            try:
                assert run.stderr is not None
                waits = "another program is changing s.hb; waiting until it is done\n"
                assert run.stderr.readline() == waits
                run.send_signal(signal.SIGINT)
                assert run.communicate() == ("", "stopped\n")
            finally:
                too_long.cancel()
                run.kill()
        assert run.returncode == 130
    assert study.bundle.read_manifest() == before


@pytest.mark.skipif(sys.platform == "win32", reason="Windows has other signals")
@pytest.mark.parametrize("which", [signal.SIGINT, signal.SIGTERM])
def test_a_stopped_command_leaves_no_traceback_and_no_folder(
    tmp_path: Path, which: signal.Signals
) -> None:
    # A shell script starts a command with `&` in this way.
    before = signal.signal(signal.SIGINT, signal.SIG_IGN)
    try:
        run = halbrand("demo", "--preset", "nine-agents", "--out", "study.hb", folder=tmp_path)
    finally:
        signal.signal(signal.SIGINT, before)
    while not (tmp_path / ".study.hb.unfinished" / "study").exists():
        assert run.poll() is None
        time.sleep(0.002)
    run.send_signal(which)
    assert run.communicate() == ("", "stopped\n")
    assert run.returncode == 130
    assert not list(tmp_path.iterdir())


@pytest.mark.skipif(sys.platform == "win32", reason="Windows has other signals")
@pytest.mark.parametrize("which", [signal.SIGINT, signal.SIGTERM])
def test_a_command_gives_the_signals_back(which: signal.Signals) -> None:
    def mine(*_: Any) -> None:
        raise AssertionError

    before = signal.signal(which, mine)
    try:
        assert cli.main(["--version"]) == 0
        assert signal.getsignal(which) is mine
    finally:
        signal.signal(which, before)
