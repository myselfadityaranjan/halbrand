"""Integration tests for the PyO3 Rust bridge (`halbrand._core`) and `.hb` Parquet storage."""

from __future__ import annotations

import copy
import json
import multiprocessing
import os
import subprocess
import sys
from pathlib import Path

import pytest

import halbrand as hb
from halbrand.storage import RunBundle

SAMPLE_TOML = """
version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
vary = ["runner", "task_family"]
group_by = ["task_lineage"]
views = ["counts_v1", "path_v1"]
cutoffs_ms = [450, 800]
primary = "path_v1@800"
outside_candidate_test = true
"""


def test_core_bridge_frontier_and_parallel_replay() -> None:
    assert hb.__version__

    trials = [
        {
            "trial_id": f"t-{i}",
            "observations": [
                {
                    "trial_id": f"t-{i}",
                    "stream_id": "main",
                    "seq": 0,
                    "event_kind": "read",
                    "occurred_ms": 100,
                    "available_ms": 150,
                    "clock_domain": "service_availability",
                    "unit": "count",
                    "segment_id": 0,
                    "input_mode": "programmatic",
                    "quality_flags": [],
                    "revision": 1,
                },
                {
                    "trial_id": f"t-{i}",
                    "stream_id": "main",
                    "seq": 1,
                    "event_kind": "open",
                    "occurred_ms": 400,
                    "available_ms": 600,
                    "clock_domain": "service_availability",
                    "unit": "count",
                    "segment_id": 0,
                    "input_mode": "programmatic",
                    "quality_flags": [],
                    "revision": 1,
                },
            ],
        }
        for i in range(12)
    ]

    early = hb.replay_and_extract_batch(trials, 450, "counts_v1")
    assert [item["trial_id"] for item in early] == [trial["trial_id"] for trial in trials]
    assert all(item["replay"]["total_visible_events"] == 1 for item in early)
    assert all(item["replay"]["late_excluded_events"] == 1 for item in early)

    late = hb.replay_and_extract_batch(trials, 800, "path_v1")
    assert all(item["view"]["exact_key"] == "read>open" for item in late)


def test_run_bundle_parquet_isolation_and_withdrawal(tmp_path: Path) -> None:
    bundle = RunBundle.init(tmp_path / "study-01.hb", SAMPLE_TOML)
    cfg = bundle.read_study_config()
    assert cfg["seed"] == 111

    bundle.write_assignments(
        [
            {
                "trial_id": "t-1",
                "block_id": "east",
                "planned_role": "known",
                "terminal_status": "completed",
            },
            {
                "trial_id": "t-2",
                "block_id": "east",
                "planned_role": "known",
                "terminal_status": "timed_out",
                "reason": "runner_timeout",
            },
        ]
    )
    assert len(bundle.read_assignments()) == 2

    # Duplicate trial_id rejected by Rust anor before Parquet write
    with pytest.raises(ValueError, match="duplicate trial_id"):
        bundle.write_assignments(
            [
                {"trial_id": "t-1", "block_id": "east", "planned_role": "known"},
                {"trial_id": "t-1", "block_id": "east", "planned_role": "known"},
            ]
        )

    # Self-declared labels rejected for primary evaluation
    with pytest.raises(ValueError, match="untrusted label source"):
        bundle.write_labels(
            [{"trial_id": "t-1", "target": "A", "source": "self_declared", "confidence": 1.0}]
        )

    bundle.write_labels(
        [{"trial_id": "t-1", "target": "A", "source": "verified_lab", "confidence": 1.0}]
    )
    assert bundle.read_labels()[0]["target"] == "A"

    # Lineage withdrawal
    bundle.register_lineage("t-1", "source", [])
    bundle.register_lineage("view-t-1", "view", ["t-1"])
    bundle.register_lineage("model-01", "model", ["view-t-1"])
    impact = bundle.revoke_record("t-1", "user_request")
    assert impact["requires_retraining"] is True
    assert "model-01" in impact["tainted_artifacts"]
    with pytest.raises(ValueError, match="revoked"):
        bundle.ensure_permitted("model-01")


USED_BEFORE_AND_AFTER_A_FORK = """
import multiprocessing, sys
import halbrand as hb

study = hb.Study(sys.argv[1])
trials = [{"trial_id": f"t{i}", "observations": []} for i in range(500)]

def results(_):
    return study.check(), hb.extract_features(trials, ["counts_v1"], [1])

here = results(0)
with multiprocessing.get_context("fork").Pool(2) as pool:
    # A pool waits for ever for a process that has crashed.
    assert pool.map_async(results, range(4)).get(60) == [here] * 4
"""


@pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork()")
def test_calls_work_in_a_process_that_was_forked_after_other_calls(tmp_path: Path) -> None:
    study = hb.Study.synthetic(tmp_path / "s.hb", preset="harness")
    command = [sys.executable, "-c", USED_BEFORE_AND_AFTER_A_FORK, str(study.root)]
    subprocess.run(command, check=True, timeout=120)


FORKED_WHILE_A_THREAD_READS = """
import os, signal, sys, threading, time
import halbrand as hb
from halbrand.adapters import read_trace

step, many, large = sys.argv[1:]
is_over = threading.Event()

def read_many():
    read_trace(step)
    while not is_over.is_set():
        hb.list_tools(many)

def read_large():
    read_trace(step)
    try:
        hb.list_tools(large)
    except hb.TracesError:
        pass

threading.Thread(target=read_many).start()
children = []
# The first ones start while the thread is still in its first call, and the others later.
for pause in [0] * 5 + [0.01] * 15:
    time.sleep(pause)
    child = os.fork()
    if child == 0:
        signal.alarm(30)  # ends a process that waits for ever
        read_large()
        os._exit(0)
    children.append(child)
ends = [os.waitpid(child, 0)[1] for child in children]
is_over.set()
assert ends == [0] * 20
"""


@pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork()")
def test_a_forked_process_does_not_wait_for_the_threads_of_the_old_one(tmp_path: Path) -> None:
    many, large = tmp_path / "many/h/a", tmp_path / "large/h/a"
    for folder in (many, large):
        folder.mkdir(parents=True)
    for task in range(20):
        step = json.dumps({"harness": "h", "agent": "a", "task": f"t{task}", "action": "read"})
        (many / f"{task}.jsonl").write_text(step + " " * 200_000)
    # So many objects could need nearly all of the memory that an import may take.
    (large / "t.json").write_text("{" * 6_600_000)
    folders = [str(tmp_path / "many"), str(tmp_path / "large")]
    # Python warns about such a fork. That takes so long that the first call is over by then.
    command = [sys.executable, "-Wignore", "-c", FORKED_WHILE_A_THREAD_READS, step, *folders]
    # Even so, not every program forks during its first call.
    for _ in range(5):
        subprocess.run(command, check=True, timeout=120)


def test_a_study_can_be_copied_and_sent_to_another_process(tmp_path: Path) -> None:
    study = hb.Study.synthetic(tmp_path / "s.hb")
    assert copy.deepcopy(study.bundle).read_labels() == study.bundle.read_labels()
    with multiprocessing.get_context("spawn").Pool(1) as pool:
        assert pool.apply_async(hb.Study.plan, [study]).get(60) == study.plan()
