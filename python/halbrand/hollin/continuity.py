"""Protocol B, experimental: is a later session consistent with one enrolled profile?

The scales come from other people. A profile is built from earlier sessions of one person, and is
compared with one later probe at a time. Comparisons without a result stay in the report. The Rust
crate `halbrand-hollin` does the work.
"""

from __future__ import annotations

import json
import warnings
from collections.abc import Iterable, Sequence
from dataclasses import dataclass, field
from typing import Any

from halbrand import _core

Rows = Sequence[Sequence[Any]]
"""One row for each sample and one column for each feature, as lists or as an array."""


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
    """Compares medians feature by feature and averages the gaps, each in its own scale."""

    min_samples: int = 3
    min_feature_overlap: int = 1
    allowed_input_modes: tuple[str, ...] = ("mouse_keyboard", "touch", "programmatic")
    threshold_: float | None = None
    _population: _core.Population | None = field(default=None, init=False, repr=False)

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
        self._population = _core.Population.learn(
            _features(feature_names, units),
            dev_values,
            dev_mask,
            [str(person) for person in people],
            self.min_samples,
            self.min_feature_overlap,
            self.allowed_input_modes,
        )
        for warning in self._population.warnings():
            warnings.warn(warning, stacklevel=2)
        return self

    @property
    def scales_(self) -> tuple[float | None, ...]:
        """The scale of each feature, in its unit. `None` means that the feature is not used."""
        return tuple(self._fitted().scales())

    def _fitted(self) -> _core.Population:
        if self._population is None:
            raise ValueError("call fit_population first, to learn how much each feature varies")
        return self._population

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
        medians = self._fitted().enroll(
            _features(feature_names, units), earlier_samples, earlier_mask, input_mode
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
    ) -> ContinuityComparison:
        """The distance between a probe and the claimed profile, or the reason why there is none."""
        profile = (
            _features(reference.feature_names, reference.units),
            reference.feature_medians,
            reference.input_mode,
        )
        state, distance, overlap, reason = self._fitted().compare(
            profile, _features(feature_names, units), probe_samples, probe_mask, probe_input_mode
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


def _features(names: Sequence[str], units: Sequence[str]) -> list[tuple[str, str]]:
    if len(names) != len(units):
        raise ValueError(f"there are {len(names)} feature names, but {len(units)} units")
    return list(zip(names, units, strict=True))


def _compared(
    comparisons: Iterable[ContinuityComparison],
) -> list[tuple[str, bool, str, float | None]]:
    return [(c.reference_id, c.is_genuine, c.state, c.distance) for c in comparisons]


def select_continuity_threshold(
    dev_comparisons: Iterable[ContinuityComparison],
    *,
    max_false_match_rate: float = 0.05,
) -> float | None:
    """The threshold that matches most genuine probes within `max_false_match_rate`.

    The smallest one wins a tie. `None` if no threshold matches any genuine probe. Warns if there
    are too few enrolled people to show that the limit holds.
    """
    chosen = _core.choose_continuity_threshold(_compared(dev_comparisons), max_false_match_rate)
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
    found: dict[str, Any] = json.loads(
        _core.evaluate_continuity_json(_compared(comparisons), threshold)
    )
    return found
