"""Experimental: is a later session consistent with one enrolled profile?

The scales come from other people. A profile is built from earlier sessions of one person, and is
compared with one later probe at a time. Comparisons without a result stay in the report.
"""

from __future__ import annotations

import json
import warnings
from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from typing import Any, Protocol

from halbrand import _core

__all__ = [
    "ContinuityComparison",
    "EnrolledReference",
    "RobustContinuityComparator",
    "evaluate_continuity_cohort",
    "select_continuity_threshold",
]


class Rows(Protocol):
    """One row for each sample and one column for each feature, as lists or as an array."""

    def __len__(self) -> int: ...
    def __getitem__(self, index: int, /) -> Any: ...


@dataclass(frozen=True)
class EnrolledReference:
    """The profile of one person, built only from earlier, approved sessions."""

    reference_id: str
    feature_medians: tuple[float | None, ...]
    """One for each feature, or `None` if there were too few samples of it."""
    sample_count: int
    feature_names: tuple[str, ...]
    units: tuple[str, ...]
    input_mode: str = "mouse_keyboard"


@dataclass(frozen=True)
class ContinuityComparison:
    """Result of comparing one later probe against a single claimed reference."""

    reference_id: str
    is_genuine: bool
    state: str  # "issued", "insufficient", "unsupported"
    distance: float | None
    consistent: bool | None
    overlap_count: int
    reason: str
    slice_name: str = "familiar"


@dataclass
class RobustContinuityComparator:
    """Compares medians feature by feature and averages the gaps, each in its own scale.

    `fit_population` fills the fields that end in an underscore. All fields are plain data, so
    `dataclasses.asdict` stores a comparator and `RobustContinuityComparator(**stored)` restores it.
    """

    min_samples: int = 3
    min_feature_overlap: int = 1
    allowed_input_modes: tuple[str, ...] = ("mouse_keyboard", "touch", "programmatic")
    threshold_: float | None = None
    feature_names_: tuple[str, ...] = ()
    units_: tuple[str, ...] = ()
    scales_: tuple[float | None, ...] = ()
    """The scale of each feature, in its unit. `None` means that the feature is not used."""
    people_: tuple[int, ...] = ()
    """How many people each scale was learned from."""

    def fit_population(
        self,
        dev_values: Rows,
        dev_mask: Rows,
        feature_names: Sequence[str],
        units: Sequence[str],
        *,
        people: Iterable[object],
    ) -> RobustContinuityComparator:
        """Learns how much each feature varies, from people who are never enrolled or tested.

        `people` names the person of each sample. `units` are those of the features that Halbrand
        extracts, such as "milliseconds", "ratio" or "count". A value counts only where the mask is
        true and the value is a finite number.
        """
        names = [str(person) for person in people]
        scales, measured, problems = _core.continuity_scales(
            self, dev_values, dev_mask, feature_names, units, names
        )
        self.feature_names_, self.units_ = tuple(feature_names), tuple(units)
        self.scales_, self.people_ = tuple(scales), tuple(measured)
        for problem in problems:
            warnings.warn(problem, stacklevel=2)
        return self

    def enroll(
        self,
        reference_id: str,
        earlier_samples: Rows,
        earlier_mask: Rows,
        *,
        feature_names: Sequence[str],
        units: Sequence[str],
        input_mode: str = "mouse_keyboard",
    ) -> EnrolledReference:
        """Builds a profile from earlier sessions, which must have the population's features."""
        medians = _core.continuity_profile(
            self, earlier_samples, earlier_mask, feature_names, units, input_mode
        )
        return EnrolledReference(
            reference_id=reference_id,
            feature_medians=tuple(medians),
            sample_count=len(earlier_samples),
            feature_names=tuple(feature_names),
            units=tuple(units),
            input_mode=input_mode,
        )

    def compare(
        self,
        reference: EnrolledReference,
        probe_samples: Rows,
        probe_mask: Rows,
        *,
        is_genuine: bool,
        feature_names: Sequence[str],
        units: Sequence[str],
        probe_input_mode: str = "mouse_keyboard",
        slice_name: str = "familiar",
        shift_normalize: bool = False,
    ) -> ContinuityComparison:
        """The distance between a probe and the claimed profile, or the reason why there is none."""
        state, distance, overlap, reason = _core.continuity_comparison(
            self,
            reference,
            probe_samples,
            probe_mask,
            feature_names,
            units,
            probe_input_mode,
            shift_normalize,
        )
        consistent = None
        if distance is not None and self.threshold_ is not None:
            consistent = distance <= self.threshold_
        return ContinuityComparison(
            reference_id=reference.reference_id,
            is_genuine=is_genuine,
            state=state,
            distance=distance,
            consistent=consistent,
            overlap_count=overlap,
            reason=reason,
            slice_name=slice_name,
        )


def select_continuity_threshold(
    dev_comparisons: Iterable[ContinuityComparison],
    *,
    max_false_match_rate: float = 0.05,
) -> float | None:
    """The threshold that matches most genuine probes within `max_false_match_rate`.

    The smallest one wins a tie. `None` if no threshold matches any genuine probe. Warns if there
    are too few enrolled people to show that the limit holds.
    """
    chosen = _core.choose_continuity_threshold(list(dev_comparisons), max_false_match_rate)
    if chosen is None:
        return None
    threshold, warning = chosen
    if warning is not None:
        warnings.warn(warning, stacklevel=2)
    return threshold


def evaluate_continuity_cohort(
    comparisons: Iterable[ContinuityComparison],
    threshold: float,
) -> dict[str, Any]:
    """Counts matches at a frozen threshold, along with every comparison that had no result.

    The intervals treat all comparisons with one enrolled person as one piece of evidence.
    `warnings` says what so few people cannot show.
    """
    found: dict[str, Any] = json.loads(_core.evaluate_continuity_json(list(comparisons), threshold))
    return found
