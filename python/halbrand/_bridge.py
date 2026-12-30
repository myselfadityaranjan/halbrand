"""Typed Python bridge over the compiled Rust `halbrand._core` PyO3 extension."""

from __future__ import annotations

import json
import math
from collections.abc import Iterable, Mapping, Sequence
from operator import index
from typing import Any, TypedDict

from halbrand import _core


def _object(raw: str) -> dict[str, Any]:
    value: dict[str, Any] = json.loads(raw)
    return value


def _rows(raw: str) -> list[dict[str, Any]]:
    value: list[dict[str, Any]] = json.loads(raw)
    return value


def core_version() -> str:
    return str(_core.core_version())


def sha256_hex(data: bytes) -> str:
    return str(_core.sha256_hex_bytes(data))


def parse_study_toml(src: str) -> dict[str, Any]:
    return _object(_core.parse_study_toml_json(src))


def validate_assignments(records: list[dict[str, Any]]) -> bool:
    return bool(_core.validate_assignments_json(json.dumps(records)))


def validate_labels(
    labels: list[dict[str, Any]],
    *,
    allow_inferred: bool = False,
    allow_self_declared: bool = False,
) -> bool:
    return bool(_core.validate_labels_json(json.dumps(labels), allow_inferred, allow_self_declared))


def verify_bundle_compatibility(expected: dict[str, Any], actual: dict[str, Any]) -> bool:
    return bool(_core.verify_bundle_compatibility_json(json.dumps(expected), json.dumps(actual)))


def descriptor_for_view(view: str, options: dict[str, Any] | None = None) -> dict[str, Any]:
    opts_json = json.dumps(options) if options is not None else None
    return _object(_core.descriptor_for_view_json(view, opts_json))


class FeatureRow(TypedDict):
    """What one view measured in one trial, in the order of the table's `feature_names`."""

    trial_id: str
    values: list[float]
    validity_mask: list[bool]
    coverage: float
    state: str
    reason: str | None
    exact_key: str | None
    input_key: str | None
    available_at_ms: int


class FeatureTable(TypedDict):
    """One view at one cutoff, with a row per trial."""

    view_name: str
    view_revision: str
    cutoff_ms: int
    feature_names: list[str]
    units: list[str]
    rows: list[FeatureRow]


def extract_features(
    trials: list[dict[str, Any]],
    views: Sequence[str],
    cutoffs_ms: Sequence[int],
    *,
    options: dict[str, Any] | None = None,
    source_granularity: str = "event_stream",
    quarantine_policy: str = "quarantine",
    require_zero_origin: bool = True,
) -> list[FeatureTable]:
    """Extracts every view at every cutoff in one call, one table for each pair, view by view.

    The events are sent once and do not come back. Use `replay_and_extract_batch` to see them.
    """
    request = _extract_request(
        views, cutoffs_ms, options, source_granularity, quarantine_policy, require_zero_origin
    )
    tables: list[FeatureTable] = json.loads(
        _core.extract_features_json(_trials_json(trials), json.dumps(request))
    )
    return tables


def replay_and_extract_batch(
    trials: list[dict[str, Any]],
    cutoff_ms: int,
    view: str,
    *,
    options: dict[str, Any] | None = None,
    source_granularity: str = "event_stream",
    quarantine_policy: str = "quarantine",
    require_zero_origin: bool = True,
) -> list[dict[str, Any]]:
    """Extracts one view at one cutoff, and returns it with the replay and all events in it."""
    request = _extract_request(
        [view],
        [int(cutoff_ms)],
        options,
        source_granularity,
        quarantine_policy,
        require_zero_origin,
    )
    return _rows(_core.replay_and_extract_json(_trials_json(trials), json.dumps(request)))


def _events_json(payload: list[dict[str, Any]], events: Iterable[dict[str, Any]]) -> str:
    """The payload as JSON, which has no way to write NaN or an infinite number."""
    try:
        return json.dumps(payload, allow_nan=False)
    except ValueError:
        for event in events:
            for field, value in event.items():
                if isinstance(value, float) and not math.isfinite(value):
                    where = f"trial '{event.get('trial_id')}' seq {event.get('seq')}"
                    raise ValueError(f"{field} must be a finite number ({where})") from None
        raise


def _trials_json(trials: list[dict[str, Any]]) -> str:
    return _events_json(trials, (e for trial in trials for e in trial["observations"]))


def _extract_request(
    views: Sequence[str],
    cutoffs_ms: Sequence[int],
    options: dict[str, Any] | None,
    source_granularity: str,
    quarantine_policy: str,
    require_zero_origin: bool,
) -> dict[str, Any]:
    return {
        "views": list(views),
        "cutoffs_ms": [index(cutoff) for cutoff in cutoffs_ms],
        "options": options or {},
        "source_granularity": source_granularity,
        "quarantine_policy": quarantine_policy,
        "require_zero_origin": require_zero_origin,
    }


def to_server_clock(
    records: list[dict[str, Any]], *, device_offset_ms: int, received_ms: int
) -> list[dict[str, Any]]:
    """Converts one received batch of `device_monotonic` events to the server's clock.

    `received_ms` is when the batch arrived, and `device_offset_ms` is what to add to a device time
    to get the server's. Both count from the start of the trial.
    """
    clock = {"device_offset_ms": device_offset_ms, "received_ms": received_ms}
    return _rows(_core.to_server_clock_json(_events_json(records, records), json.dumps(clock)))


def replay_bounded_queue(
    trial_id: str,
    observations: list[dict[str, Any]],
    capacity: int,
    cutoff_ms: int,
) -> dict[str, Any]:
    raw = _core.replay_bounded_queue_json(
        trial_id, json.dumps(observations), int(capacity), int(cutoff_ms)
    )
    return _object(raw)


def check_trials(study: dict[str, Any]) -> tuple[dict[str, Any], str]:
    """Asks whether the harness could explain the differences between agents, in JSON and text."""
    report, text = _core.check_trials_json(json.dumps(study))
    return _object(report), text


def analyze_coverage(
    observed: list[dict[str, Any]],
    candidates: list[str],
    runners: list[str],
    conditions: list[str] | None = None,
    *,
    unit_cost: float = 1.0,
) -> dict[str, Any]:
    conds = conditions if conditions is not None else ["default"]
    raw = _core.analyze_coverage_json(
        json.dumps(observed), list(candidates), list(runners), list(conds), float(unit_cost)
    )
    return _object(raw)


def assign_grouped_splits(
    trials: list[tuple[str, str]],
    *,
    fit: float = 16.0 / 30.0,
    selection: float = 4.0 / 30.0,
    calibration: float = 4.0 / 30.0,
    test: float = 6.0 / 30.0,
    seed: int = 111,
) -> list[dict[str, Any]]:
    raw = _core.assign_grouped_splits_json(
        trials, float(fit), float(selection), float(calibration), float(test), int(seed)
    )
    return _rows(raw)


def verify_disjoint_splits(rows: list[dict[str, Any]]) -> bool:
    return bool(_core.verify_disjoint_splits_json(json.dumps(rows)))


def compute_frontier(
    groups: Mapping[str, list[tuple[str, str]]],
    outsiders: Mapping[str, str | None],
    *,
    incomplete_groups: Iterable[str] = (),
    max_known_errors: int = 0,
    first_target: int | None = None,
    enum_width_limit: int = 16,
    allow_branch_and_bound: bool = True,
    work_limit: int = 2_000_000_000,
    time_limit_s: float | None = 60.0,
) -> dict[str, Any]:
    """Fewest outsiders any rule must name to complete each number of groups.

    A rule maps each key to one label or to silence. It completes a group by labelling every row
    correctly, and may give at most `max_known_errors` known rows a wrong label.
    `incomplete_groups` count toward the total but can never be completed. An outsider whose key
    is None can never be named.

    The answer is exact. If `work_limit` steps are not enough, the points left over are
    `unresolved` and carry the range that was proved (`at_least`, `at_most`). `first_target` is
    solved first. The same call gives the same answer on every machine, unless `time_limit_s` stops
    it before that; `reason` then says `time_limit`.
    """
    raw = _core.compute_frontier_json(
        json.dumps(dict(groups)),
        json.dumps(dict(outsiders)),
        list(incomplete_groups),
        max_known_errors,
        first_target,
        enum_width_limit,
        allow_branch_and_bound,
        work_limit,
        time_limit_s,
    )
    return _object(raw)


def zero_budget_intersection(
    groups: dict[str, list[tuple[str, str]]],
    outsiders: dict[str, str],
    *,
    incomplete_groups: Iterable[str] = (),
) -> dict[str, Any]:
    raw = _core.zero_budget_intersection_json(
        json.dumps(groups), json.dumps(outsiders), list(incomplete_groups)
    )
    return _object(raw)


def empirical_ceiling(rows: list[tuple[str, str]]) -> dict[str, Any]:
    return _object(_core.empirical_ceiling_json(rows))


def profile_threshold_gap(
    genuine: dict[str, list[int]],
    nonmates: dict[str, int],
    *,
    assigned_pairs: int,
    assigned_nonmates: int,
    targets: list[int],
) -> dict[str, Any]:
    """Compares the best distance threshold with the best rule of any kind (`best_lookup`).

    `best_lookup` is None where it was not proved; `best_lookup_at_least` and `best_lookup_at_most`
    are then the proved range.
    """
    raw = _core.profile_threshold_gap_json(
        json.dumps(genuine), json.dumps(nonmates), assigned_pairs, assigned_nonmates, targets
    )
    return _object(raw)


def zero_error_upper_bound(n: int, alpha: float = 0.05) -> float:
    """The highest error rate that still gives no error in `n` unrelated trials 1 time in 20."""
    return float(_core.zero_error_upper_bound_py(int(n), float(alpha)))


def clopper_pearson_ci(k: int, n: int, alpha: float = 0.05) -> dict[str, Any]:
    """The exact interval for `k` successes in `n` unrelated trials."""
    return _object(_core.clopper_pearson_ci_json(int(k), int(n), float(alpha)))


def grouped_interval(groups: list[tuple[int, int]], alpha: float = 0.05) -> dict[str, Any]:
    """An interval for a share, from the (successes, trials) of each group of related trials.

    It holds the truth as often as it says, with 4 groups as well as with 40, and it has width even
    when every trial is a success. `effective_trials` is the number of unrelated trials that would
    say as much.
    """
    return _object(_core.grouped_interval_json(groups, float(alpha)))


def grouped_bootstrap_ci(
    clusters: list[tuple[float, float]],
    *,
    n_resamples: int = 1000,
    alpha: float = 0.05,
    seed: int = 111,
) -> dict[str, Any]:
    """The percentile bootstrap of a ratio, from the (numerator, denominator) of each group.

    It is too narrow with few groups. For a share, use `grouped_interval`.
    """
    return _object(
        _core.grouped_bootstrap_ci_json(
            [(float(a), float(b)) for a, b in clusters],
            int(n_resamples),
            float(alpha),
            int(seed),
        )
    )


def brier_calibration(
    probs: list[float], outcomes: list[bool], *, num_bins: int = 10
) -> dict[str, Any]:
    return _object(
        _core.brier_calibration_json(
            [float(p) for p in probs], [bool(y) for y in outcomes], int(num_bins)
        )
    )


def register_artifacts(
    ledger: dict[str, Any], artifacts: list[tuple[str, str, list[str]]]
) -> dict[str, Any]:
    return _object(_core.register_artifacts_json(json.dumps(ledger), artifacts))


def apply_withdrawal(ledger: dict[str, Any], record_id: str, reason: str) -> dict[str, Any]:
    return _object(_core.apply_withdrawal_json(json.dumps(ledger), record_id, reason))


def ensure_record_permitted(ledger: dict[str, Any], record_id: str) -> bool:
    return bool(_core.ensure_record_permitted_json(json.dumps(ledger), record_id))
