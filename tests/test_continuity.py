"""Comparing the sessions of a person as Python users do it. The Rust tests cover the arithmetic."""

import copy
import pickle
from dataclasses import asdict, replace
from pathlib import Path

import pytest

from halbrand.continuity import (
    ContinuityComparison,
    RobustContinuityComparator,
    evaluate_continuity_cohort,
    select_continuity_threshold,
)

GAP_AND_PATH = {"feature_names": ["key_gap", "path"], "units": ["milliseconds", "ratio"]}


@pytest.fixture
def comparator() -> RobustContinuityComparator:
    """Scales of 14.826 ms and 0.14826, from 25 people."""
    values = [[10 * (i % 5), 0.1 * (i % 5)] for i in range(25)]
    mask = [[True, True]] * 25
    return RobustContinuityComparator().fit_population(
        values, mask, **GAP_AND_PATH, people=range(25)
    )


def test_a_distance_and_what_it_means(comparator: RobustContinuityComparator) -> None:
    assert comparator.scales_ == pytest.approx((14.826, 0.14826))
    assert comparator.people_ == (25, 25)
    earlier = [[100.0, 0.5], [90.0, 0.4], [110.0, 0.9], [100.0, 0.5]]
    profile = comparator.enroll("p", earlier, [[True, True]] * 4, **GAP_AND_PATH)
    assert profile.feature_medians == (100.0, 0.5)
    assert (profile.sample_count, profile.units) == (4, ("milliseconds", "ratio"))

    def compare(**options):
        later = [[114.826, 0.5 + 3 * 0.14826]] * 3
        mask = [[True, True]] * 3
        return comparator.compare(profile, later, mask, is_genuine=True, **GAP_AND_PATH, **options)

    found = compare()
    assert (found.state, found.reason) == ("issued", "scored_1to1_comparison")
    assert (found.distance, found.overlap_count) == (pytest.approx(2.0), 2)
    assert found.consistent is None
    comparator.threshold_ = 1.5
    again = compare(slice_name="new phone")
    assert (again.distance, again.consistent, again.slice_name) == (
        found.distance,
        False,
        "new phone",
    )
    # A distance that is exactly the threshold still counts as the same person.
    comparator.threshold_ = found.distance
    assert compare().consistent


def test_what_the_mask_leaves_out_does_not_count(comparator: RobustContinuityComparator) -> None:
    samples = [[100.0, 0.5], [100.0, 0.5], [100.0, 0.5], [900.0, 0.9]]
    without_last = [[1, 1], [1, 1], [1, 1], [0, 0]]
    profile = comparator.enroll("p", samples, without_last, **GAP_AND_PATH)
    assert profile.feature_medians == (100.0, 0.5)
    samples = [[100.0, 0.5], [100.0, 0.5], [900.0, 0.5], [900.0, 0.5]]
    mask = [[True, True], [True, True], [False, True], [False, True]]
    found = comparator.compare(profile, samples, mask, is_genuine=True, **GAP_AND_PATH)
    # Two of the four times are too few.
    assert (found.distance, found.overlap_count) == (0.0, 1)
    strict = replace(comparator, min_feature_overlap=2)
    found = strict.compare(profile, samples, mask, is_genuine=True, **GAP_AND_PATH)
    assert (found.state, found.reason, found.overlap_count) == (
        "insufficient",
        "overlap_1_below_min_2",
        1,
    )

    # Every fourth person has a time of 500 ms that does not count.
    values = [[0.0, 0.0], [10.0, 0.1], [500.0, 0.3], [20.0, 0.2]] * 6
    masks = [[True, True], [True, True], [False, True], [True, True]] * 6
    fitted = RobustContinuityComparator()
    with pytest.warns(UserWarning, match="fewer than 20 people.*: 'key_gap' from 18$"):
        fitted.fit_population(values, masks, **GAP_AND_PATH, people=range(24))
    assert fitted.scales_ == pytest.approx((14.826, 0.14826))
    assert fitted.people_ == (18, 24)


def test_input_modes_are_compared_with_themselves(comparator: RobustContinuityComparator) -> None:
    samples, mask = [[100.0, 0.5]] * 3, [[True, True]] * 3
    touch = comparator.enroll("p", samples, mask, **GAP_AND_PATH, input_mode="touch")
    mouse = comparator.enroll("p", samples, mask, **GAP_AND_PATH)
    assert (touch.input_mode, mouse.input_mode) == ("touch", "mouse_keyboard")

    def outcome(comparator, profile, mode: str) -> tuple[str, str]:
        found = comparator.compare(
            profile, samples, mask, is_genuine=True, **GAP_AND_PATH, probe_input_mode=mode
        )
        return found.state, found.reason

    issued = ("issued", "scored_1to1_comparison")
    differs = ("unsupported", "input_mode_differs_from_reference")
    assert outcome(comparator, touch, "touch") == outcome(comparator, mouse, "mouse_keyboard")
    assert outcome(comparator, touch, "touch") == issued
    assert outcome(comparator, touch, "mouse_keyboard") == differs
    assert outcome(comparator, mouse, "touch") == differs
    touch_only = replace(comparator, allowed_input_modes=("touch",))
    assert outcome(touch_only, touch, "touch") == issued
    assert outcome(touch_only, mouse, "mouse_keyboard") == (
        "unsupported",
        "unsupported_input_mode:mouse_keyboard",
    )


def test_a_comparator_can_be_kept_and_is_checked_when_used(
    comparator: RobustContinuityComparator,
) -> None:
    comparator.threshold_ = 0.25
    copies = [
        copy.deepcopy(comparator),
        pickle.loads(pickle.dumps(comparator)),
        RobustContinuityComparator(**asdict(comparator)),
    ]
    assert copies == [comparator] * 3
    samples, mask = [[100.0, 0.5]] * 3, [[True, True]] * 3
    for changed, message in [
        ({"scales_": (1.0,), "people_": (25,)}, "one scale for each of the 2 features .got 1"),
        ({"people_": (25,)}, "scales_ and people_ must have the same length"),
        ({"scales_": (1.0, 0.0)}, "scale of 'path' has to be a number above 0"),
        ({"people_": (25, 1)}, "at least 2 people .got 0.14826.* from 1"),
        ({"units_": ("milliseconds", "metres")}, "no unit 'metres'"),
        ({"min_samples": -1}, "min_samples is a whole number from 1 to .* .got -1"),
        ({"min_feature_overlap": 0}, "min_feature_overlap is a whole number from 1"),
        ({"min_samples": 2.5}, "min_samples is a whole number .* .got 2.5"),
    ]:
        with pytest.raises(ValueError, match=message):
            replace(comparator, **changed).enroll("p", samples, mask, **GAP_AND_PATH)
    # A setting that is changed later counts from then on.
    comparator.min_samples = 4
    assert comparator.enroll("p", samples, mask, **GAP_AND_PATH).feature_medians == (None, None)


def test_what_cannot_be_compared_gets_no_distance(comparator: RobustContinuityComparator) -> None:
    samples, mask = [[100.0, 0.5]] * 3, [[True, True]] * 3
    profile = comparator.enroll("p", samples, mask, **GAP_AND_PATH)

    def outcome(samples=samples, mask=mask, names=("key_gap", "path"), **changed):
        options = {**GAP_AND_PATH, "feature_names": names, **changed}
        found = comparator.compare(profile, samples, mask, is_genuine=True, **options)
        assert found.distance is None
        assert found.consistent is None
        return found.state, found.reason

    swapped = [row[::-1] for row in samples]
    assert outcome(swapped, names=("path", "key_gap"), units=["ratio", "milliseconds"]) == (
        "unsupported",
        "features_differ_from_reference",
    )
    assert outcome(units=["count", "ratio"]) == ("unsupported", "incompatible_feature_units")
    assert outcome(probe_input_mode="touch") == (
        "unsupported",
        "input_mode_differs_from_reference",
    )
    assert outcome(probe_input_mode="assisted") == (
        "unsupported",
        "unsupported_input_mode:assisted",
    )
    assert outcome(samples[:2], mask[:2]) == ("insufficient", "probe_samples_2_below_min_3")
    nothing = [[float("nan"), float("inf")]] * 3
    assert outcome(nothing) == ("insufficient", "overlap_0_below_min_1")


def test_mistakes_are_named(comparator: RobustContinuityComparator) -> None:
    row, mask = [[1.0, 0.5]] * 3, [[True, True]] * 3
    with pytest.raises(ValueError, match="call fit_population first"):
        RobustContinuityComparator().enroll("p", row, mask, **GAP_AND_PATH)
    with pytest.raises(ValueError, match="features 'path', 'key_gap', but the population has"):
        comparator.enroll(
            "p", row, mask, feature_names=["path", "key_gap"], units=["ratio", "milliseconds"]
        )
    with pytest.raises(ValueError, match="mask must have one entry for every value"):
        comparator.enroll("p", row, mask[:2], **GAP_AND_PATH)
    with pytest.raises(ValueError, match="a mask holds true and false, or 1 and 0 .got 2"):
        comparator.enroll("p", row, [[1, 2]] * 3, **GAP_AND_PATH)
    with pytest.raises(ValueError, match="a mask holds true and false.* .got None"):
        comparator.enroll("p", row, [[None, True]] * 3, **GAP_AND_PATH)
    with pytest.raises(ValueError, match="sample 1 has 1e101 for 'key_gap'"):
        comparator.enroll("p", [[1e101, 0.5]] * 3, mask, **GAP_AND_PATH)
    with pytest.raises(ValueError, match="min_samples is a whole number from 1"):
        RobustContinuityComparator(min_samples=0).fit_population(
            row, mask, **GAP_AND_PATH, people="abc"
        )
    with pytest.raises(ValueError, match="no unit 'ms'; choose one of count, milliseconds, ratio"):
        comparator.enroll("p", row, mask, feature_names=["a", "b"], units=["ms", "ratio"])
    with pytest.raises(ValueError, match="there are 2 feature names, but 1 units"):
        comparator.enroll("p", row, mask, feature_names=["a", "b"], units=["ratio"])
    with pytest.raises(ValueError, match="no input mode 'mouse'"):
        comparator.enroll("p", row, mask, **GAP_AND_PATH, input_mode="mouse")
    with pytest.raises(ValueError, match="at least 2 people"):
        RobustContinuityComparator().fit_population(row, mask, **GAP_AND_PATH, people="aaa")


def test_few_people_come_with_a_warning() -> None:
    values, mask = [[1.0, 0.5], [2.0, 0.6], [3.0, 0.7]], [[True, True]] * 3
    with pytest.warns(UserWarning, match="'key_gap' from 3, 'path' from 3") as caught:
        RobustContinuityComparator().fit_population(values, mask, **GAP_AND_PATH, people="abc")
    assert caught[0].filename == __file__


def comparison(person: int, genuine: bool, distance: float | None, state: str = "issued"):
    return ContinuityComparison(f"p{person}", genuine, state, distance, None, 1, "")


def test_a_threshold_and_what_it_does_to_other_people() -> None:
    people = range(80)
    dev = [comparison(i, True, (100 + i) / 100) for i in people]
    dev += [comparison(i, False, 1.5 if i < 4 else 4.0) for i in people]
    # Four of eighty are exactly the limit of 5%.
    threshold = select_continuity_threshold(dev)
    assert threshold == 1.79
    with pytest.warns(UserWarning, match="at most 4% of strangers match") as caught:
        assert select_continuity_threshold(dev, max_false_match_rate=0.04) == 1.49
    assert caught[0].filename == __file__
    assert select_continuity_threshold(dev[:80]) is None

    later = [comparison(i, True, 2.0 if i < 8 else 1.0) for i in people]
    later += [comparison(i, False, 9.0) for i in people]
    later.append(comparison(99, False, None, "unsupported"))
    later += [comparison(i, False, None, "insufficient") for i in (98, 99)]
    report = evaluate_continuity_cohort(iter(later), threshold)
    assert report["threshold"] == threshold
    assert report["mate"] == {
        "assigned": 80,
        "scored": 80,
        "insufficient": 0,
        "unsupported": 0,
        "matches": 72,
        "nonmatches": 8,
        "rate": 0.9,
        "people": 80,
    }
    assert (report["false_nonmatch_rate"], report["false_match_rate"]) == (0.1, 0.0)
    assert (report["nonmate"]["unsupported"], report["nonmate"]["insufficient"]) == (1, 2)
    # No false match among 80 people still leaves room for a few percent.
    assert report["false_match_interval"][0] == 0.0
    assert 0.04 < report["false_match_interval"][1] < 0.05
    assert report["warnings"] == []
    few = evaluate_continuity_cohort(later[:5] + later[80:85], threshold)
    assert few["warnings"][0].startswith("with 5 enrolled profiles, nobody can show")


def test_comparisons_made_by_hand_are_checked() -> None:
    for bad, message in [
        (comparison(1, True, None), "needs a distance"),
        (comparison(1, True, float("nan")), "a number from 0 up"),
        (comparison(1, True, 1.0, "fine"), "issued, insufficient or unsupported, not 'fine'"),
    ]:
        with pytest.raises(ValueError, match=message):
            select_continuity_threshold([bad])
        with pytest.raises(ValueError, match=message):
            evaluate_continuity_cohort([bad], 1.0)


def test_continuity_cli_and_shift_normalization(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    import json

    from halbrand import cli

    cohort = {
        "features": ["h1", "h2", "dd1", "dd2", "ud1"],
        "units": ["milliseconds"] * 5,
        "population": [
            {"person": "p1", "rows": [[80, 95, 140, 165, 55], [82, 94, 142, 163, 57]]},
            {"person": "p2", "rows": [[110, 130, 210, 190, 90], [112, 128, 208, 192, 88]]},
            {"person": "p3", "rows": [[65, 75, 120, 115, 45], [67, 76, 118, 117, 46]]},
        ],
        "enroll": [
            {
                "person": "u1",
                "rows": [
                    [80, 95, 140, 165, 55],
                    [81, 95, 139, 166, 55],
                    [79, 96, 141, 164, 56],
                ],
            },
            {
                "person": "u2",
                "rows": [
                    [110, 130, 210, 190, 90],
                    [111, 129, 209, 191, 89],
                    [109, 131, 211, 189, 91],
                ],
            },
        ],
        "calibration_probes": [
            {
                "reference_id": "u1",
                "is_genuine": True,
                "rows": [[80, 95, 140, 165, 55]] * 3,
            },
            {
                "reference_id": "u2",
                "is_genuine": True,
                "rows": [[110, 130, 210, 190, 90]] * 3,
            },
            {
                "reference_id": "u1",
                "is_genuine": False,
                "rows": [[110, 130, 210, 190, 90]] * 3,
            },
            {
                "reference_id": "u2",
                "is_genuine": False,
                "rows": [[80, 95, 140, 165, 55]] * 3,
            },
        ],
        "eval_probes": [
            {
                "reference_id": "u1",
                "is_genuine": True,
                "rows": [[105, 120, 165, 190, 80]] * 3,  # +25ms device shift!
            },
            {
                "reference_id": "u2",
                "is_genuine": True,
                "rows": [[135, 155, 235, 215, 115]] * 3,  # +25ms device shift!
            },
            {
                "reference_id": "u1",
                "is_genuine": False,
                "rows": [[135, 155, 235, 215, 115]] * 3,
            },
            {
                "reference_id": "u2",
                "is_genuine": False,
                "rows": [[105, 120, 165, 190, 80]] * 3,
            },
        ],
    }
    cohort_file = tmp_path / "cohort.json"
    cohort_file.write_text(json.dumps(cohort), encoding="utf-8")

    for action in ("enroll", "calibrate", "evaluate", "gap"):
        capfd.readouterr()
        rc = cli.main(
            [
                "continuity",
                str(cohort_file),
                "--action",
                action,
                "--shift-normalize",
                "--json",
            ]
        )
        assert rc == 0
        payload = json.loads(capfd.readouterr().out)
        assert payload["command"] == "continuity"
        assert payload["action"] == action
        if action == "evaluate":
            # Under +25ms device shift, shift-normalization accepts 100% genuine and 0% impostor.
            assert payload["evaluation"]["mate"]["rate"] == 1.0
            assert payload["evaluation"]["false_match_rate"] == 0.0
