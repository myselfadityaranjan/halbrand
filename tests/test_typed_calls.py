"""Protocol B with NumPy arrays. mypy checks these calls too, as it would check those of a user."""

import json
from dataclasses import asdict

import numpy as np
import pytest

from halbrand.hollin import EnrolledReference, RobustContinuityComparator

NAMES, UNITS = ("key_gap", "path"), ("milliseconds", "ratio")


def test_arrays_are_as_good_as_lists() -> None:
    # The scales are 14.826 ms and 0.14826.
    step = np.arange(25) % 5
    values = np.column_stack([10.0 * step, 0.1 * step])
    comparator = RobustContinuityComparator().fit_population(
        values, np.ones(values.shape, dtype=bool), NAMES, UNITS, people=range(25)
    )
    earlier = np.array([[100.0, 0.5], [90.0, 0.4], [110.0, 0.9]])
    profile = comparator.enroll("p", earlier, earlier > 0, feature_names=NAMES, units=UNITS)
    lists = comparator.enroll(
        "p", earlier.tolist(), [[True, True]] * 3, feature_names=NAMES, units=UNITS
    )
    assert profile == lists

    later = np.array([[114.826, 0.5], [130.0, np.nan], [100.0, 0.5]])
    everything = np.ones((3, 2))
    for mask in (everything, everything.astype(int), everything.astype(bool)):
        found = comparator.compare(
            profile, later, mask, is_genuine=True, feature_names=NAMES, units=UNITS
        )
        # Two of the three paths are too few, so only the time counts.
        assert (found.state, found.overlap_count) == ("issued", 1)
        assert found.distance == pytest.approx(1.0)

    # Both can wait on disk for the later session.
    stored, stored_profile = json.loads(json.dumps([asdict(comparator), asdict(profile)]))
    again = RobustContinuityComparator(**stored).compare(
        EnrolledReference(**stored_profile),
        later,
        everything,
        is_genuine=True,
        feature_names=NAMES,
        units=UNITS,
    )
    assert again == found
