"""Every study.toml setting must do what it says or be rejected."""

from __future__ import annotations

import re
from collections import defaultdict
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand.storage import RunBundle
from study_factory import event, make_study, study_toml, trial

PATHS = {"A": ("read", "open"), "B": ("open", "read"), "C": ("read", "read")}


def crossed(
    blocks: list[tuple[str, str]], factors: Any = lambda block, agent, runner: {}
) -> list[dict[str, Any]]:
    """Agents A and B on runners X and Y, in each (block, split)."""
    return [
        trial(b, agent, runner, PATHS[agent], split=split, context=factors(b, agent, runner))
        for b, split in blocks
        for agent in "AB"
        for runner in "XY"
    ]


FIT = [(f"b{i}", "fit") for i in range(4)]


# --- Rejected outright -------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("extra", "message"),
    [
        ("group_bye = ['runner']", "group_bye"),
        ("[audti]\nmin_complete_blocks = 3", "audti"),
        ("[audit]\nmin_complete_block = 3", "min_complete_block"),
        ("[privacy]\nretention = 30", "retention"),
        ("[privacy]\nallow_network_features = true", "allow_network_features"),
        ("[continuity]\nmin_samples = 3", "continuity"),
        ("group_by = ['runner', 'runner']", "group_by.*twice"),
        ("vary = ['runner', 'runner']", "vary.*twice"),
        ("vary = ['']", r"vary\[0\] must be one line"),
    ],
)
def test_settings_that_cannot_work_are_rejected(extra: str, message: str) -> None:
    with pytest.raises(ValueError, match=message):
        hb.parse_study_toml(study_toml(extra=extra))


RUNS = [{"block_id": "task-1", "candidate": "A", "runner": "x"}]
GAP: dict[str, Any] = {"assigned_pairs": 1, "assigned_nonmates": 1, "targets": [1]}


@pytest.mark.parametrize(
    ("call", "message"),
    [
        (lambda: hb.analyze_coverage(RUNS, ["A", "B"], ["x"], unit_cost=0), "unit_cost must be"),
        (lambda: hb.analyze_coverage(RUNS, ["A", "B"], ["x"], unit_cost=-2), "unit_cost must be"),
        (
            lambda: hb.analyze_coverage(RUNS, ["A", "B", "B"], ["x"]),
            r"candidates\[2\] is listed twice",
        ),
        (
            lambda: hb.analyze_coverage(RUNS, ["A", "B"], ["x", ""]),
            r"runners\[1\] must be one line",
        ),
        (lambda: hb.analyze_coverage(RUNS, ["A", "\u200b"], ["x"]), "some of them visible"),
        (lambda: hb.assign_grouped_splits([("run-1", "")]), "has an empty name"),
        (lambda: hb.profile_threshold_gap({"a": [-1]}, {"b": 2}, **GAP), "cannot be negative"),
        (lambda: hb.profile_threshold_gap({"a": []}, {"b": 2}, **GAP), "'a' has no distance"),
        (
            lambda: hb.profile_threshold_gap({"a": [1], "c": [1]}, {"b": 2}, **GAP),
            "assigned_pairs is 1, but 2 of them",
        ),
    ],
)
def test_functions_refuse_what_makes_no_sense(call: Any, message: str) -> None:
    with pytest.raises(ValueError, match=message):
        call()


ODD = "\x1b[2J"


@pytest.mark.parametrize(
    "call",
    [
        lambda: hb.assign_grouped_splits([(ODD, "g"), (ODD, "h")]),
        lambda: hb.verify_disjoint_splits(2 * [{"trial_id": ODD, "group_id": "g", "role": "fit"}]),
        lambda: hb.compute_frontier({"g": [("a", "k")]}, {"o": "k"}, incomplete_groups=[ODD]),
        lambda: hb.compute_frontier({ODD: []}, {"o": "k"}),
        lambda: hb.zero_budget_intersection({"g": [("a", "k")]}, {}, incomplete_groups=[ODD]),
        lambda: hb.parse_study_toml(study_toml(extra='"\\u001b[2J" = 1')),
        lambda: hb.descriptor_for_view(ODD),
        lambda: hb.extract_features([], [ODD], [500]),
    ],
)
def test_errors_show_hidden_characters_of_names_as_codes(call: Any) -> None:
    with pytest.raises(ValueError) as refused:
        call()
    assert ODD not in str(refused.value)
    assert r"\u{1b}[2J" in str(refused.value)


def test_claim_must_match_the_recipe() -> None:
    toml = study_toml().replace('claim = "model_family"', 'claim = "enrolled_continuity"')
    with pytest.raises(ValueError, match="enrolled_continuity"):
        hb.parse_study_toml(toml)


@pytest.mark.parametrize(
    ("old", "new", "message"),
    [
        ('claim = "model_family"', 'claim = "runner"', "claim = 'runner'"),
        ('claim = "model_family"', 'claim = "operator_mode"', "claim = 'operator_mode'"),
        (
            'recipe = "agent"\nclaim = "model_family"',
            'recipe = "enrolled_continuity"\nclaim = "enrolled_continuity"',
            "directly with halbrand.continuity in Python",
        ),
        (
            'views = ["order_v1"]',
            'views = ["order_v1", "telepathy_v1"]',
            r"views\[1\] must be one of",
        ),
    ],
)
def test_studies_that_halbrand_cannot_run_say_so(
    tmp_path: Path, old: str, new: str, message: str
) -> None:
    assert old in study_toml()
    with pytest.raises(ValueError, match=message):
        RunBundle.init(tmp_path / "s.hb", study_toml().replace(old, new))


# --- claim -------------------------------------------------------------------------------------


def test_claim_is_stated_on_every_prediction(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", crossed([*FIT, ("t", "test")]))
    path = study.bundle.study_toml_path
    path.write_text(path.read_text().replace("model_family", "model_release"))
    study.plan()
    study.train(challenger=None)
    evaluation = study.evaluate()
    assert evaluation["claim"] == "model_release"
    predictions = evaluation["models"]["logistic"]["known_predictions"]
    assert {p["claim"] for p in predictions} == {"model_release"}
    assert "model_release" in str(study.report(as_markdown=True))


# --- vary --------------------------------------------------------------------------------------


def test_plan_checks_that_declared_factors_really_vary(tmp_path: Path) -> None:
    def factors(block: str, agent: str, runner: str) -> dict[str, Any]:
        return {
            "action_limit": 20 if block in ("b0", "b1") else 40,  # both agents see both
            "task_family": "booking",  # never changes
            "browser": "chrome" if agent == "A" else "firefox",  # moves with the agent
        }

    study = make_study(
        tmp_path / "s.hb",
        crossed(FIT, factors),
        extra='vary = ["runner", "action_limit", "task_family", "browser", "time_zone"]',
    )
    plan = study.plan()
    assert {name: f["status"] for name, f in plan["factors"].items()} == {
        "runner": "crossed",
        "action_limit": "crossed",
        "task_family": "constant",
        "browser": "not_crossed",
        "time_zone": "not_recorded",
    }
    warnings = "\n".join(plan["warnings"])
    for name in ("task_family", "browser", "time_zone"):
        assert name in warnings
    assert "action_limit" not in warnings
    # A factor that gives the agent away also shows up in the shortcut check.
    assert plan["context_shortcut_accuracy"] == 1.0


def test_extra_context_is_kept_and_other_unknown_fields_are_rejected(tmp_path: Path) -> None:
    bundle = make_study(tmp_path / "s.hb", crossed(FIT)).bundle
    row = {**bundle.read_context()[0], "action_limit": 40}
    bundle.write_context([row])
    assert bundle.read_context()[0]["action_limit"] == 40
    with pytest.raises(ValueError, match="notes.*text, number or true/false"):
        bundle.write_context([{**row, "notes": {"typed": "text"}}])
    for write, record in (
        (bundle.write_assignments, bundle.read_assignments()[0]),
        (bundle.write_observations, bundle.read_observations()[0]),
        (bundle.write_labels, bundle.read_labels()[0]),
    ):
        with pytest.raises(ValueError, match="typed_text"):
            write([{**record, "typed_text": "hello"}])


# --- group_by ----------------------------------------------------------------------------------


def by_site(block: str, agent: str, runner: str) -> dict[str, Any]:
    return {"application_family": f"site-{int(block[1:]) % 6}"}


MANY = [(f"b{i}", "") for i in range(36)]


def test_group_by_keeps_groups_in_one_split(tmp_path: Path) -> None:
    study = make_study(
        tmp_path / "s.hb",
        crossed(MANY, by_site),
        write_splits=False,
        extra='group_by = ["application_family"]',
    )
    study.plan()
    site = {c["trial_id"]: c["application_family"] for c in study.bundle.read_context()}
    roles = defaultdict(set)
    for s in study.bundle.read_splits():
        roles[site[s["trial_id"]]].add(s["role"])
    assert len(roles) == 6
    assert all(len(r) == 1 for r in roles.values())


@pytest.mark.parametrize("grouped", [False, True])
def test_supplied_splits_must_respect_group_by(tmp_path: Path, grouped: bool) -> None:
    """Two copies of one task get different block and group names, so only the lineage shows it."""
    rows = crossed([*FIT, ("clone", "test")], lambda b, a, r: {"application_family": "shop"})
    for t in rows:
        if t["block"] in ("b0", "clone"):
            t["context"]["task_lineage"] = "checkout-task"
    extra = 'group_by = ["application_family", "task_lineage"]' if grouped else ""
    study = make_study(tmp_path / "s.hb", rows, extra=extra)
    with pytest.raises(ValueError, match=r"'b0/A/X' \(fit\) and 'clone/A/X' \(test\)"):
        study.plan()


def test_group_by_must_name_recorded_context(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", crossed(FIT), extra='group_by = ["customer"]')
    with pytest.raises(ValueError, match="group_by.*customer"):
        study.plan()


def test_uncertainty_is_measured_across_groups(tmp_path: Path) -> None:
    """Twenty test tasks from two sites are two independent groups, not twenty."""
    blocks = [*FIT, *((f"b{i}", "calibration") for i in range(4, 8))]
    blocks += [(f"b{i}", "test") for i in range(8, 28)]

    def site(block: str, agent: str, runner: str) -> dict[str, Any]:
        i = int(block[1:])
        return {"application_family": f"dev-{i // 4}" if i < 8 else f"test-{i % 2}"}

    study = make_study(
        tmp_path / "s.hb",
        crossed(blocks, site),
        extra='group_by = ["application_family"]\noutside_candidate_test = false',
    )
    study.train(challenger=None)
    scorecard = study.evaluate()["models"]["logistic"]["scorecard"]
    assert scorecard["known"]["correct"] == 80
    uncertainty = scorecard["uncertainty"]
    assert uncertainty["blocks_with_answers"] == 20
    assert uncertainty["groups_with_answers"] == 2
    # No mistakes in 2 groups rules out far less than no mistakes in 20.
    assert uncertainty["zero_error_95_upper_limit"] == pytest.approx(1 - 0.05 ** (1 / 2))


# --- seed, candidates, clock and retention -----------------------------------------------------


@pytest.mark.parametrize(
    ("old", "new"),
    [("seed = 1", "seed = 2"), ("seed = 1", 'seed = 1\ngroup_by = ["application_family"]')],
)
def test_settings_behind_the_splits_cannot_change_later(tmp_path: Path, old: str, new: str) -> None:
    study = make_study(
        tmp_path / "s.hb", crossed(MANY, by_site), write_splits=False, extra="seed = 1"
    )
    study.plan()
    path = study.bundle.study_toml_path
    path.write_text(path.read_text().replace(old, new))
    with pytest.raises(ValueError, match="splits were made with.*new study"):
        study.plan()


def test_a_refused_plan_does_not_accept_the_new_settings(tmp_path: Path) -> None:
    """Coarser groups than the splits were made with would make the error limits look tighter."""
    study = make_study(
        tmp_path / "s.hb",
        crossed(MANY, by_site),
        write_splits=False,
        extra='seed = 1\ngroup_by = ["application_family"]\noutside_candidate_test = false',
    )
    study.train(challenger=None)
    path = study.bundle.study_toml_path
    text = path.read_text()
    path.write_text(text.replace("application_family", "task_lineage"))
    with pytest.raises(ValueError, match="splits were made with"):
        study.plan()
    with pytest.raises(ValueError, match="study.toml has changed"):
        study.evaluate()
    path.write_text(text)
    study.evaluate()


def test_grouping_is_frozen_once_a_model_is_trained(tmp_path: Path) -> None:
    """Supplied splits can allow several groupings, but the error limits depend on the choice."""
    blocks = [*FIT, *((f"c{i}", "calibration") for i in range(4)), ("t0", "test")]
    study = make_study(
        tmp_path / "s.hb",
        crossed(blocks, lambda b, a, r: {"application_family": f"site-{b}"}),
        extra="outside_candidate_test = false",
    )
    study.train(challenger=None)
    path = study.bundle.study_toml_path
    path.write_text(path.read_text() + '\ngroup_by = ["application_family"]\n')
    study.plan()
    with pytest.raises(ValueError, match="group_by in study.toml changed since training"):
        study.evaluate()


def test_different_groups_never_share_a_name(tmp_path: Path) -> None:
    """The two sites differ, although joining their values with a bar gives the same text."""
    sites = {"b0": ("shop|eu", "web"), "t0": ("shop", "eu|web")}
    rows = crossed(
        [("b0", "fit"), ("t0", "test")],
        lambda b, a, r: dict(zip(("application_family", "platform"), sites[b], strict=True)),
    )
    extra = 'group_by = ["application_family", "platform"]'
    make_study(tmp_path / "s.hb", rows, extra=extra).plan()


def test_known_trials_must_be_listed_candidates(tmp_path: Path) -> None:
    rows = [*crossed(FIT), trial("b0", "Z", "X", PATHS["A"])]
    study = make_study(tmp_path / "s.hb", rows)
    with pytest.raises(ValueError, match="target is not in candidates.*'b0/Z/X'"):
        study.plan()


def test_device_times_need_a_server_clock(tmp_path: Path) -> None:
    bundle = make_study(tmp_path / "s.hb", crossed(FIT)).bundle
    device = event("b0/A/X", 0, "read", 100, clock_domain="device_monotonic")
    with pytest.raises(ValueError, match="device_monotonic.*mapped_cross_clock"):
        bundle.write_observations([device])
    bundle.write_observations([{**device, "clock_domain": "mapped_cross_clock"}])


def test_retention_period_is_checked(tmp_path: Path) -> None:
    study = make_study(tmp_path / "s.hb", crossed(FIT), extra="[privacy]\nretention_days = 30")
    assert not any("retention" in w for w in study.plan()["warnings"])
    manifest = study.bundle.read_manifest()
    study.bundle.write_manifest({**manifest, "created_at": "2020-01-01T00:00:00+00:00"})
    warnings = study.plan()["warnings"]
    assert any("retention period of 30 days" in w for w in warnings)


# --- No field is forgotten ---------------------------------------------------------------------


def test_every_setting_is_read_somewhere() -> None:
    """A new study.toml field must be used, not only parsed."""
    cfg = hb.parse_study_toml(study_toml())
    fields = set(cfg) | {k for table in cfg.values() if isinstance(table, dict) for k in table}
    # These have only one accepted value.
    fields -= {"version", "allow_network_features", "forbid_raw_content", "continuity"}
    # Another way to write cutoffs_ms, which both `cutoffs` and `in_steps` look at.
    fields -= {"cutoffs_steps"}
    crates = Path(__file__).parents[1] / "crates"
    used_in = [p for p in crates.glob("*/src/**/*.rs") if "halbrand-anor" not in p.parts]
    source = "\n".join(p.read_text(encoding="utf-8") for p in used_in)
    unused = {field for field in fields if not re.search(rf"\.{field}\b", source)}
    assert unused == set()
