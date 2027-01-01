"""What a study accepts, and that it comes back as it was written."""

from __future__ import annotations

import hashlib
import json
import logging
import math
import re
import shutil
import signal
import subprocess
import sys
import textwrap
import threading
from collections import OrderedDict
from collections.abc import Callable, Iterable, Iterator
from contextlib import contextmanager
from pathlib import Path
from types import MappingProxyType
from typing import Any

import numpy as np
import pytest

import halbrand as hb
from halbrand import _core
from halbrand.cli import main
from halbrand.storage import RunBundle
from study_factory import event, make_study, study_toml, trial

OLD_BUNDLES = Path(__file__).parent / "fixtures" / "bundles"
PATHS = {"A": ("read", "open"), "B": ("open", "read")}
SECRET = "my password is hunter2"

ROWS: dict[str, list[dict[str, Any]]] = {
    "assignments": [
        {"trial_id": f"t{i}", "block_id": "b0", "planned_role": "known"} for i in range(5)
    ],
    "observations": [event("t0", i, "read", 100 + i) for i in range(5)],
    "context": [
        {"trial_id": f"t{i}", "task_lineage": "a", "runner": "X", "limit": i} for i in range(5)
    ],
    "labels": [{"trial_id": f"t{i}", "target": "A"} for i in range(5)],
    "splits": [{"trial_id": f"t{i}", "group_id": "g", "role": "fit"} for i in range(5)],
    "outcomes": [{"trial_id": f"t{i}", "score": i / 4, "solved": i > 2} for i in range(5)],
}


@pytest.fixture
def bundle(tmp_path: Path) -> RunBundle:
    return RunBundle.init(tmp_path / "s.hb", study_toml())


def crossed(root: Path, *, blocks: int = 4, **toml: Any) -> hb.Study:
    splits = ["fit"] * blocks + ["test"]
    rows = [
        trial(f"b{i}", agent, runner, PATHS[agent], split=split)
        for i, split in enumerate(splits)
        for agent in "AB"
        for runner in "XY"
    ]
    return make_study(root, rows, **toml)


# --- Rows of any kind --------------------------------------------------------------------------


@pytest.mark.parametrize("table", ROWS)
@pytest.mark.parametrize(
    "given",
    [
        list,
        tuple,
        iter,
        lambda rows: (row for row in rows),
        lambda rows: map(dict, rows),
        lambda rows: [MappingProxyType(row) for row in rows],
        lambda rows: [OrderedDict(row) for row in rows],
        lambda rows: {i: row for i, row in enumerate(rows)}.values(),
    ],
    ids=["list", "tuple", "iterator", "generator", "map", "mapping", "ordered", "values"],
)
def test_every_writer_takes_any_iterable(
    bundle: RunBundle, table: str, given: Callable[[Any], Iterable[Any]]
) -> None:
    rows = ROWS[table]
    assert getattr(bundle, f"write_{table}")(given(rows)) == len(rows)
    stored = getattr(bundle, f"read_{table}")()
    assert [{name: row[name] for name in rows[0]} for row in stored] == rows


def test_a_failing_generator_stores_nothing(bundle: RunBundle) -> None:
    def rows() -> Iterable[dict[str, Any]]:
        yield event("t0", 0, "read", 100)
        raise RuntimeError("the source is gone")

    with pytest.raises(RuntimeError, match="the source is gone"):
        bundle.write_observations(rows())
    assert bundle.read_observations() == []


@pytest.mark.parametrize("rows", [[["t0", "A"]], ["t0"], [None], [[("trial_id", "t0")]]])
def test_a_row_must_be_a_dict(bundle: RunBundle, rows: list[Any]) -> None:
    with pytest.raises(TypeError, match="^label 1 must be a dict with the fields of one label$"):
        bundle.write_labels(rows)


def test_numbers_of_numpy_are_stored_as_numbers(bundle: RunBundle) -> None:
    given = event("t0", 0, "read", 100, segment_id=np.uint32(2))
    given.update(
        seq=np.int64(7), occurred_ms=np.float64(90.0), value=np.float32(0.5), dx=np.int16(-3)
    )
    bundle.write_observations([given])
    (stored,) = bundle.read_observations()
    names = ("segment_id", "seq", "occurred_ms", "value", "dx")
    values = [stored[name] for name in names]
    assert values == [2, 7, 90, 0.5, -3.0]
    assert [type(value) for value in values] == [int, int, int, float, float]

    bundle.write_outcomes([{"trial_id": "t0", "solved": np.bool_(True), "score": np.int32(1)}])
    assert bundle.read_outcomes() == [
        {"trial_id": "t0", "score": 1.0, "solved": True, "cost_usd": None}
    ]


def test_each_row_that_was_read_can_be_changed_alone(bundle: RunBundle) -> None:
    flags = {"quality_flags": ["segment_reset"]}
    bundle.write_observations([event("t0", i, "read", 100, **flags) for i in range(2)])
    first, second = bundle.read_observations()
    first["quality_flags"].append("collection_gap")
    assert second["quality_flags"] == ["segment_reset"]


# --- Refused when written ----------------------------------------------------------------------


@pytest.mark.parametrize(
    ("change", "message"),
    [
        ({"occurred_ms": 225.9}, "occurred_ms must be a whole number"),
        ({"occurred_ms": "90"}, "occurred_ms must be a whole number"),
        ({"occurred_ms": True}, "occurred_ms must be a whole number"),
        ({"occurred_ms": -50}, "occurred_ms cannot be negative"),
        ({"occurred_ms": 101}, "available_ms cannot be before occurred_ms"),
        ({"occurred_ms": 10**40}, "occurred_ms must be a whole number"),
        ({"available_ms": None}, "available_ms is missing"),
        ({"seq": -1}, "seq cannot be negative"),
        ({"value": float("nan")}, "value must be a finite number"),
        ({"value": 2**53 + 1}, "value has more digits than a number can keep"),
        ({"revision": 0}, "revision must be at least 1"),
        ({"clock_domain": "utc"}, "clock_domain must be one of"),
        ({"input_mode": "voice"}, "input_mode must be one of"),
        ({"event_kind": "rm -rf"}, "event_kind"),
        ({"event_kind": "cat/home/secret.txt"}, "event_kind"),
        ({"stream_id": "/home/someone/secret.txt"}, "stream_id"),
        ({"event_kind": f"{SECRET} on https://bank.example/login"}, "event_kind"),
        ({"quality_flags": [f"typed: {SECRET}"]}, "quality_flags"),
        ({"quality_flags": ["privacy-boundary"]}, "quality_flags"),
        ({"quality_flags": SECRET}, "quality_flags"),
        ({"quality_flag": ["privacy_boundary"]}, "quality_flag is not a field of this table"),
        ({SECRET: 1}, "a field with an odd name"),
        ({"stream_id": f"{SECRET}\ud800"}, "stream_id"),
    ],
)
def test_bad_observations_are_refused_by_trial_and_field(
    bundle: RunBundle, change: dict[str, Any], message: str
) -> None:
    good = [event("t0", i, "read", 100) for i in range(3)]
    bundle.write_observations(good[:1])
    bad = {name: value for name, value in {**good[1], **change}.items() if value is not None}
    with pytest.raises(ValueError, match=re.escape(message)) as refusal:
        bundle.write_observations([good[0], bad, good[2]])
    error = str(refusal.value)
    assert error.startswith("observation 2: ")
    assert "'t0'" in error
    assert "hunter2" not in error
    assert len(bundle.read_observations()) == 1


@pytest.mark.parametrize("table", ROWS)
def test_a_missing_field_is_named(bundle: RunBundle, table: str) -> None:
    required = {
        "assignments": ["trial_id", "block_id", "planned_role"],
        "observations": ["trial_id", "seq", "event_kind", "occurred_ms", "available_ms"],
        "context": ["trial_id", "task_lineage", "runner"],
        "labels": ["trial_id", "target"],
        "splits": ["trial_id", "group_id", "role"],
        "outcomes": ["trial_id"],
    }[table]
    good = ROWS[table][0]
    write = getattr(bundle, f"write_{table}")
    write([{name: good[name] for name in required}])
    for name in required:
        with pytest.raises(ValueError, match=f"^{table[:-1]}.* 1: {name} is missing"):
            write([{other: good[other] for other in required if other != name}])


def test_labels_of_one_trial_must_agree(bundle: RunBundle) -> None:
    labels = [{"trial_id": "t0", "target": "A"}, {"trial_id": "t1", "target": "B"}]
    with pytest.raises(ValueError, match=r"target differs between the labels .*'t0'"):
        bundle.write_labels([*labels, {"trial_id": "t0", "target": "B"}])
    parts = [
        {"trial_id": "t0", "target": "A", "interval_start_ms": i, "interval_end_ms": i + 1}
        for i in range(3)
    ]
    assert bundle.write_labels(parts) == 3


def test_a_trial_has_one_context_and_one_split(bundle: RunBundle) -> None:
    context = ROWS["context"][0]
    with pytest.raises(ValueError, match=r"context.parquet: duplicate trial_id 't0'"):
        bundle.write_context([context, {**context, "runner": "Y"}])
    splits = [
        {"trial_id": "t0", "group_id": "g1", "role": "fit"},
        {"trial_id": "t0", "group_id": "g2", "role": "test"},
    ]
    with pytest.raises(ValueError, match="t0 has more than one row"):
        bundle.write_splits(splits)
    with pytest.raises(ValueError, match="t0 has more than one row"):
        hb.verify_disjoint_splits([{**s, "excluded_reason": None} for s in splits])


def test_the_batch_functions_refuse_what_a_study_refuses() -> None:
    good = event("t1", 0, "read", 100)
    batch = [{"trial_id": "t1", "observations": [good]}]
    assert len(hb.replay_and_extract_batch(batch, 800, "order_v1")) == 1
    for bad, message in (
        ({**good, "trial_id": "t2"}, "'t1' was given events of another trial"),
        ({**good, "quality_flag": ["privacy_boundary"]}, "quality_flag"),
        ({**good, "quality_flags": ["privacy-boundary"]}, "privacy-boundary|quality_flags"),
    ):
        with pytest.raises(ValueError, match=message):
            hb.replay_and_extract_batch(
                [{"trial_id": "t1", "observations": [good, bad]}], 800, "order_v1"
            )


def test_a_study_names_views_that_exist() -> None:
    with pytest.raises(ValueError, match=r"study.toml: views\[0\] must be one of counts_v1, "):
        hb.parse_study_toml(study_toml(views=["nonsense_v9"]))


# --- Tables that do not fit together -----------------------------------------------------------


def test_events_of_unknown_trials_stop_every_step(tmp_path: Path) -> None:
    study = crossed(tmp_path / "s.hb", extra="outside_candidate_test = false")
    study.train(challenger=None)
    events = study.bundle.read_observations()
    for row in events:
        if row["trial_id"].endswith("/X"):
            row["trial_id"] = row["trial_id"].lower()
    study.bundle.write_observations(events)
    message = r"observations.parquet has rows of 10 trials not in assignments.parquet.*'b0/a/x'"
    for step in (study.plan, study.check, study.audit, study.train, study.evaluate):
        with pytest.raises(ValueError, match=message):
            step()


def test_completed_trials_without_events_are_reported(tmp_path: Path) -> None:
    study = crossed(tmp_path / "s.hb")
    assert not [w for w in study.plan()["warnings"] if "events" in w]
    assert study.audit()["warnings"] == []

    events = study.bundle.read_observations()
    study.bundle.write_observations(e for e in events if e["trial_id"] not in ("b0/A/X", "b4/A/X"))
    advice = (
        "either observations are missing, or the agent did nothing, which the "
        "terminal_status no_action says"
    )
    everywhere = f"2 completed trials have no events (b0/A/X, b4/A/X): {advice}"
    assert everywhere in study.plan()["warnings"]
    # The audit looks at development trials only, and b4 is in the test set.
    in_development = f"1 completed trial has no events (b0/A/X): {advice}"
    assert study.audit()["warnings"] == [in_development]
    assert f"- Warning: `{in_development}`" in str(study.report(as_markdown=True)).splitlines()


def test_events_counted_from_one_are_reported(tmp_path: Path) -> None:
    study = crossed(tmp_path / "s.hb")
    events = study.bundle.read_observations()
    study.bundle.write_observations({**e, "seq": e["seq"] + 1} for e in events)
    (warning,) = study.audit()["warnings"]
    assert warning.startswith("16 completed trials have events that do not start at seq 0")
    assert warning in str(study.report(as_markdown=True))


# --- Outcomes ----------------------------------------------------------------------------------


def test_outcomes_are_optional(tmp_path: Path) -> None:
    study = crossed(tmp_path / "s.hb")
    bundle = study.bundle
    assert bundle.read_outcomes() == []
    assert not bundle.outcomes_path.exists()
    rows = [
        {"trial_id": "b0/A/X", "score": -0.1, "solved": False, "cost_usd": 0.0},
        {"trial_id": "b0/B/X", "score": None, "solved": None, "cost_usd": 1.25},
    ]
    assert bundle.write_outcomes(rows) == 2
    assert bundle.read_outcomes() == rows
    study.plan()
    with pytest.raises(ValueError, match=r"outcome 1: cost_usd cannot be negative.*'b0/A/X'"):
        bundle.write_outcomes([{"trial_id": "b0/A/X", "cost_usd": -1}])
    study.withdraw("b0/B/X", "asked")
    study.delete_withdrawn()
    assert bundle.read_outcomes() == rows[:1]


# --- Studies written by earlier versions -------------------------------------------------------


def test_a_study_written_with_pyarrow_reads_the_same() -> None:
    bundle = RunBundle(OLD_BUNDLES / "written-by-pyarrow")
    expected = json.loads((OLD_BUNDLES / "written-by-pyarrow.json").read_text(encoding="utf-8"))
    found: dict[str, Any] = {
        "study": bundle.read_study_config(),
        "manifest": bundle.read_manifest(),
        "ledger": bundle.read_ledger(),
        "withdrawn": sorted(bundle.withdrawn_trials()),
        "model/n.json": bundle.read_model("n"),
        "report/plan.json": bundle.read_report("plan.json"),
    }
    for table in ("assignments", "observations", "context", "labels", "splits"):
        found[table] = getattr(bundle, f"read_{table}")()
    with pytest.raises(ValueError) as refusal:
        bundle.read_model("m")
    found["model/m.json"] = ["refused", str(refusal.value)]

    assert found["manifest"].pop("changes") == 0
    # The study does not set this limit, and the default was raised since.
    assert found["study"]["audit"].pop("solver_work_limit") == 5_000_000_000
    assert expected["study"]["audit"].pop("solver_work_limit") == 2_000_000_000
    assert expected["study"].pop("continuity") is None
    assert found == expected
    # Equal numbers can have different types, and the order of fields is not part of equality.
    for table in ("assignments", "observations", "context", "labels", "splits"):
        assert json.dumps(found[table]) == json.dumps(expected[table])
    assert bundle.read_outcomes() == []


def old_study(tmp_path: Path) -> hb.Study:
    """A study from before `dropped_events`, `factors_json` and several manifest fields."""
    shutil.copytree(OLD_BUNDLES / "before-newer-columns", tmp_path / "old.hb")
    return hb.Study(tmp_path / "old.hb")


def test_studies_without_the_newer_columns_still_work(tmp_path: Path) -> None:
    study = old_study(tmp_path)
    assert {a["dropped_events"] for a in study.bundle.read_assignments()} == {None}
    assert study.plan()["status"] == "crossed"
    study.audit()
    study.train()
    evaluation = study.evaluate()
    for result in evaluation["models"].values():
        del result["slices"]
    study.bundle.write_report("evaluation.json", evaluation)
    assert "Model `logistic`" in study.report(as_markdown=True)


def replace_table(study: hb.Study, file: str, data: bytes) -> None:
    """Puts a table where another program could have put it, with a checksum that fits."""
    (study.root / file).write_bytes(data)
    manifest = json.loads(study.bundle.manifest_path.read_text(encoding="utf-8"))
    manifest["artifact_checksums"][file] = hashlib.sha256(data).hexdigest()
    study.bundle.manifest_path.write_text(json.dumps(manifest), encoding="utf-8")


@pytest.mark.parametrize(
    ("file", "message"),
    [
        ("labels.parquet", "target differs between the labels of one trial"),
        ("context.parquet", "there must be one row for each trial"),
        ("splits.parquet", "there must be one row for each trial"),
        ("outcomes.parquet", "there must be one row for each trial"),
    ],
)
def test_contradictions_from_earlier_versions_stop_every_step(
    tmp_path: Path, file: str, message: str
) -> None:
    study = old_study(tmp_path)
    study.train(challenger=None)
    replace_table(study, file, (OLD_BUNDLES / "contradictory-tables" / file).read_bytes())
    for step in (study.plan, study.check, study.audit, study.train, study.evaluate):
        with pytest.raises(ValueError, match=f"^{file}: .*{message}"):
            step()


def test_a_damaged_table_is_an_error_and_not_a_crash(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    """The library that reads Parquet panics on this one."""
    study = old_study(tmp_path)
    data = bytearray((OLD_BUNDLES / "written-by-pyarrow" / "splits.parquet").read_bytes())
    assert data[12] == 6
    data[12] = 8
    replace_table(study, "splits.parquet", bytes(data))
    with pytest.raises(ValueError, match="^splits.parquet cannot be read: it is damaged$"):
        study.bundle.read_splits()
    capfd.readouterr()
    assert main(["plan", str(study.root)]) == 2
    assert capfd.readouterr().err == "error: splits.parquet cannot be read: it is damaged\n"


def test_settings_of_splits_that_are_not_json_are_refused_by_name(tmp_path: Path) -> None:
    bundle = old_study(tmp_path).bundle
    expected = "^made_with must hold plain JSON values: no NaN, no infinity and nothing"
    for value in (math.nan, math.inf):
        with pytest.raises(hb.HalbrandError, match=expected):
            bundle.write_splits([], made_with={"a": value})
    with pytest.raises(hb.HalbrandError, match="^manifest must hold plain JSON values"):
        bundle.write_manifest({**bundle.read_manifest(), "mine": math.nan})


def test_a_field_of_ones_own_can_be_dropped(tmp_path: Path) -> None:
    study = hb.Study.synthetic(tmp_path / "s.hb")
    first, *others = study.bundle.read_context()
    study.bundle.write_context([{**first, "limit": 5, "note": "n"}, *others])
    # Rows that an earlier version returned hold the fields a second time.
    row = {**study.bundle.read_context()[0], "factors_json": '{"limit": 5, "note": "n"}'}
    del row["limit"]
    with pytest.raises(ValueError, match="or leave factors_json out to drop it"):
        study.bundle.write_context([row, *others])
    del row["factors_json"]
    study.bundle.write_context([row, *others])
    [found, *_] = study.bundle.read_context()
    assert "limit" not in found and found["note"] == "n"


def test_a_field_of_ones_own_does_not_hide_a_column(tmp_path: Path) -> None:
    study = hb.Study.synthetic(tmp_path / "s.hb")
    rows = study.bundle.read_context()
    study.bundle.write_context([{**row, "RUNNER": "mine"} for row in rows])
    data = (study.root / "context.parquet").read_bytes()
    replace_table(study, "context.parquet", data.replace(b'"RUNNER"', b'"runner"'))
    with pytest.raises(ValueError, match="^context.parquet, row 1: runner is a column already"):
        study.plan()
    # What is read can be written, and that repairs the study.
    assert study.bundle.read_context() == rows
    study.bundle.write_context(study.bundle.read_context())
    study.plan()


def test_studies_need_no_pyarrow(tmp_path: Path) -> None:
    shutil.copytree(OLD_BUNDLES / "before-newer-columns", tmp_path / "old.hb")
    program = """
        import sys
        import halbrand as hb
        study = hb.Study(sys.argv[1])
        study.plan()
        study.bundle.write_observations(study.bundle.read_observations())
        assert "pyarrow" not in sys.modules
    """
    command = [sys.executable, "-c", textwrap.dedent(program), str(tmp_path / "old.hb")]
    subprocess.run(command, check=True, timeout=120)


# --- Written by more than one program ----------------------------------------------------------


def test_an_old_manifest_cannot_undo_a_later_change(tmp_path: Path) -> None:
    study = crossed(tmp_path / "s.hb", extra="outside_candidate_test = false")
    study.train(challenger=None)
    old = study.bundle.read_manifest()
    study.evaluate()
    with pytest.raises(ValueError, match="manifest.json has changed since you read it"):
        study.bundle.write_manifest(old)

    now = study.bundle.read_manifest()
    assert len(now["test_set_openings"]) == 1
    with pytest.raises(ValueError, match="test"):
        study.bundle.write_manifest({**now, "test_set_openings": []})
    without = {name: value for name, value in now.items() if name != "test_set_openings"}
    with pytest.raises(ValueError, match="test_set_openings"):
        study.bundle.write_manifest(without)
    for checksums in ({}, {**now["artifact_checksums"], "../x": "0"}):
        with pytest.raises(ValueError, match="other artifact_checksums"):
            study.bundle.write_manifest({**now, "artifact_checksums": checksums})

    study.bundle.write_manifest({**now, "a_field_of_mine": {"x": [1, None]}})
    study.evaluate()
    after = study.bundle.read_manifest()
    assert after["a_field_of_mine"] == {"x": [1, None]}
    assert len(after["test_set_openings"]) == 2
    assert after["created_at"] == old["created_at"]
    assert after["splits_made_with"] == old["splits_made_with"]


def test_an_old_ledger_cannot_undo_what_came_later(tmp_path: Path) -> None:
    """A model or a withdrawal can be recorded while someone else holds the ledger."""
    study = crossed(tmp_path / "s.hb", extra="outside_candidate_test = false")
    before_model = study.bundle.read_ledger()
    study.train(challenger=None)
    before_withdrawal = study.bundle.read_ledger()
    study.withdraw("b0/A/X", "asked")
    for old in (before_model, before_withdrawal):
        with pytest.raises(ValueError, match="lacks or changes entries of the stored one"):
            study.bundle.write_ledger(old)
    assert study.bundle.withdrawn_trials() == {"b0/A/X"}
    with pytest.raises(ValueError, match="was withdrawn; run fit again"):
        study.bundle.read_model("logistic")


@contextmanager
def interrupted_while_waiting(
    study: hb.Study, handler: Any, times: int, hold_s: float
) -> Iterator[None]:
    """Another program holds the lock, and this one gets Ctrl-C a few times once it says so.

    The other one lets go `hold_s` seconds after that, or once this one has stopped waiting.
    """
    fcntl = pytest.importorskip("fcntl")
    this_thread = threading.get_ident()
    says_so, stopped_waiting = threading.Event(), threading.Event()
    heard = threading.Semaphore(0)

    def hear(number: int, frame: Any) -> None:
        heard.release()
        handler(number, frame)

    def interrupt() -> None:
        if says_so.wait(60):
            for _ in range(times):
                signal.pthread_kill(this_thread, signal.SIGINT)
                # Two that come close together are one.
                heard.acquire(timeout=60)
        stopped_waiting.wait(hold_s)
        fcntl.flock(lock, fcntl.LOCK_UN)

    def note(_: logging.LogRecord) -> bool:
        says_so.set()
        return True

    logger = logging.getLogger("halbrand")
    logger.addFilter(note)
    before = signal.signal(signal.SIGINT, hear)
    with (study.root / ".lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        other = threading.Thread(target=interrupt)
        other.start()
        try:
            yield
        finally:
            stopped_waiting.set()
            other.join()
            signal.signal(signal.SIGINT, before)
            logger.removeFilter(note)


def test_a_signal_does_not_stop_a_program_that_waits(tmp_path: Path) -> None:
    study = crossed(tmp_path / "s.hb")
    seen: list[int] = []

    def note(number: int, _: Any) -> None:
        seen.append(number)

    with interrupted_while_waiting(study, note, times=2, hold_s=0):
        study.bundle.write_model("m", {"a": 1}, sources=["b0/A/X"])
    assert seen == [signal.SIGINT] * 2
    assert study.bundle.read_model("m") == {"a": 1}


def test_ctrl_c_stops_a_program_that_waits(tmp_path: Path) -> None:
    study = crossed(tmp_path / "s.hb")
    with (
        interrupted_while_waiting(study, signal.default_int_handler, times=1, hold_s=30),
        pytest.raises(KeyboardInterrupt),
    ):
        study.bundle.write_model("m", {"a": 1}, sources=["b0/A/X"])
    assert not (study.bundle.model_dir / "m.json").exists()
    study.bundle.write_model("m", {"a": 2}, sources=["b0/A/X"])
    assert study.bundle.read_model("m") == {"a": 2}


def test_a_killed_writer_leaves_a_study_that_works(tmp_path: Path) -> None:
    """Kills a program that keeps writing, at a different moment each time."""
    study = crossed(tmp_path / "s.hb")
    # Without the rest of the package the program starts at once.
    program = """
        import sys
        from importlib.util import module_from_spec, spec_from_file_location
        spec = spec_from_file_location("halbrand._core", sys.argv[1])
        core = module_from_spec(spec)
        spec.loader.exec_module(core)
        bundle = core.Bundle(sys.argv[2])
        rows = bundle.read_observations()
        n = 0
        while True:
            n += 1
            bundle.write_observations([{**r, "value": n} for r in rows * 20])
            bundle.write_report("n.json", '{"n": %d}' % n, {"b0/A/X"})
            print(n, flush=True)
    """
    command = [sys.executable, "-c", textwrap.dedent(program), str(_core.__file__), str(study.root)]
    events = study.bundle.read_observations()
    for attempt in range(25):
        with subprocess.Popen(command, stdout=subprocess.PIPE, text=True) as writer:
            assert writer.stdout is not None
            assert writer.stdout.readline() == "1\n"
            with pytest.raises(subprocess.TimeoutExpired):
                writer.wait(timeout=0.01 + 0.0037 * attempt)
            writer.kill()
        rows = study.bundle.read_observations()
        assert len(rows) == 20 * len(events)
        (n,) = {row["value"] for row in rows}
        assert study.bundle.read_report("n.json")["n"] in (n - 1, n)
        study.bundle.write_observations(events)
        assert study.bundle.read_observations() == events
        assert not [p for p in (study.root / ".pending").rglob("*") if p.is_file()]
    study.plan()


# --- The documentation -------------------------------------------------------------------------


def test_the_example_in_the_documentation_works(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture[str]
) -> None:
    page = Path(__file__).parent.parent / "docs" / "data-contract.md"
    text = page.read_text(encoding="utf-8")
    text = text[text.index("## Build a study from your own records") :]
    python, shell, output = re.findall(r"^```(?:python|sh|text)\n(.*?)^```", text, re.S | re.M)[:3]

    monkeypatch.chdir(tmp_path)
    exec(compile(python, str(page), "exec"), {})
    study = hb.Study(shutil.copytree("my-study.hb", "copy.hb"))
    program, *arguments = shell.split()
    assert program == "halbrand"
    capfd.readouterr()
    assert main(arguments) == 3  # The harness does explain the difference.
    assert capfd.readouterr().out.strip() == output.strip()

    assert study.plan()["warnings"] == []
    assert len(study.bundle.read_observations()) == 60 * (4 + 4 + 3 + 3)
    assert {row["harness_version"] for row in study.bundle.read_context()} == {"1.4"}
    assert len(study.bundle.read_outcomes()) == 240


# --- Where to go next --------------------------------------------------------------------------


def test_a_folder_without_a_study_is_not_found(tmp_path: Path) -> None:
    with pytest.raises(FileNotFoundError, match="nothing.hb"):
        RunBundle(tmp_path / "nothing.hb").read_observations()
    assert not (tmp_path / "nothing.hb").exists()


def test_a_new_study_says_how_to_fill_it(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    path = tmp_path / "study.toml"
    path.write_text(study_toml())
    assert main(["plan", str(path), "--out", str(tmp_path / "s.hb"), "--json"]) == 0
    assert "docs/data-contract.md" in json.loads(capfd.readouterr().out)["next"]
