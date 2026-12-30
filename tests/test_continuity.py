"""Protocol B as Python users call it. The Rust tests cover the arithmetic."""

import numpy as np
import pytest

from halbrand.hollin import (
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


def test_lists_and_arrays_give_the_same(comparator: RobustContinuityComparator) -> None:
    assert comparator.scales_ == pytest.approx((14.826, 0.14826))
    earlier = [[100.0, 0.5], [90.0, 0.4], [110.0, 0.9]]
    later = [[114.826, 0.5], [130.0, None], [100.0, 0.5]]
    mask = [[True, True], [True, False], [True, True]]
    profile = comparator.enroll("p", earlier, [[True, True]] * 3, **GAP_AND_PATH)
    assert profile.feature_medians == (100.0, 0.5)
    assert (profile.sample_count, profile.units) == (3, ("milliseconds", "ratio"))
    found = comparator.compare(profile, later, mask, is_genuine=True, **GAP_AND_PATH)
    assert (found.state, found.reason) == ("issued", "scored_1to1_comparison")
    # Two of the three paths are too few, so only the time counts.
    assert found.overlap_count == 1
    assert found.distance == pytest.approx(1.0)
    assert found.consistent is None

    arrays = comparator.enroll("p", np.array(earlier), np.ones((3, 2), dtype=bool), **GAP_AND_PATH)
    assert arrays == profile
    comparator.threshold_ = 0.5
    again = comparator.compare(
        profile,
        np.array(later, dtype=float),
        np.array(mask),
        is_genuine=True,
        **GAP_AND_PATH,
        slice_name="new phone",
    )
    assert again.distance == found.distance
    assert (again.consistent, again.slice_name) == (False, "new phone")
    # A distance that is exactly the threshold still counts as the same person.
    comparator.threshold_ = found.distance
    assert comparator.compare(profile, later, mask, is_genuine=True, **GAP_AND_PATH).consistent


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
    with pytest.warns(UserWarning, match="only 3 people") as caught:
        RobustContinuityComparator().fit_population(values, mask, **GAP_AND_PATH, people="abc")
    assert caught[0].filename == __file__


def comparison(person: int, genuine: bool, distance: float | None, state: str = "issued"):
    return ContinuityComparison(f"p{person}", genuine, state, distance, None, 1, "")


def test_a_threshold_and_what_it_does_to_other_people() -> None:
    people = range(60)
    dev = [comparison(i, True, (100 + i) / 100) for i in people]
    dev += [comparison(i, False, 1.5 if i < 3 else 4.0) for i in people]
    # Three of sixty are exactly the limit of 5%.
    threshold = select_continuity_threshold(dev)
    assert threshold == 1.59
    assert select_continuity_threshold(dev[:60]) is None

    later = [comparison(i, True, 2.0 if i < 6 else 1.0) for i in people]
    later += [comparison(i, False, 9.0) for i in people]
    later.append(comparison(99, False, None, "unsupported"))
    report = evaluate_continuity_cohort(later, threshold)
    assert report["threshold"] == threshold
    assert report["mate"] == {
        "assigned": 60,
        "scored": 60,
        "insufficient": 0,
        "unsupported": 0,
        "matches": 54,
        "nonmatches": 6,
        "rate": 0.9,
        "people": 60,
    }
    assert (report["false_nonmatch_rate"], report["false_match_rate"]) == (0.1, 0.0)
    assert report["nonmate"]["unsupported"] == 1
    # No false match among 60 people still leaves room for a few percent.
    assert report["false_match_interval"][0] == 0.0
    assert 0.05 < report["false_match_interval"][1] < 0.07
    assert report["warnings"] == []
    few = evaluate_continuity_cohort(later[:5] + later[60:65], threshold)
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
