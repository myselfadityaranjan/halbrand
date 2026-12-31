"""The 12 faults of docs/conformance.md, each injected into a study with a positive control."""

from __future__ import annotations

from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand._bridge import replay_bounded_queue
from halbrand.cli import main
from halbrand.demo import east_west_panel
from halbrand.storage import RunBundle
from study_factory import event, make_study, study_toml, trial

PATHS = {"A": ("read", "open"), "B": ("open", "read")}
STAGES = [("fit", 4), ("calibration", 4), ("test", 4)]
CLOSED_SET = "outside_candidate_test = false"


def design(
    *, runners: dict[str, str] | None = None, paths: dict[str, Any] = PATHS, **kwargs: Any
) -> list[dict[str, Any]]:
    """Four blocks per stage, with every agent on every runner unless told otherwise."""
    runners = runners or dict.fromkeys(paths, "XY")
    return [
        trial(f"{stage}{i}", agent, runner, kinds, split=stage, **kwargs)
        for stage, blocks in STAGES
        for i in range(blocks)
        for agent, kinds in paths.items()
        for runner in runners[agent]
    ]


def outsiders(kinds: tuple[str, ...], count: int) -> list[dict[str, Any]]:
    return [
        trial(f"fit{i}", "C", "X", kinds, split="outsider_dev", outsider=True) for i in range(count)
    ]


def curve(study: hb.Study, view: str = "order_v1@800", **request: int) -> list[int | None]:
    return [p["minimum"] for p in study.audit(**request)["views"][view]["frontier"]["curve"]]


def test_fault_01_runner_shortcut(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    confounded = make_study(tmp_path / "s.hb", design(runners={"A": "X", "B": "Y"}))
    assert main(["fit", str(confounded.root)]) == 2
    assert "share no runner" in capfd.readouterr().err
    missing = confounded.plan()["coverage"]["missing_slots"]
    assert {(m["candidate"], m["runner"]) for m in missing} == {("A", "Y"), ("B", "X")}
    assert main(["fit", str(confounded.root), "--allow-negative-control"]) == 0
    assert confounded.report()["fit"]["negative_control"] is True

    crossed = make_study(tmp_path / "ok.hb", design())
    assert crossed.train()["negative_control"] is False


def test_fault_02_related_splits(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    rows = design()
    ok = make_study(tmp_path / "ok.hb", rows)
    assert main(["plan", str(ok.root)]) == 0
    capfd.readouterr()

    for t in rows:
        if t["block"] in ("fit0", "test0"):  # one task, copied under a second name
            t["context"]["task_lineage"] = "checkout"
    cloned = make_study(tmp_path / "s.hb", rows)
    assert main(["plan", str(cloned.root)]) == 2
    error = capfd.readouterr().err
    assert "'fit0/A/X' (fit) and 'test0/A/X' (test) belong to one group" in error


def test_fault_03_future_evidence(tmp_path: Path) -> None:
    """The only event that tells A from B happens at 620 ms but arrives at 930 ms."""
    rows = design() + outsiders(("scroll",), 1)
    study = make_study(tmp_path / "s.hb", rows, views=("counts_v1",), cutoffs=(800, 1000))
    observations = []
    for a in study.bundle.read_assignments():
        tid = a["trial_id"]
        last = {"A": "open", "B": "read", "C": "scroll"}[tid.split("/")[1]]
        observations += [
            event(tid, 0, "read", 100),
            event(tid, 1, last, 930, occurred_ms=620),
        ]
    study.bundle.write_observations(observations)
    assert curve(study, "counts_v1@800")[1:] == [None] * 4
    assert curve(study, "counts_v1@1000")[1:] == [0] * 4


def test_fault_04_false_chronology(tmp_path: Path) -> None:
    rows = design(granularity="summary_only")
    ordered = make_study(tmp_path / "s.hb", rows, views=("order_v1",))
    assert ordered.audit()["views"]["order_v1@800"]["status"] == "unsupported"
    with pytest.raises(ValueError, match="summary_only"):
        ordered.train()

    counted = make_study(tmp_path / "ok.hb", rows, views=("counts_v1",))
    assert counted.audit()["views"]["counts_v1@800"]["status"] == "assessed"
    counted.train()


def test_fault_05_colliding_inputs(tmp_path: Path) -> None:
    """Each runner alone completes a task at zero cost, but never both runners at once."""

    def panel_study(name: str, runners: str) -> hb.Study:
        panel = east_west_panel()
        kept = {a["trial_id"] for a in panel["assignments"] if a["trial_id"][-1] in runners}
        extra = f"[extract]\nvocabulary = {panel['vocabulary']}"
        bundle = RunBundle.init(
            tmp_path / name, study_toml(views=("counts_v1",), cutoffs=(450,), extra=extra)
        )
        for table in ("assignments", "observations", "context", "labels"):
            rows = [r for r in panel[table] if r["trial_id"] in kept]
            getattr(bundle, f"write_{table}")(rows)
        bundle.write_splits(
            [
                {
                    "trial_id": a["trial_id"],
                    "group_id": f"{a['block_id']}/{a['planned_role']}",
                    "role": "fit" if a["planned_role"] == "known" else "outsider_dev",
                }
                for a in panel["assignments"]
                if a["trial_id"] in kept
            ]
        )
        return hb.Study(bundle.root)

    for runner in "XY":
        assert curve(panel_study(f"{runner}.hb", runner), "counts_v1@450")[1] == 0
    both = panel_study("both.hb", "XY")
    assert curve(both, "counts_v1@450")[1] == 1
    assert both.audit()["recommendation"]["status"] == "no_listed_view_passes"

    # Two outsiders look like A in both tasks. Finishing both tasks names them once each.
    shared = make_study(tmp_path / "shared.hb", design() + outsiders(PATHS["A"], 2))
    assert curve(shared) == [0, 2, 2, 2, 2]


def test_fault_06_absent_candidate(tmp_path: Path) -> None:
    outside = outsiders(PATHS["A"], 3)
    # With 1 of 8 seeds, shuffled names look just like the agents of so few runs.
    counted = make_study(tmp_path / "counted.hb", design() + outside, extra="seed = 7")
    assert counted.audit(budget=2)["recommendation"]["status"] == "no_listed_view_passes"
    assert counted.audit(budget=3)["recommendation"]["status"] == "test_on_fresh_data"

    twins = design(paths={"A": PATHS["A"], "B": PATHS["A"]})
    same = make_study(tmp_path / "same.hb", twins + outside)
    points = same.audit()["views"]["order_v1@800"]["frontier"]["curve"]
    assert [p["status"] for p in points] == ["exact"] + ["impossible"] * 4

    stopped = make_study(
        tmp_path / "stopped.hb",
        design() + outside,
        extra="[audit]\nsolver_width_cap = 0\nsolver_time_limit_s = 0",
    )
    report = stopped.audit(target=2)
    assert report["views"]["order_v1@800"]["frontier"]["curve"][2]["status"] == "unresolved"
    assert report["recommendation"]["status"] == "unresolved"


def test_fault_07_no_names_issued(tmp_path: Path) -> None:
    rows = design()
    without_calibration = [t for t in rows if t["split"] != "calibration"]
    silent = make_study(tmp_path / "s.hb", without_calibration, extra=CLOSED_SET)
    silent.train(challenger=None)
    known = silent.evaluate()["models"]["logistic"]["scorecard"]["known"]
    assert (known["coverage"], known["selective_error"]) == (0.0, None)
    assert known["passes_coverage_gate"] is False

    speaking = make_study(tmp_path / "ok.hb", rows, extra=CLOSED_SET)
    speaking.train(challenger=None)
    known = speaking.evaluate()["models"]["logistic"]["scorecard"]["known"]
    assert (known["coverage"], known["selective_error"]) == (1.0, 0.0)
    assert known["passes_coverage_gate"] is True


def test_fault_08_changed_device(tmp_path: Path) -> None:
    """On a new device agent A behaves like B, and one trial there leaves no evidence."""
    rows = design()
    for t in rows:
        if t["block"] in ("test2", "test3"):
            t["context"]["platform"] = "tablet"
            t["kinds"] = list(PATHS["B"])
    rows[-1]["kinds"] = []
    study = make_study(tmp_path / "s.hb", rows, extra=CLOSED_SET)
    fit = study.train(challenger=None)["models"]["logistic"]
    before = study.bundle.read_model("logistic")
    result = study.evaluate()["models"]["logistic"]

    assert result["gate"] == fit["gate"]
    assert study.bundle.read_model("logistic") == before
    familiar, tablet = (result["slices"]["platform"][name] for name in ("", "tablet"))
    assert familiar == {
        "seen_in_fit": True,
        "seen_in_calibration": True,
        "groups": 2,
        "known": {"assigned": 8, "correct": 8, "wrong": 0, "silent": 0, "unlabelled": 0},
        "outsiders": {"assigned": 0, "named": 0},
    }
    assert tablet == {
        "seen_in_fit": False,
        "seen_in_calibration": False,
        "groups": 2,
        "known": {"assigned": 8, "correct": 3, "wrong": 4, "silent": 1, "unlabelled": 0},
        "outsiders": {"assigned": 0, "named": 0},
    }
    assert "platform = tablet" in str(study.report(as_markdown=True))
    assert "runner" in result["slices"]
    assert "condition" not in result["slices"]  # one value only: nothing to compare


def test_fault_09_dropped_attempts(tmp_path: Path) -> None:
    rows = design()
    for t in rows:
        if t["trial_id"] in ("fit0/A/X", "test0/A/X"):
            t.update(status="timed_out", kinds=[])
    study = make_study(tmp_path / "s.hb", rows, extra=CLOSED_SET)
    assert study.plan()["assigned_trials"] == len(rows)
    assert [m["block_id"] for m in study.plan()["coverage"]["missing_slots"]] == ["fit0"]

    evidence = study.audit()["views"]["order_v1@800"]["evidence"]
    assert evidence["incomplete_blocks"] == {"fit0": ["timed_out:fit0/A/X"]}
    study.train(challenger=None)
    result = study.evaluate()["models"]["logistic"]
    assert result["scorecard"]["known"]["assigned"] == 16
    assert result["scorecard"]["known"]["correct"] == 15
    dropped = next(p for p in result["known_predictions"] if p["trial_id"] == "test0/A/X")
    assert (dropped["state"], dropped["reason"]) == ("insufficient", "timed_out")


def test_fault_10_model_mismatch(tmp_path: Path) -> None:
    """The same two counts in the other order have the same shape and must still be refused."""

    def counting(name: str, vocabulary: str) -> hb.Study:
        extra = f"{CLOSED_SET}\n[extract]\nvocabulary = [{vocabulary}]"
        paths = {"A": ("read", "read", "open"), "B": ("read", "open", "open")}
        study = make_study(tmp_path / name, design(paths=paths), views=("counts_v1",), extra=extra)
        study.train(challenger=None)
        return study

    study = counting("s.hb", '"read", "open"')
    same_order = counting("same.hb", '"read", "open"').bundle.read_model("logistic")
    other_order = counting("other.hb", '"open", "read"').bundle.read_model("logistic")

    sources = study.bundle.read_ledger()["graph"]["nodes"]["model/logistic"]["parents"]
    study.bundle.write_model("logistic", same_order, sources=sources)
    assert study.evaluate()["models"]["logistic"]["scorecard"]["known"]["correct"] == 16
    study.bundle.write_model("logistic", other_order, sources=sources)
    with pytest.raises(ValueError, match="not the model that report/fit.json describes"):
        study.evaluate()


def test_fault_11_runtime_overload(tmp_path: Path) -> None:
    """A recorder with room for one event loses the second one and says so."""

    def recorded(name: str, capacity: int) -> hb.Study:
        rows = design()
        for t in rows:
            if t["trial_id"] in ("fit0/A/X", "test0/A/X"):
                sent = [event(t["trial_id"], i, k, 100 + 100 * i) for i, k in enumerate(t["kinds"])]
                queue = replay_bounded_queue(t["trial_id"], sent, capacity, 800)["ingestion"]
                t["kinds"] = t["kinds"][:capacity]
                t["assignment"]["dropped_events"] = queue["dropped_count"]
        return make_study(tmp_path / name, rows, views=("counts_v1",), extra=CLOSED_SET)

    overloaded = recorded("s.hb", capacity=1)
    evidence = overloaded.audit()["views"]["counts_v1@800"]["evidence"]
    assert evidence["incomplete_blocks"] == {"fit0": ["dropped_1_events:fit0/A/X"]}
    fit = overloaded.train(challenger=None)["models"]["logistic"]
    assert fit["fit_trials_unusable"] == 1
    predictions = overloaded.evaluate()["models"]["logistic"]["known_predictions"]
    lossy = next(p for p in predictions if p["trial_id"] == "test0/A/X")
    assert (lossy["state"], lossy["reason"]) == ("degraded", "dropped_1_events")

    roomy = recorded("ok.hb", capacity=2)
    assert roomy.audit()["views"]["counts_v1@800"]["evidence"]["incomplete_blocks"] == {}


def test_fault_12_withdrawal(tmp_path: Path, capfd: pytest.CaptureFixture[str]) -> None:
    rows = design(participant_id="person-1")
    for t in rows:
        if t["block"] == "fit3":
            t["assignment"] = {"participant_id": "person-2"}
    study = make_study(tmp_path / "s.hb", rows, extra=CLOSED_SET)
    path = str(study.root)
    assert main(["fit", path]) == main(["test", path]) == 0
    capfd.readouterr()

    command = ["withdraw", path, "person-2", "--reason", "asked", "--delete", "--json"]
    assert main(command) == 0
    assert '"model/logistic"' in capfd.readouterr().out
    assert main(["test", path]) == 2
    assert not any(o["trial_id"].startswith("fit3") for o in study.bundle.read_observations())

    assert main(["fit", path]) == main(["test", path]) == 0
    parents = study.bundle.read_ledger()["graph"]["nodes"]["model/logistic"]["parents"]
    assert parents and not any(t.startswith("fit3") for t in parents)
