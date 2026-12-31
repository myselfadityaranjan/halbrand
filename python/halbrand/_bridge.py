"""Single calculations of the Rust core, for data that is not in a study."""

from __future__ import annotations

import json
import math
from collections.abc import Iterable, Mapping, Sequence
from operator import index
from typing import Any

from halbrand import _core
from halbrand.errors import HalbrandError
from halbrand.reports import (
    BootstrapInterval,
    CalibrationReport,
    CeilingReport,
    CollectionPlan,
    ConfidenceInterval,
    FeatureTable,
    FrontierReport,
    GroupedInterval,
    ProfileGapReport,
    SplitRow,
    ViewDescriptor,
    ZeroBudgetReport,
)


def _object(raw: str) -> dict[str, Any]:
    value: dict[str, Any] = json.loads(raw)
    return value


def _rows(raw: str) -> list[dict[str, Any]]:
    value: list[dict[str, Any]] = json.loads(raw)
    return value


def core_version() -> str:
    """The version of Halbrand.

    >>> import halbrand as hb
    >>> hb.core_version() == hb.__version__
    True
    """
    return _core.core_version()


def sha256_hex(data: bytes) -> str:
    """The SHA-256 checksum of some bytes, as in the manifest of a study.

    >>> import halbrand as hb
    >>> hb.sha256_hex(b"halbrand")
    '9b0f6ea23b22a3b806b978342613c55cfdf6469cfe7e7b6320b813e324770731'
    """
    return _core.sha256_hex_bytes(data)


def parse_study_toml(src: str) -> dict[str, Any]:
    """The settings in the text of a study.toml, with the default of each that is missing.

    >>> import halbrand as hb
    >>> text = hb.Study.synthetic("demo.hb").bundle.study_toml_path.read_text()
    >>> hb.parse_study_toml(text)["candidates"]
    ['A', 'B']
    """
    return _object(_core.parse_study_toml_json(src))


def validate_assignments(records: list[dict[str, Any]]) -> bool:
    """Checks the rows of an assignment table. Returns True, or raises for the first bad row.

    >>> import halbrand as hb
    >>> hb.validate_assignments(hb.Study.synthetic("demo.hb").bundle.read_assignments())
    True
    """
    return _core.validate_assignments_json(json.dumps(records))


def validate_labels(
    labels: list[dict[str, Any]],
    *,
    allow_inferred: bool = False,
    allow_self_declared: bool = False,
) -> bool:
    """Checks the rows of a label table. Returns True, or raises for the first bad row.

    Labels that nobody verified need an explicit opt-in.

    >>> import halbrand as hb
    >>> hb.validate_labels(hb.Study.synthetic("demo.hb").bundle.read_labels())
    True
    """
    return _core.validate_labels_json(json.dumps(labels), allow_inferred, allow_self_declared)


def verify_bundle_compatibility(expected: dict[str, Any], actual: dict[str, Any]) -> bool:
    """Checks that a model fits the features it is given. Returns True, or raises if not.

    >>> import halbrand as hb
    >>> spec = {
    ...     "model_id": "my-model",
    ...     "view_name": "counts_v1",
    ...     "view_revision": "1",
    ...     "cutoff_ms": 800,
    ...     "candidate_set_version": "A,B",
    ...     "feature_names": ["count_read"],
    ...     "units": ["count"],
    ...     "supported_profiles": ["event_stream"],
    ... }
    >>> hb.verify_bundle_compatibility(spec, spec)
    True
    """
    return _core.verify_bundle_compatibility_json(json.dumps(expected), json.dumps(actual))


def descriptor_for_view(view: str, options: dict[str, Any] | None = None) -> ViewDescriptor:
    """What a view measures. `options` are the settings of the [extract] section of study.toml.

    >>> import halbrand as hb
    >>> hb.descriptor_for_view("counts_v1")["feature_names"][:2]
    ['count_read', 'count_open']
    """
    opts_json = json.dumps(options) if options is not None else None
    descriptor: ViewDescriptor = json.loads(_core.descriptor_for_view_json(view, opts_json))
    return descriptor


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

    >>> import halbrand as hb
    >>> events = hb.Study.synthetic("demo.hb").bundle.read_observations()
    >>> run = "fit-00000/A/X"
    >>> trials = [{"trial_id": run, "observations": [e for e in events if e["trial_id"] == run]}]
    >>> table = hb.extract_features(trials, ["counts_v1"], [800])[0]
    >>> dict(zip(table["feature_names"][:3], table["rows"][0]["values"]))
    {'count_read': 1.0, 'count_open': 1.0, 'count_point': 1.0}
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
    """Extracts one view at one cutoff, and returns it with the replay and all events in it.

    >>> import halbrand as hb
    >>> events = hb.Study.synthetic("demo.hb").bundle.read_observations()
    >>> run = "fit-00000/A/X"
    >>> trials = [{"trial_id": run, "observations": [e for e in events if e["trial_id"] == run]}]
    >>> found = hb.replay_and_extract_batch(trials, 800, "counts_v1")[0]
    >>> found["replay"]["total_visible_events"], found["view"]["exact_key"] is not None
    (3, True)
    """
    request = _extract_request(
        [view],
        [int(cutoff_ms)],
        options,
        source_granularity,
        quarantine_policy,
        require_zero_origin,
    )
    return _rows(_core.replay_and_extract_json(_trials_json(trials), json.dumps(request)))


def _events_json(
    payload: list[dict[str, Any]], events: Iterable[tuple[str, dict[str, Any]]]
) -> str:
    """The payload as JSON, which has no way to write NaN or an infinite number.

    `events` gives each event with its place, for errors. The names in an event could be any text.
    """
    try:
        return json.dumps(payload, allow_nan=False)
    except ValueError:
        for place, event in events:
            for field, number in event.items():
                if isinstance(number, float) and not math.isfinite(number):
                    shown = field if field.isidentifier() else "a field with an odd name"
                    raise HalbrandError(f"{place}.{shown} must be a finite number") from None
        raise


def _trials_json(trials: list[dict[str, Any]]) -> str:
    places = (
        (f"trials[{i}].observations[{j}]", event)
        for i, trial in enumerate(trials)
        for j, event in enumerate(trial["observations"])
    )
    return _events_json(trials, places)


def _finite(name: str, number: Any) -> float:
    """The number as a float. It can be of any library that has numbers, such as numpy."""
    try:
        if not isinstance(number, bool) and math.isfinite(number):
            return float(number)
    except (TypeError, ValueError, OverflowError):
        pass
    raise HalbrandError(f"{name} must be a finite number")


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
    records: list[dict[str, Any]], *, device_offset_ms: float, received_ms: float
) -> list[dict[str, Any]]:
    """Converts one received batch of `device_monotonic` events to the server's clock.

    `received_ms` is when the batch arrived, and `device_offset_ms` is what to add to a device time
    to get the server's. Both count from the start of the trial, and are rounded to the nearest
    millisecond. If the page sent its own time along, the offset is `received_ms` minus that time.

    >>> import halbrand as hb
    >>> event = hb.Study.synthetic("demo.hb").bundle.read_observations()[0]
    >>> event |= {"occurred_ms": 100, "available_ms": 100, "clock_domain": "device_monotonic"}
    >>> converted = hb.to_server_clock([event], device_offset_ms=20, received_ms=150)[0]
    >>> converted["occurred_ms"], converted["available_ms"], converted["clock_domain"]
    (120, 150, 'mapped_cross_clock')
    """
    clock = {
        "device_offset_ms": _finite("device_offset_ms", device_offset_ms),
        "received_ms": _finite("received_ms", received_ms),
    }
    events = _events_json(records, ((f"records[{i}]", e) for i, e in enumerate(records)))
    return _rows(_core.to_server_clock_json(events, json.dumps(clock)))


def replay_bounded_queue(
    trial_id: str,
    observations: list[dict[str, Any]],
    capacity: int,
    cutoff_ms: int,
) -> dict[str, Any]:
    """What is left of a trial's events if a recorder can only hold `capacity` of them.

    >>> import halbrand as hb
    >>> events = hb.Study.synthetic("demo.hb").bundle.read_observations()
    >>> run = "fit-00000/A/X"
    >>> events = [event for event in events if event["trial_id"] == run]
    >>> kept = hb.replay_bounded_queue(run, events, capacity=2, cutoff_ms=800)
    >>> kept["ingestion"]["dropped_count"], kept["replay"]["state"]
    (1, 'degraded')
    """
    raw = _core.replay_bounded_queue_json(
        trial_id, json.dumps(observations), int(capacity), int(cutoff_ms)
    )
    return _object(raw)


def analyze_coverage(
    observed: list[dict[str, Any]],
    candidates: list[str],
    runners: list[str],
    conditions: list[str] | None = None,
    *,
    unit_cost: float = 1.0,
) -> CollectionPlan:
    """Which runs of a crossed design are missing, and which to collect first.

    >>> import halbrand as hb
    >>> runs = [{"block_id": "task-1", "candidate": "A", "runner": "x"}]
    >>> plan = hb.analyze_coverage(runs, ["A", "B"], ["x"])
    >>> plan["status"], [slot["candidate"] for slot in plan["missing_slots"]]
    ('collect', ['B'])
    """
    conds = conditions if conditions is not None else ["default"]
    raw = _core.analyze_coverage_json(
        json.dumps(observed), list(candidates), list(runners), list(conds), float(unit_cost)
    )
    plan: CollectionPlan = json.loads(raw)
    return plan


def assign_grouped_splits(
    trials: list[tuple[str, str]],
    *,
    fit: float = 16.0 / 30.0,
    selection: float = 4.0 / 30.0,
    calibration: float = 4.0 / 30.0,
    test: float = 6.0 / 30.0,
    seed: int = 111,
) -> list[SplitRow]:
    """Shares trials out between the parts of a study, given as (trial, group) pairs.

    Trials of one group always go to the same part. `RunBundle.write_splits` stores the rows.

    >>> import halbrand as hb
    >>> rows = hb.assign_grouped_splits([("run-1", "task-1"), ("run-2", "task-1")])
    >>> rows[0]["role"] == rows[1]["role"]
    True
    """
    raw = _core.assign_grouped_splits_json(
        trials, float(fit), float(selection), float(calibration), float(test), int(seed)
    )
    rows: list[SplitRow] = json.loads(raw)
    return rows


def verify_disjoint_splits(rows: Sequence[Mapping[str, Any]]) -> bool:
    """Checks that no group is in two parts of a study. Returns True, or raises if one is.

    >>> import halbrand as hb
    >>> hb.verify_disjoint_splits(hb.assign_grouped_splits([("run-1", "task-1")]))
    True
    """
    return _core.verify_disjoint_splits_json(json.dumps(rows))


def compute_frontier(
    groups: Mapping[str, list[tuple[str, str]]],
    outsiders: Mapping[str, str | None],
    *,
    incomplete_groups: Iterable[str] = (),
    max_known_errors: int = 0,
    first_target: int | None = None,
    enum_width_limit: int = 16,
    allow_branch_and_bound: bool = True,
    work_limit: int = 5_000_000_000,
    time_limit_s: float | None = 60.0,
) -> FrontierReport:
    """Fewest outsiders any rule must name to complete each number of groups.

    A rule maps each key to one label or to silence. It completes a group by labelling every row
    correctly, and may give at most `max_known_errors` known rows a wrong label.
    `incomplete_groups` count toward the total but can never be completed. An outsider whose key
    is None can never be named.

    The answer is exact. If `work_limit` steps are not enough, the points left over are
    `unresolved` and carry the range that was proved (`at_least`, `at_most`). `first_target` is
    solved first. The same call gives the same answer on every machine, unless `time_limit_s` stops
    it before that; `reason` then says `time_limit`.

    >>> import halbrand as hb
    >>> groups = {
    ...     "task-1": [("key-1", "A"), ("key-2", "B")],
    ...     "task-2": [("key-1", "A"), ("key-3", "B")],
    ... }
    >>> report = hb.compute_frontier(groups, {"outsider-1": "key-2"})
    >>> [point["minimum"] for point in report["curve"]]  # for 0, 1 and 2 groups
    [0, 0, 1]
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
    report: FrontierReport = json.loads(raw)
    return report


def zero_budget_intersection(
    groups: dict[str, list[tuple[str, str]]],
    outsiders: dict[str, str],
    *,
    incomplete_groups: Iterable[str] = (),
) -> ZeroBudgetReport:
    """The groups that a rule can complete without naming any outsider.

    >>> import halbrand as hb
    >>> groups = {"task-1": [("key-1", "A")], "task-2": [("key-2", "A")]}
    >>> hb.zero_budget_intersection(groups, {"outsider-1": "key-2"})["safe_groups"]
    ['task-1']
    """
    raw = _core.zero_budget_intersection_json(
        json.dumps(groups), json.dumps(outsiders), list(incomplete_groups)
    )
    report: ZeroBudgetReport = json.loads(raw)
    return report


def empirical_ceiling(rows: list[tuple[str, str]]) -> CeilingReport:
    """The most (key, label) rows that any rule can name correctly if it must name them all.

    >>> import halbrand as hb
    >>> hb.empirical_ceiling([("key-1", "A"), ("key-1", "B"), ("key-2", "B")])["unavoidable_errors"]
    1
    """
    report: CeilingReport = json.loads(_core.empirical_ceiling_json(rows))
    return report


def profile_threshold_gap(
    genuine: dict[str, list[int]],
    nonmates: dict[str, int],
    *,
    assigned_pairs: int,
    assigned_nonmates: int,
    targets: list[int],
) -> ProfileGapReport:
    """Compares the best distance threshold with the best rule of any kind (`best_lookup`).

    `genuine` holds the distances of each pair's comparisons, and `nonmates` one distance each.
    `best_lookup` is None where it was not proved; `best_lookup_at_least` and `best_lookup_at_most`
    are then the proved range.

    >>> import halbrand as hb
    >>> report = hb.profile_threshold_gap(
    ...     {"pair-1": [1, 5]},
    ...     {"stranger-1": 3},
    ...     assigned_pairs=1,
    ...     assigned_nonmates=1,
    ...     targets=[1],
    ... )
    >>> row = report["comparison"][0]
    >>> row["threshold_false_matches"], row["best_lookup"]
    (1, 0)
    """
    raw = _core.profile_threshold_gap_json(
        json.dumps(genuine), json.dumps(nonmates), assigned_pairs, assigned_nonmates, targets
    )
    report: ProfileGapReport = json.loads(raw)
    return report


def zero_error_upper_bound(n: int, alpha: float = 0.05) -> float:
    """The highest error rate that still gives no error in `n` unrelated trials 1 time in 20.

    >>> import halbrand as hb
    >>> round(hb.zero_error_upper_bound(300), 4)
    0.0099
    """
    return _core.zero_error_upper_bound_py(int(n), float(alpha))


def clopper_pearson_ci(k: int, n: int, alpha: float = 0.05) -> ConfidenceInterval:
    """The exact interval for `k` successes in `n` unrelated trials.

    >>> import halbrand as hb
    >>> interval = hb.clopper_pearson_ci(9, 10)
    >>> round(interval["lower"], 3), round(interval["upper"], 3)
    (0.555, 0.997)
    """
    raw = _core.clopper_pearson_ci_json(int(k), int(n), float(alpha))
    interval: ConfidenceInterval = json.loads(raw)
    return interval


def grouped_interval(groups: list[tuple[int, int]], alpha: float = 0.05) -> GroupedInterval:
    """An interval for a share, from the (successes, trials) of each group of related trials.

    It holds the truth about as often as it says, with few groups and with groups of different
    sizes. The exception is a share that a few hopeless groups among nearly perfect ones decide.
    There a 95% interval can hold in fewer than half of all studies, because the others have none of
    the hopeless groups by chance. It has width even when every trial is a success.
    `effective_trials` is the number of unrelated trials that would say as much.

    >>> import halbrand as hb
    >>> interval = hb.grouped_interval([(3, 4), (4, 4), (2, 4)])
    >>> interval["estimate"], round(interval["lower"], 3), round(interval["upper"], 3)
    (0.75, 0.086, 0.999)
    """
    raw = _core.grouped_interval_json(groups, float(alpha))
    interval: GroupedInterval = json.loads(raw)
    return interval


def grouped_bootstrap_ci(
    clusters: list[tuple[float, float]],
    *,
    n_resamples: int = 1000,
    alpha: float = 0.05,
    seed: int = 111,
) -> BootstrapInterval:
    """The percentile bootstrap of a ratio, from the (numerator, denominator) of each group.

    It is too narrow with few groups. For a share, use `grouped_interval`.

    >>> import halbrand as hb
    >>> hb.grouped_bootstrap_ci([(3, 4), (4, 4), (2, 4)])["mean"]
    0.75
    """
    pairs = [(float(a), float(b)) for a, b in clusters]
    raw = _core.grouped_bootstrap_ci_json(pairs, int(n_resamples), float(alpha), int(seed))
    interval: BootstrapInterval = json.loads(raw)
    return interval


def brier_calibration(
    probs: list[float], outcomes: list[bool], *, num_bins: int = 10
) -> CalibrationReport:
    """How well probabilities match how often the thing happened.

    A bin without probabilities has `None` for its two averages.

    >>> import halbrand as hb
    >>> round(hb.brier_calibration([0.9, 0.2], [True, False])["brier_loss"], 3)
    0.025
    """
    raw = _core.brier_calibration_json(
        [float(p) for p in probs], [bool(y) for y in outcomes], int(num_bins)
    )
    report: CalibrationReport = json.loads(raw)
    return report


def apply_withdrawal(ledger: dict[str, Any], record_id: str, reason: str) -> dict[str, Any]:
    """A withdrawal ledger with one more withdrawal in it, and what that affects.

    `Study.withdraw` does this for a study.

    >>> import halbrand as hb
    >>> ledger = hb.Study.synthetic("demo.hb").bundle.read_ledger()
    >>> result = hb.apply_withdrawal(ledger, "fit-00000/A/X", "the owner asked")
    >>> result["ledger"]["revoked_reasons"]
    {'fit-00000/A/X': 'the owner asked'}
    """
    return _object(_core.apply_withdrawal_json(json.dumps(ledger), record_id, reason))


def ensure_record_permitted(ledger: dict[str, Any], record_id: str) -> bool:
    """Checks that a record was not withdrawn. Returns True, or raises `WithdrawnError`.

    >>> import halbrand as hb
    >>> ledger = hb.Study.synthetic("demo.hb").bundle.read_ledger()
    >>> hb.ensure_record_permitted(ledger, "fit-00000/A/X")
    True
    """
    return _core.ensure_record_permitted_json(json.dumps(ledger), record_id)
