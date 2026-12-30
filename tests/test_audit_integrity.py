"""The audit must describe the assigned study and the exact input a model receives."""

from __future__ import annotations

import random
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from study_factory import event, make_study, trial

PATHS = {
    ("A", "X"): ("read", "open"),
    ("B", "X"): ("open", "read"),
    ("A", "Y"): ("scroll", "open"),
    ("B", "Y"): ("wait", "open"),
}


def panel(block: str = "b1", **changes: dict[str, Any]) -> list[dict[str, Any]]:
    """One crossed block. The outsider on runner X copies agent A on runner Y."""
    rows = []
    for (agent, runner), kinds in PATHS.items():
        opts = {"kinds": kinds, **changes.get(f"{agent}{runner}", {})}
        rows.append(trial(block, agent, runner, opts.pop("kinds"), **opts))
    return rows


def outsiders(block: str = "b1") -> list[dict[str, Any]]:
    return [
        trial(block, "C", "X", ("scroll", "open"), split="outsider_dev", outsider=True),
        trial(block, "C", "Y", ("wait", "wait"), split="outsider_dev", outsider=True),
    ]


def curve(audit: dict[str, Any], view: str = "order_v1@800") -> list[int | None]:
    return [p["minimum"] for p in audit["views"][view]["frontier"]["curve"]]


# --- Incomplete blocks -------------------------------------------------------------------


@pytest.mark.parametrize(
    "fault",
    [
        {"kinds": ()},
        {"kinds": (), "status": "timed_out"},
        {"status": "failed"},
        {"labelled": False},
    ],
    ids=["no-evidence", "timed-out", "failed-with-evidence", "unlabelled"],
)
def test_incomplete_block_is_kept_but_never_credited(tmp_path: Path, fault: dict) -> None:
    full = make_study(tmp_path / "full.hb", panel() + outsiders()).audit()
    assert curve(full) == [0, 1]
    assert full["recommendation"]["status"] == "no_listed_view_passes"

    broken = make_study(tmp_path / "broken.hb", panel(AY=fault) + outsiders()).audit()
    assert curve(broken) == [0, None]
    assert broken["recommendation"]["status"] == "no_listed_view_passes"
    evidence = broken["views"]["order_v1@800"]["evidence"]
    assert list(evidence["incomplete_blocks"]) == ["b1"]
    assert evidence["blocks"] == 1


def test_unassigned_slot_makes_block_incomplete(tmp_path: Path) -> None:
    rows = panel("b1") + [r for r in panel("b2") if (r["agent"], r["runner"]) != ("A", "Y")]
    audit = make_study(tmp_path / "s.hb", rows + outsiders()).audit()
    assert curve(audit) == [0, 1, None]
    reasons = audit["views"]["order_v1@800"]["evidence"]["incomplete_blocks"]
    assert reasons == {"b2": ["slot_not_assigned:A/Y/default"]}


def test_incomplete_block_rows_still_create_conflicts(tmp_path: Path) -> None:
    """Naming a key is still wrong for a row whose own block cannot be completed."""
    b2 = panel("b2", BX={"kinds": ("read", "open")}, AY={"kinds": ()})
    audit = make_study(tmp_path / "s.hb", panel("b1") + b2 + outsiders()).audit()
    assert "read>open" in audit["views"]["order_v1@800"]["frontier"]["conflicting_keys"]
    assert curve(audit) == [0, None, None]


def test_unusable_outsider_costs_nothing_but_stays_in_the_total(tmp_path: Path) -> None:
    rows = outsiders()
    rows[0]["status"] = "timed_out"
    audit = make_study(tmp_path / "s.hb", panel() + rows).audit()
    view = audit["views"]["order_v1@800"]
    assert curve(audit) == [0, 0]
    assert view["evidence"]["outsiders_assigned"] == 2
    assert view["evidence"]["outsiders_usable"] == 1
    assert view["frontier"]["negative_rows"] == 2


# --- What the audit may claim ------------------------------------------------------------


def test_no_outsiders_is_not_assessed(tmp_path: Path) -> None:
    audit = make_study(tmp_path / "s.hb", panel()).audit()
    assert audit["recommendation"]["status"] == "outsiders_not_assessed"


def test_calibration_outsiders_are_not_borrowed(tmp_path: Path) -> None:
    rows = [{**o, "split": "outsider_calibration"} for o in outsiders()]
    audit = make_study(tmp_path / "s.hb", panel() + rows).audit()
    assert audit["dev_outsider_trials"] == 0
    assert audit["recommendation"]["status"] == "outsiders_not_assessed"


def test_unsolved_view_is_not_reported_as_failing(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def out_of_time(*args: Any, **kwargs: Any) -> dict[str, Any]:
        limits = {"enum_width_limit": 0, "time_limit_s": 0.0}
        return hb.solve_frontier(*args, **{**kwargs, **limits})

    monkeypatch.setattr("halbrand._audit.solve_frontier", out_of_time)
    audit = make_study(tmp_path / "s.hb", panel() + outsiders()).audit()
    assert audit["recommendation"]["status"] == "unresolved"
    assert audit["recommendation"]["views"] == ["order_v1@800"]


# --- One definition of model input -------------------------------------------------------


def test_bound_is_reported_for_what_each_model_sees(tmp_path: Path) -> None:
    """A single event has no transitions, so every order_v1 vector is identical."""
    rows = [
        trial("b1", "A", "X", ("read",)),
        trial("b1", "B", "X", ("open",)),
        trial("b1", "C", "X", ("wait",), split="outsider_dev", outsider=True),
    ]
    audit = make_study(tmp_path / "s.hb", rows).audit()
    view = audit["views"]["order_v1@800"]
    assert [p["minimum"] for p in view["frontier"]["curve"]] == [0, 0]
    assert [p["minimum"] for p in view["feature_vector"]["frontier"]["curve"]] == [0, None]
    rec = audit["recommendation"]
    assert rec["status"] == "test_on_fresh_data"
    assert rec["input"] == "exact_key"
    assert rec["estimators"] == ["cell_purity"]


def test_witness_keys_are_written_the_way_each_input_writes_them(tmp_path: Path) -> None:
    """Counts split trials alike as readable keys and as vectors, but the keys themselves differ."""
    rows = [
        trial("b1", "A", "X", ("read",)),
        trial("b1", "B", "X", ("open", "open")),
        trial("b2", "A", "X", ("scroll",)),
        trial("b2", "B", "X", ("scroll",)),
        trial("b1", "C", "X", ("read",), split="outsider_dev", outsider=True),
    ]
    study = make_study(tmp_path / "s.hb", rows, views=("counts_v1",))
    readable = study.audit()["views"]["counts_v1@800"]
    vector = readable["feature_vector"]
    events: dict[str, list[dict[str, Any]]] = {}
    for o in study.bundle.read_observations():
        events.setdefault(o["trial_id"], []).append(o)
    batch = [{"trial_id": t, "observations": found} for t, found in events.items()]
    views = [x["view"] for x in hb.replay_and_extract_batch(batch, 800, "counts_v1")]
    for report, field in ((readable, "exact_key"), (vector, "input_key")):
        seen = {view[field] for view in views}
        required = set(report["frontier"]["curve"][1]["required_keys"])
        assert len(required) == 2 and required <= seen
        zero = report["zero_budget_intersection"]
        assert len(zero["safe_keys"]) == 1 and set(zero["safe_keys"]) <= seen
        assert set(zero["conflicting_keys"]) <= seen
        assert len(report["ceiling"]["conflicting_keys"]) == 1
        assert set(report["ceiling"]["conflicting_keys"]) <= seen


def test_unlisted_events_do_not_make_a_view_look_impossible(tmp_path: Path) -> None:
    rows = [
        trial("b1", "A", "X", ("read", "click")),
        trial("b1", "B", "X", ("read", "click", "click")),
        trial("b1", "C", "X", ("wait",), split="outsider_dev", outsider=True),
    ]
    audit = make_study(tmp_path / "s.hb", rows, views=("counts_v1",)).audit()
    assert curve(audit, "counts_v1@800") == [0, 0]
    assert audit["recommendation"]["input"] == "feature_vector"
    vocabulary = audit["views"]["counts_v1@800"]["evidence"]["vocabulary"]
    assert vocabulary == {"listed_events": 3, "unlisted_events": 3, "unlisted_kinds": ["click"]}


def test_keys_match_the_feature_vector_on_random_traces() -> None:
    """input_key is equal exactly when the vector is, and exact_key is never coarser."""
    rng = random.Random(111)
    kinds = ["read", "open", "point", "scroll", "wait", "click", "pointer_move", "key_press"]
    trials = []
    for n in range(400):
        tid = f"t{n}"
        rows = []
        for stream in range(rng.choice([1, 1, 2])):
            seq = 0
            for i in range(rng.randint(0, 5)):
                seq += rng.choice([0, 0, 0, 1])
                kind = rng.choice(kinds)
                extra: dict[str, Any] = {"stream_id": f"s{stream}", "input_mode": "mouse_keyboard"}
                if kind == "pointer_move":
                    extra |= {"dx": 1.0, "dy": rng.choice([0.0, 0.01, 0.0100001, 2.0])}
                if kind == "scroll":
                    extra["value"] = rng.choice([1.0, -1.0])
                rows.append(event(tid, seq, kind, 100 + 40 * i + rng.randint(0, 9), **extra))
                seq += 1
        trials.append({"trial_id": tid, "observations": rows})

    for view in ("counts", "counts_bit", "path", "order", "timing", "pointer", "scroll", "typing"):
        by_input: dict[str, tuple] = {}
        by_exact: dict[str, str] = {}
        for item in hb.replay_and_extract_batch(trials, 800, f"{view}_v1"):
            got = item["view"]
            pairs = zip(got["values"], got["validity_mask"], strict=True)
            vector = tuple(v if ok else None for v, ok in pairs)
            assert by_input.setdefault(got["input_key"], vector) == vector
            if got["exact_key"] is not None:
                assert by_exact.setdefault(got["exact_key"], got["input_key"]) == got["input_key"]
        assert len(set(by_input.values())) == len(by_input), view


# --- Vocabulary and other extraction settings --------------------------------------------

BROWSER = [
    trial("b1", "A", "X", ("navigate", "click", "type")),
    trial("b1", "B", "X", ("navigate", "type", "type")),
    trial("b2", "A", "X", ("navigate", "click", "type"), split="test"),
    trial("b2", "B", "X", ("navigate", "type", "type"), split="test"),
    trial("b3", "A", "X", ("navigate", "click", "type"), split="calibration"),
    trial("b3", "B", "X", ("navigate", "type", "type"), split="calibration"),
    trial("b1", "C", "X", ("click", "click"), split="outsider_dev", outsider=True),
    trial("b3", "D", "X", ("click", "click"), split="outsider_calibration", outsider=True),
]
VOCAB = '[extract]\nvocabulary = ["navigate", "click", "type"]'


def test_vocabulary_comes_from_study_toml(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", BROWSER, views=("counts_v1",), extra=VOCAB)
    audit = study.audit()
    assert curve(audit, "counts_v1@800") == [0, 0]
    assert audit["views"]["counts_v1@800"]["evidence"]["vocabulary"]["unlisted_events"] == 0
    study.train(estimator="logistic", challenger=None)
    scored = study.evaluate()["models"]["logistic"]["scorecard"]
    assert scored["known"]["correct"] == 2


@pytest.mark.parametrize("step", ["audit", "train"])
def test_vocabulary_that_covers_nothing_is_an_error(tmp_path: Path, step: str) -> None:
    study = make_study(tmp_path / "s.hb", BROWSER, views=("counts_v1",))
    with pytest.raises(ValueError, match=r"none of the recorded events.*type.*\[extract\]"):
        getattr(study, step)()


def test_evaluate_rejects_changed_extraction_settings(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", BROWSER, views=("counts_v1",), extra=VOCAB)
    study.train(estimator="logistic", challenger=None)
    path = study.bundle.study_toml_path
    path.write_text(path.read_text().replace(VOCAB, f"{VOCAB}\nmin_path_actions = 3"))
    study.plan()
    with pytest.raises(ValueError, match="extract.min_path_actions in study.toml changed since"):
        study.evaluate()


@pytest.mark.parametrize(
    "extra",
    [
        "[extract]\nvocabulary = []",
        '[extract]\nvocabulary = ["click", "click"]',
        '[extract]\nvocabulary = ["has space"]',
        '[extract]\nvocab = ["click"]',
    ],
    ids=["empty", "duplicate", "invalid-token", "misspelled-field"],
)
def test_bad_extract_settings_are_rejected(tmp_path: Path, extra: str) -> None:
    with pytest.raises(ValueError, match="vocab"):
        make_study(tmp_path / "s.hb", BROWSER, extra=extra)


# --- Order of the recorded events ---------------------------------------------------------


def test_shuffled_and_resent_events_give_the_same_study(tmp_path: Path) -> None:
    results = []
    for name in ("clean", "messy"):
        study = make_study(tmp_path / f"{name}.hb", BROWSER, views=("path_v1",), extra=VOCAB)
        if name == "messy":
            events = study.bundle.read_observations()
            events += [{**e, "available_ms": e["available_ms"] + 5000} for e in events]
            random.Random(111).shuffle(events)
            study.bundle.write_observations(events)
        study.train(estimator="logistic", challenger=None)
        results.append((study.audit(), study.evaluate()))
    assert results[0] == results[1]


# --- Sources without event order ---------------------------------------------------------


def test_summary_only_source_blocks_order_views_in_study(tmp_path: Path) -> None:
    rows = [{**r, "context": {"source_granularity": "summary_only"}} for r in panel() + outsiders()]
    study = make_study(tmp_path / "s.hb", rows, views=("order_v1", "counts_v1"))
    audit = study.audit()
    assert audit["views"]["order_v1@800"]["status"] == "unsupported"
    assert audit["views"]["counts_v1@800"]["status"] == "assessed"
    with pytest.raises(ValueError, match="summary_only"):
        study.train(estimator="logistic", challenger=None)
