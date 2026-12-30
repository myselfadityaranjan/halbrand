"""Intervals and calibration through Python: right numbers, and errors instead of crashes."""

from __future__ import annotations

from typing import Any

import pytest

import halbrand as hb


def test_perfect_small_test_is_not_certain() -> None:
    perfect = hb.grouped_interval([(18, 18)] * 4)
    assert (perfect["estimate"], perfect["upper"]) == (1.0, 1.0)
    assert perfect["lower"] == pytest.approx(0.025 ** (1 / 4))
    assert (perfect["n_groups"], perfect["n_trials"], perfect["method"]) == (4, 72, "korn_graubard")


def test_related_trials_count_for_less() -> None:
    mixed = hb.grouped_interval([(18, 18), (0, 18), (18, 18), (0, 18), (18, 18), (0, 18)])
    unrelated = hb.clopper_pearson_ci(54, 108)
    assert mixed["effective_trials"] < 6
    assert mixed["upper"] - mixed["lower"] > 3 * (unrelated["upper"] - unrelated["lower"])


NAN, INF, HUGE = float("nan"), float("inf"), 2**62


@pytest.mark.parametrize(
    ("function", "arguments", "message"),
    [
        (hb.grouped_bootstrap_ci, {"clusters": [(1, 1)], "n_resamples": HUGE}, "n_resamples"),
        (hb.grouped_bootstrap_ci, {"clusters": [(NAN, 1), (1, 1)]}, "finite"),
        (hb.grouped_bootstrap_ci, {"clusters": [(INF, 1), (1, 1)]}, "finite"),
        (hb.grouped_bootstrap_ci, {"clusters": [(1, -1), (1, 3)]}, "0 or more"),
        (hb.brier_calibration, {"probs": [0.5], "outcomes": [True], "num_bins": HUGE}, "num_bins"),
        (hb.brier_calibration, {"probs": [NAN], "outcomes": [True]}, "between 0 and 1"),
        (hb.clopper_pearson_ci, {"k": 3, "n": 2}, "3 successes in 2 trials"),
        (hb.clopper_pearson_ci, {"k": 0, "n": HUGE}, "1000000000 trials"),
        (hb.zero_error_upper_bound, {"n": 5, "alpha": NAN}, "alpha"),
        (hb.grouped_interval, {"groups": []}, "between 1 and"),
        (hb.grouped_interval, {"groups": [(2, 1)]}, "2 successes in only 1 trials"),
        (hb.grouped_interval, {"groups": [(1, 2), (3, -4)]}, r"trials is a whole .* \(got -4\)"),
        (hb.grouped_interval, {"groups": [(-1, 2)]}, "successes is a whole number from 0"),
        (hb.clopper_pearson_ci, {"k": -1, "n": 3}, "k is a whole number from 0"),
        (hb.clopper_pearson_ci, {"k": 0, "n": -3}, "n is a whole number from 0"),
        (hb.zero_error_upper_bound, {"n": -1}, "n is a whole number from 0"),
        (hb.zero_error_upper_bound, {"n": 2**70}, "n is a whole number from 0"),
        (hb.grouped_bootstrap_ci, {"clusters": [(1, 1)], "n_resamples": -1}, "n_resamples is a"),
        (hb.brier_calibration, {"probs": [1], "outcomes": [True], "num_bins": -1}, "num_bins is a"),
    ],
)
def test_senseless_input_is_an_ordinary_error(
    function: Any, arguments: dict[str, Any], message: str
) -> None:
    with pytest.raises(ValueError, match=message):
        function(**arguments)
