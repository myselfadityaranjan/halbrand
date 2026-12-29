"""Naming needs calibration evidence, unfamiliar test agents, and honest error limits."""

from __future__ import annotations

from collections import defaultdict
from pathlib import Path
from typing import Any

import numpy as np
import pytest

import halbrand as hb
from halbrand.hollin import Margins, OpenSetGate, ScoringBatch, compute_agent_scorecard
from study_factory import make_study, trial

SPLITS = {"fit": 6, "selection": 3, "calibration": 6, "test": 4}
KNOWN = {"A": ("read", "open"), "B": ("open", "read")}
FAR = ("wait", "wait", "wait", "wait")
CLOSED_SET = {"extra": "outside_candidate_test = false"}


def known(splits: dict[str, int] = SPLITS, **kinds: tuple[str, ...]) -> list[dict[str, Any]]:
    """Crossed blocks that any model can separate. `kinds` overrides agent A in one split."""
    rows = []
    for split, count in splits.items():
        for i in range(count):
            for agent, path in KNOWN.items():
                for runner in ("X", "Y"):
                    use = kinds.get(split, path) if agent == "A" else path
                    rows.append(trial(f"{split}-{i}", agent, runner, use, split=split))
    return rows


def outsiders(split: str, agent: str, kinds: tuple[str, ...], n: int = 10) -> list[dict[str, Any]]:
    return [
        trial(f"{split}-o{i}", agent, "X", kinds, split=split, outsider=True) for i in range(n)
    ]


def fit_and_test(root: Path, rows: list[dict[str, Any]], **toml: Any) -> tuple[dict, dict]:
    study = make_study(root, rows, views=("path_v1",), **toml)
    fit = study.train(estimator="logistic", challenger=None)
    return fit["models"]["logistic"]["gate"], study.evaluate()["models"]["logistic"]


# --- The rejection gate ------------------------------------------------------------------


def test_gate_stays_closed_when_outsiders_look_like_a_known_agent(tmp_path: Path) -> None:
    rows = known() + outsiders("outsider_calibration", "C", KNOWN["A"])
    rows += outsiders("outsider_test", "D", KNOWN["A"])
    gate, result = fit_and_test(tmp_path / "s.hb", rows)
    assert gate["status"] == "no_threshold_met_outsider_limit"
    assert result["scorecard"]["outsider"]["named_wrongly"] == 0
    assert result["scorecard"]["known"]["issued"] == 0
    assert {p["reason"] for p in result["known_predictions"]} == {f"gate_closed:{gate['status']}"}


def test_gate_opens_when_calibration_supports_it(tmp_path: Path) -> None:
    rows = known() + outsiders("outsider_calibration", "C", FAR)
    gate, result = fit_and_test(tmp_path / "s.hb", rows + outsiders("outsider_test", "D", FAR))
    assert gate["status"] == "open"
    assert gate["calibration"]["outsiders_named"] == 0
    assert result["scorecard"]["known"]["correct"] == 16
    assert result["scorecard"]["outsider"]["named_wrongly"] == 0


def test_gate_stays_closed_without_calibration_trials(tmp_path: Path) -> None:
    """Selection trials choose between models; they must not stand in for calibration."""
    splits = {k: n for k, n in SPLITS.items() if k != "calibration"}
    rows = known(splits) + outsiders("outsider_calibration", "C", FAR)
    gate, result = fit_and_test(tmp_path / "s.hb", rows)
    assert gate["status"] == "no_calibration_trials"
    assert result["scorecard"]["known"]["issued"] == 0


@pytest.mark.parametrize("dev_outsiders", [0, 10])
def test_gate_needs_calibration_outsiders_by_default(tmp_path: Path, dev_outsiders: int) -> None:
    rows = known() + outsiders("outsider_dev", "C", FAR, n=dev_outsiders)
    gate, result = fit_and_test(tmp_path / "s.hb", rows)
    assert gate["status"] == "no_calibration_outsiders"
    assert result["scorecard"]["known"]["issued"] == 0


def test_too_few_calibration_outsiders_is_reported(tmp_path: Path) -> None:
    for n, warned in ((9, True), (10, False)):
        rows = known() + outsiders("outsider_calibration", "C", FAR, n=n)
        study = make_study(tmp_path / f"{n}.hb", rows, views=("path_v1",))
        warnings = study.train(challenger=None)["warnings"]
        assert any("use at least 10" in w for w in warnings) is warned


def test_closed_set_study_calibrates_on_known_agents(tmp_path: Path) -> None:
    gate, result = fit_and_test(tmp_path / "s.hb", known(), **CLOSED_SET)
    assert gate["status"] == "open"
    assert result["scorecard"]["known"]["correct"] == 16


def test_gate_stays_closed_when_names_are_mostly_wrong(tmp_path: Path) -> None:
    gate, _ = fit_and_test(tmp_path / "s.hb", known(), **CLOSED_SET)
    assert gate["status"] == "open"
    swapped = known()
    for row in swapped:
        if row["split"] == "calibration":
            row["kinds"] = list(KNOWN["B" if row["agent"] == "A" else "A"])
    gate, _ = fit_and_test(tmp_path / "swapped.hb", swapped, **CLOSED_SET)
    assert gate["status"] == "no_threshold_beats_silence"


def test_outsider_limit_comes_from_study_toml(tmp_path: Path) -> None:
    mixed = outsiders("outsider_calibration", "C", FAR, n=8)
    mixed += [
        trial(f"near-{i}", "C", "X", KNOWN["A"], split="outsider_calibration", outsider=True)
        for i in range(2)
    ]
    strict, _ = fit_and_test(tmp_path / "strict.hb", known() + mixed)
    assert strict["status"] == "no_threshold_met_outsider_limit"
    loose, _ = fit_and_test(
        tmp_path / "loose.hb", known() + mixed, extra="[gate]\nmax_outsider_naming_rate = 0.2"
    )
    assert loose["status"] == "open"
    assert loose["calibration"]["outsiders_named"] == 2


@pytest.mark.parametrize("bad", ["max_outsider_naming_rate = 1.5", "max_outsiders = 0.1"])
def test_bad_gate_settings_are_rejected(tmp_path: Path, bad: str) -> None:
    with pytest.raises(ValueError, match="max_outsider"):
        make_study(tmp_path / "s.hb", known(), extra=f"[gate]\n{bad}")


def test_calibrated_gate_never_exceeds_its_own_limit() -> None:
    """What `calibrate` counts as named must be exactly what `decide` then names."""
    rng = np.random.default_rng(111)
    opened = 0
    for _ in range(300):
        n_out, n_known = int(rng.integers(1, 30)), int(rng.integers(2, 30))
        labels = [str(x) for x in rng.choice(["A", "B"], n_known)]
        near = np.array([[0.9, 0.1] if x == "A" else [0.1, 0.9] for x in labels])
        noise = rng.uniform(0, 0.4, (n_known, 1)) * np.array([[1, -1]])
        cal = Margins(["A", "B"], np.clip(near - noise * np.sign(near - 0.5), 0, 1))
        top = rng.uniform(0.5, 1, n_out)
        out = Margins(["A", "B"], np.stack([top, 1 - top], axis=1))
        cal_x, out_x = rng.normal(0, 1, (n_known, 3)), rng.normal(0, 3, (n_out, 3))
        states = [str(s) for s in rng.choice(["issued", "issued", "degraded"], n_out)]
        gate = OpenSetGate().fit_ood_reference(cal_x)
        gate.calibrate(cal, cal_x, labels, outsider_margins=out, outsider_x=out_x)
        batch = ScoringBatch(
            values=out_x,
            validity_mask=np.ones_like(out_x, dtype=bool),
            feature_names=["a", "b", "c"],
            units=["count"] * 3,
            exact_keys=[None] * n_out,
            states=states,
            view_name="path_v1",
            view_revision="test",
            cutoff_ms=800,
        )
        named = sum(d["state"] == "issued" for d in gate.decide(batch, out, out_x))
        assert named <= 0.10 * n_out
        opened += gate.status == "open"
    assert 50 < opened < 300


def test_selection_trials_choose_the_model_but_not_the_threshold(tmp_path: Path) -> None:
    gates, picks = [], []
    for name, override in (("same", {}), ("moved", {"selection": KNOWN["B"]})):
        study = make_study(
            tmp_path / f"{name}.hb", known(**override), views=("path_v1",), **CLOSED_SET
        )
        fit = study.train(estimator="logistic", challenger="cell_purity")
        gates.append(fit["models"]["logistic"]["gate"])
        picks.append(fit["selection"]["logistic"])
        assert fit["selected_model"] == "logistic"
        assert study.evaluate()["selected_model"] == "logistic"
    assert gates[0] == gates[1]
    assert picks == [{"correct": 12, "wrong": 0}, {"correct": 6, "wrong": 6}]


def test_unusable_trials_are_not_trained_on(tmp_path: Path) -> None:
    rows = known()
    rows += [trial(f"bad-{i}", "A", "X", KNOWN["B"], status="failed") for i in range(30)]
    rows += [trial(f"empty-{i}", "A", "X", ()) for i in range(30)]
    study = make_study(tmp_path / "s.hb", rows, views=("path_v1",), **CLOSED_SET)
    model = study.train(challenger=None, allow_negative_control=True)["models"]["logistic"]
    assert (model["fit_trials"], model["fit_trials_unusable"]) == (24, 60)
    assert study.evaluate()["models"]["logistic"]["scorecard"]["known"]["correct"] == 16


def test_scores_are_not_presented_as_calibrated() -> None:
    gate = OpenSetGate().fit_ood_reference(np.zeros((2, 1)))
    margins = Margins(["A", "B"], np.array([[0.9, 0.1]]), "uncalibrated_probability")
    batch = ScoringBatch(
        np.zeros((1, 1)), np.ones((1, 1), bool), ["a"], ["count"], [None], ["issued"], "v", "r", 1
    )
    assert gate.decide(batch, margins, np.zeros((1, 1)))[0]["calibrated_score"] is None


# --- Outsiders split by agent --------------------------------------------------------------


def split_study(root: Path, agents: list[str]) -> tuple[hb.Study, dict[str, set[str]]]:
    rows = []
    for i in range(30):
        rows += [trial(f"t{i}", a, r, KNOWN[a]) for a in KNOWN for r in ("X", "Y")]
        rows += [trial(f"t{i}", a, "X", FAR, outsider=True) for a in agents]
    study = make_study(root, rows, write_splits=False)
    study.plan()
    roles: dict[str, set[str]] = defaultdict(set)
    for s in study.bundle.read_splits():
        _, agent, _ = s["trial_id"].split("/")
        if agent in agents and s["excluded_reason"] is None:
            roles[agent].add(s["role"])
    return study, roles


def test_three_outsider_agents_each_get_one_split(tmp_path: Path) -> None:
    study, roles = split_study(tmp_path / "s.hb", ["C", "D", "E"])
    assert sorted(min(r) for r in roles.values()) == [
        "outsider_calibration",
        "outsider_dev",
        "outsider_test",
    ]
    assert all(len(r) == 1 for r in roles.values())
    assert study.plan()["outsiders"]["agents"] == 3
    # Outsiders also stay on the tasks of their own split.
    task_role = {}
    for s in study.bundle.read_splits():
        if s["excluded_reason"] is None:
            side = s["role"].removeprefix("outsider_").replace("dev", "fit")
            side = side.replace("selection", "fit")
            assert task_role.setdefault(s["group_id"].removesuffix("::outsider"), side) == side


def test_two_outsider_agents_keep_one_unseen_for_the_test(tmp_path: Path) -> None:
    study, roles = split_study(tmp_path / "s.hb", ["C", "D"])
    assert sorted(map(sorted, roles.values())) == [
        ["outsider_calibration", "outsider_dev"],
        ["outsider_test"],
    ]
    assert any("2 outsider agents" in w for w in study.plan()["warnings"])


def test_one_outsider_agent_is_never_called_unfamiliar(tmp_path: Path) -> None:
    study, roles = split_study(tmp_path / "s.hb", ["C"])
    assert roles["C"] == {"outsider_dev", "outsider_calibration"}
    assert any("1 outsider agent" in w for w in study.plan()["warnings"])
    study.train(challenger=None)
    outsider = study.evaluate()["models"]["logistic"]["scorecard"]["outsider"]
    assert outsider["assigned"] == 0
    assert outsider["naming_rate_assigned"] is None


def test_supplied_splits_that_reuse_an_outsider_are_reported(tmp_path: Path) -> None:
    rows = known() + outsiders("outsider_calibration", "C", FAR)
    study = make_study(tmp_path / "s.hb", rows + outsiders("outsider_test", "C", FAR))
    assert any("C" in w and "not new" in w for w in study.plan()["warnings"])


def test_demos_exercise_every_stage(tmp_path: Path) -> None:
    for preset in ("companion", "nine_agents"):
        study = hb.Study.synthetic(tmp_path / f"{preset}.hb", preset=preset)
        plan, audit = study.plan(), study.audit()
        assert plan["status"] == "crossed"
        assert plan["warnings"] == []
        assert audit["recommendation"]["status"] != "outsiders_not_assessed"
        assert study.train()["models"]["logistic"]["calibration_trials"] > 0
        assert study.evaluate()["models"]["logistic"]["scorecard"]["outsider"]["assigned"] > 0


# --- Statistics ------------------------------------------------------------------------


def scored(n: int, state: str, *, blocks: str) -> list[dict[str, Any]]:
    return [
        {
            "trial_id": f"{blocks}{i}",
            "block_id": f"{blocks}{i}",
            "true_label": "A",
            "runner": "X",
            "state": state,
            "pred_label": "A" if state == "issued" else None,
            "raw_score": 0.9,
        }
        for i in range(n)
    ]


def test_error_limit_counts_only_blocks_with_answers() -> None:
    silent = compute_agent_scorecard(scored(600, "abstain", blocks="s"))["uncertainty"]
    assert silent["zero_error_95_upper_limit"] is None
    rows = scored(600, "abstain", blocks="s") + scored(27, "issued", blocks="a")
    mixed = compute_agent_scorecard(rows)["uncertainty"]
    assert mixed["blocks_with_answers"] == 27
    assert mixed["zero_error_95_upper_limit"] == pytest.approx(hb.zero_error_upper_bound(27, 0.05))


def test_context_shortcut_is_measured_on_held_out_tasks(tmp_path: Path) -> None:
    """A label that is unique to each trial can be memorised but says nothing about new tasks."""
    unique = known()
    for i, row in enumerate(unique):
        row["context"]["platform"] = f"machine-{i}"
    plan = make_study(tmp_path / "unique.hb", unique).plan()
    assert plan["context_shortcut_chance"] == 0.5
    assert plan["context_shortcut_accuracy"] <= 0.6

    leaky = known()
    for row in leaky:
        row["context"]["platform"] = f"machine-{row['agent']}"
    assert make_study(tmp_path / "leaky.hb", leaky).plan()["context_shortcut_accuracy"] == 1.0


# --- Coverage --------------------------------------------------------------------------


def coverage(root: Path, rows: list[dict[str, Any]], **toml: Any) -> dict[str, Any]:
    return make_study(root, rows, **toml).plan()["coverage"]


def test_failed_trials_are_not_collected(tmp_path: Path) -> None:
    rows = [trial("b", a, r, KNOWN[a], status="failed") for a in KNOWN for r in ("X", "Y")]
    got = coverage(tmp_path / "s.hb", rows)
    assert got["status"] == "collect"
    assert (got["blocks"], got["complete_blocks"], got["missing_count"]) == (1, 0, 4)


def test_retry_fills_the_slot_of_a_failed_trial(tmp_path: Path) -> None:
    rows = [trial("b", a, r, KNOWN[a]) for a in KNOWN for r in ("X", "Y")]
    rows.append(trial("b", "A", "X", (), status="timed_out", trial_id="b/A/X/first-try"))
    assert coverage(tmp_path / "s.hb", rows)["status"] == "crossed"


@pytest.mark.parametrize(
    ("slots", "status"),
    [
        ({"A": "WX", "B": "YZ"}, "confounded_no_overlap"),
        ({"A": "X", "B": "XY"}, "collect"),
        ({"A": "W", "B": "WX", "C": "XY", "D": "Y"}, "collect"),
        ({"A": "WX", "B": "WX", "C": "YZ", "D": "YZ"}, "confounded_no_overlap"),
    ],
    ids=["two-runners-each-none-shared", "one-shared", "linked-in-a-chain", "two-islands"],
)
def test_confounding_means_no_shared_runner(
    tmp_path: Path, slots: dict[str, str], status: str
) -> None:
    rows = [trial("b", a, r, ("read", "open")) for a, runners in slots.items() for r in runners]
    assert coverage(tmp_path / "s.hb", rows, candidates=tuple(slots))["status"] == status


def test_plan_gives_the_same_answer_twice(tmp_path: Path) -> None:
    rows = [trial(f"t{i}", a, r, KNOWN[a]) for i in range(9) for a in KNOWN for r in ("X", "Y")]
    study = make_study(tmp_path / "s.hb", rows, write_splits=False)
    assert study.plan() == study.plan()


def test_training_needs_shared_runners_not_a_perfect_design(tmp_path: Path) -> None:
    def design(name: str, runners: dict[str, str]) -> hb.Study:
        paths = {"A": ("read", "open"), "B": ("open", "read")}
        rows = [
            trial(f"b{i}", agent, runner, paths[agent], split=split)
            for i, split in enumerate(["fit", "fit", "test"])
            for agent, used in runners.items()
            for runner in used
        ]
        return make_study(tmp_path / name, rows)

    gap = design("gap.hb", {"A": "X", "B": "XY"}).train(challenger=None)
    assert gap["negative_control"] is False
    assert "2 planned trials are missing" in gap["warnings"][0]

    confounded = design("confounded.hb", {"A": "X", "B": "Y"})
    with pytest.raises(ValueError, match="share no runner"):
        confounded.train()
    assert confounded.train(challenger=None, allow_negative_control=True)["negative_control"]
    assert confounded.evaluate()["negative_control"] is True
    assert "negative control" in str(confounded.report(as_markdown=True))
