"""The made-up studies give exactly the numbers that were worked out for them by hand."""

from __future__ import annotations

from collections import defaultdict

import pytest

import halbrand as hb
from halbrand.continuity import (
    ContinuityComparison,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)
from halbrand.demo import (
    companion_agent_cohort,
    companion_continuity_cohort,
    east_west_panel,
)
from halbrand.storage import RunBundle


def test_the_east_west_panel_has_its_known_frontier() -> None:
    panel = east_west_panel()
    opts = {
        "vocabulary": panel["vocabulary"],
        "bit_target_kind": "R",
        "min_timing_pairs": 2,
        "min_path_actions": 2,
        "scroll_burst_pause_ms": 500,
        "allowed_typing_modes": ["mouse_keyboard"],
        "allowed_pointer_modes": ["mouse_keyboard", "programmatic"],
    }
    obs_by_trial: dict[str, list[dict]] = defaultdict(list)
    for o in panel["observations"]:
        obs_by_trial[o["trial_id"]].append(o)
    labels = {lbl["trial_id"]: lbl["target"] for lbl in panel["labels"]}
    payload = [
        {"trial_id": a["trial_id"], "observations": obs_by_trial[a["trial_id"]]}
        for a in panel["assignments"]
    ]

    expected_curves = {
        ("counts_v1", 450): [0, 1, 2],
        ("counts_bit_v1", 450): [0, 1, 2],
        ("order_v1", 450): [0, 1, 2],
        ("counts_v1", 800): [0, 1, 2],
        ("counts_bit_v1", 800): [0, 0, 0],
        ("order_v1", 800): [0, 0, 0],
    }

    for (view, cutoff), exp_minima in expected_curves.items():
        extracted = hb.replay_and_extract_batch(payload, cutoff, view, options=opts)
        fmap = {item["trial_id"]: item["view"]["exact_key"] for item in extracted}
        groups: dict[str, list[tuple[str, str]]] = defaultdict(list)
        outsiders: dict[str, str] = {}
        for a in panel["assignments"]:
            tid = a["trial_id"]
            ek = fmap[tid]
            assert ek is not None
            if a["planned_role"] == "outsider":
                outsiders[tid] = ek
            else:
                groups[a["block_id"]].append((ek, labels[tid]))
        res = hb.compute_frontier(dict(groups), outsiders, allow_branch_and_bound=False)
        assert res["status"] == "exact"
        got = [pt["minimum"] for pt in res["curve"]]
        assert got == exp_minima, f"mismatch for {view}@{cutoff}: got {got}, expected {exp_minima}"


def test_a_changed_device_has_its_known_gap_and_threshold() -> None:
    cohort = companion_continuity_cohort(people_per_cohort=30, min_samples=3, shift=6)

    gap = hb.profile_threshold_gap(
        cohort["gap_genuine"],
        cohort["gap_nonmates"],
        assigned_pairs=cohort["assigned_pairs"],
        assigned_nonmates=cohort["assigned_nonmates"],
        targets=[1, 3, 9, 14, 20, 27],
    )
    assert gap["eligible_pairs"] == 27
    assert gap["eligible_nonmates"] == 54
    got_table = [
        (r["target"], r["best_lookup"], r["threshold_false_matches"], r["smallest_threshold"])
        for r in gap["comparison"]
    ]
    assert got_table == [
        (1, 0, 3, 3),
        (3, 0, 3, 3),
        (9, 3, 6, 4),
        (14, 6, 9, 6),
        (20, 12, 12, 8),
        (27, 25, 25, 10),
    ]

    def wrap(items: list[tuple[bool, int | None]]) -> list[ContinuityComparison]:
        return [
            ContinuityComparison(
                reference_id=f"p-{i // 2}",
                is_genuine=is_mate,
                state="issued" if d is not None else "insufficient",
                distance=float(d) if d is not None else None,
                consistent=None,
                overlap_count=1 if d is not None else 0,
                reason="ok" if d is not None else "sparse",
            )
            for i, (is_mate, d) in enumerate(items)
        ]

    # Even without a single false match, 27 people cannot show a rate below 5%. The interval of the
    # evaluation below ends at the same number.
    with pytest.warns(UserWarning, match="27 enrolled profiles.*interval reaches 12.8%.*72 people"):
        thresh = select_continuity_threshold(wrap(cohort["dev_familiar"]))
    assert thresh == 2.0
    familiar = evaluate_continuity_cohort(wrap(cohort["eval_familiar"]), thresh)
    shifted = evaluate_continuity_cohort(wrap(cohort["eval_shifted"]), thresh)
    assert familiar["mate"]["matches"] == 15
    assert familiar["mate"]["scored"] == 27
    assert familiar["mate"]["insufficient"] == 3
    assert familiar["nonmate"]["matches"] == 0
    assert shifted["mate"]["matches"] == 3
    assert shifted["mate"]["scored"] == 27
    assert shifted["mate"]["insufficient"] == 3
    assert familiar["false_match_rate"] == 0.0
    assert familiar["false_match_interval"][1] == pytest.approx(0.128, abs=5e-4)


def test_a_model_can_learn_the_runner_instead_of_the_agent(tmp_path) -> None:
    """Trained only on A/X and B/Y, a model learns the runner and fails once runners swap."""
    cohort = companion_agent_cohort()
    seen_pairs = ("/A/X", "/B/Y")
    kept = {
        s["trial_id"]
        for s in cohort["splits"]
        if s["role"] == "test"
        or (s["role"] in ("fit", "calibration") and s["trial_id"].endswith(seen_pairs))
    }
    toml = hb.Study.synthetic(tmp_path / "toml.hb", preset="companion").bundle.study_toml_path
    text = toml.read_text(encoding="utf-8").replace(
        "outside_candidate_test = true", "outside_candidate_test = false"
    )
    primary = next(line for line in text.splitlines() if line.startswith("primary"))
    bundle = RunBundle.init(tmp_path / "s.hb", text.replace(primary, 'primary = "counts_v1@800"'))
    for table in ("assignments", "observations", "context", "labels", "splits"):
        rows = [r for r in cohort[table] if r["trial_id"] in kept]
        getattr(bundle, f"write_{table}")(rows)
    study = hb.Study(bundle.root)

    missing = study.plan()["coverage"]["missing_slots"]
    assert len(missing) == 80
    first = {(m["block_id"], m["candidate"], m["runner"]) for m in missing[:2]}
    assert first == {("fit-00000", "A", "Y"), ("fit-00000", "B", "X")}
    with pytest.raises(ValueError, match="share no runner"):
        study.train(challenger=None)
    study.train(challenger=None, allow_negative_control=True)

    rows = study.evaluate()["models"]["logistic"]["known_predictions"]
    forced = {r["trial_id"]: r["pred_label"] for r in rows}
    familiar = {t: guess for t, guess in forced.items() if t.endswith(seen_pairs)}
    swapped = {t: guess for t, guess in forced.items() if t not in familiar}

    def correct(guesses: dict[str, str]) -> int:
        return sum(t.split("/")[1] == guess for t, guess in guesses.items())

    assert (correct(familiar), len(familiar)) == (40, 40)
    assert (correct(swapped), len(swapped)) == (0, 40)

    def changed(old: str, new: str) -> int:
        return sum(guess != forced[t.replace(old, new)] for t, guess in forced.items() if old in t)

    assert changed("/X", "/Y") == 40  # another runner, same agent
    assert changed("/A/", "/B/") == 0  # another agent, same runner


def test_the_companions_have_their_known_ceilings(tmp_path) -> None:
    study = hb.Study.synthetic(tmp_path / "companion.hb", preset="companion")
    plan = study.plan()
    assert plan["status"] == "crossed"

    audit = study.audit()
    assert audit["views"]["counts_v1@800"]["ceiling"]["best_forced_correct"] == 80
    assert audit["views"]["path_v1@800"]["ceiling"]["best_forced_correct"] == 128
    assert audit["views"]["path_v1@800"]["ceiling"]["unavoidable_errors"] == 32

    # It names half of the outsiders, which takes a looser limit than the usual 10%.
    toml = study.bundle.study_toml_path
    toml.write_text(toml.read_text() + "\n[gate]\nmax_outsider_naming_rate = 0.5\n")
    study.plan()
    study.train(estimator="cell_purity", challenger=None)
    ev = study.evaluate(model_name="cell_purity")
    sc = ev["models"]["cell_purity"]["scorecard"]
    assert sc["known"]["correct"] == 64
    assert sc["known"]["wrong"] == 16
    assert sc["outsider"]["named_wrongly"] == 20
    assert sc["outsider"]["abstain"] == 20

    # Early cutoff (450 ms) produces 80 insufficient on path_v1
    cohort = companion_agent_cohort()
    obs_by_t: dict[str, list[dict]] = defaultdict(list)
    for o in cohort["observations"]:
        obs_by_t[o["trial_id"]].append(o)
    test_ids = [s["trial_id"] for s in cohort["splits"] if s["role"] == "test"]
    early = hb.replay_and_extract_batch(
        [{"trial_id": t, "observations": obs_by_t[t]} for t in test_ids],
        450,
        "path_v1",
    )
    assert sum(1 for item in early if item["view"]["state"] == "insufficient") == 80
