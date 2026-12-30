"""Extracting many views and cutoffs in one call."""

from __future__ import annotations

import json
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from halbrand import _core
from study_factory import event

VIEWS = ["counts_v1", "counts_bit_v1", "order_v1", "path_v1", "timing_v1", "pointer_v1"]


def recording(trial_id: str, kinds: list[str], **overrides: Any) -> dict[str, Any]:
    events = [event(trial_id, i, kind, 100 + 100 * i) for i, kind in enumerate(kinds)]
    return {"trial_id": trial_id, "observations": [{**e, **overrides} for e in events]}


def test_one_call_gives_what_single_calls_give() -> None:
    trials = [
        recording("t1", ["read", "open", "read"]),
        recording("t2", ["pointer_move"] * 4, dx=0.1, dy=0.7),
        recording("t3", []),
    ]
    options = {"vocabulary": ["read", "open"], "min_timing_pairs": 1}
    tables = hb.extract_features(trials, VIEWS, [150, 400], options=options)
    pairs = [(view, cutoff) for view in VIEWS for cutoff in (150, 400)]
    assert [(t["view_name"], t["cutoff_ms"]) for t in tables] == pairs
    for table, (view, cutoff) in zip(tables, pairs, strict=True):
        single = hb.replay_and_extract_batch(trials, cutoff, view, options=options)
        shared = {name: value for name, value in table.items() if name != "rows"}
        assert [{**shared, **row} for row in table["rows"]] == [item["view"] for item in single]
        assert "observations" not in json.dumps(table)


def test_a_request_can_choose_how_to_replay() -> None:
    late_start = recording("t1", ["read", "open", "read"])
    del late_start["observations"][0]
    (strict,) = hb.extract_features([late_start], ["path_v1"], [400])
    (loose,) = hb.extract_features([late_start], ["path_v1"], [400], require_zero_origin=False)
    assert strict["rows"][0]["state"] == "insufficient"
    assert loose["rows"][0]["exact_key"] == "open>read"

    conflict = recording("t1", ["read", "open"])
    conflict["observations"].append({**conflict["observations"][0], "event_kind": "open"})
    (kept,) = hb.extract_features([conflict], ["counts_v1"], [400])
    assert kept["rows"][0]["state"] == "degraded"
    with pytest.raises(ValueError, match="conflicting duplicate"):
        hb.extract_features([conflict], ["counts_v1"], [400], quarantine_policy="fail_fast")
    with pytest.raises(ValueError, match="summary_only"):
        hb.extract_features([conflict], ["path_v1"], [400], source_granularity="summary_only")


def test_a_wrong_request_is_an_error() -> None:
    with pytest.raises(ValueError, match="unrecognized view name: 'count_v9'"):
        hb.extract_features([], ["count_v9"], [400])
    with pytest.raises(ValueError, match="unknown field `vocabulry`"):
        hb.extract_features([], ["counts_v1"], [400], options={"vocabulry": []})
    with pytest.raises(ValueError, match="min_path_actions must be at least 1"):
        hb.extract_features([], ["path_v1"], [400], options={"min_path_actions": 0})
    with pytest.raises(ValueError, match="negative replay cutoff"):
        hb.extract_features([recording("t1", ["read"])], ["path_v1"], [-1])
    with pytest.raises(TypeError):
        hb.extract_features([], ["counts_v1"], [400.5])  # type: ignore[list-item]


def test_a_default_vocabulary_that_matches_nothing_is_an_error() -> None:
    trials = [recording("t1", ["click", "key_press"]), recording("t2", ["click"])]
    message = (
        r"^the default vocabulary \(read, open, point, scroll, wait\) matches none of the recorded "
        r"events \(click, key_press\)"
    )
    for view in ["counts_v1", "path_v1"]:
        with pytest.raises(hb.HalbrandError, match=message):
            hb.extract_features(trials, [view], [400])
        with pytest.raises(hb.HalbrandError, match=message):
            hb.replay_and_extract_batch(trials, 400, view)
    (table,) = hb.extract_features(trials, ["timing_v1"], [400])
    assert len(table["rows"]) == 2


def test_a_trial_without_any_of_the_listed_actions_has_zeros() -> None:
    quiet = recording("t1", ["pointer_move", "scroll"])
    busy = recording("t2", ["click"])
    options = {"vocabulary": ["click", "key_press"]}
    views = ["counts_v1", "timing_v1"]
    (alone, timing) = hb.extract_features([quiet], views, [400], options=options)
    (both,) = hb.extract_features([quiet, busy], ["counts_v1"], [400], options=options)
    assert [row["values"] for row in both["rows"]] == [[0, 0, 2], [1, 0, 1]]
    assert alone["rows"][0] == both["rows"][0]
    assert alone["rows"][0]["validity_mask"] == [True, True, True]
    assert timing["rows"][0]["trial_id"] == "t1"
    (replayed,) = hb.replay_and_extract_batch([quiet], 400, "counts_v1", options=options)
    assert replayed["view"]["values"] == [0, 0, 2]


def test_a_movement_too_large_to_measure_is_an_error() -> None:
    too_far = recording("t1", ["pointer_move"], dx=1e160, dy=0.0)
    with pytest.raises(ValueError, match=r"dx \(1e160\) must be from -9007199254740991 to"):
        hb.extract_features([too_far], ["pointer_v1"], [400])


def test_numbers_are_read_and_written_exactly() -> None:
    # A quick parser is off by one digit on numbers like these.
    numbers = [0.1 + 0.2, 1 / 3, 2 / 3 * 1e-7, 123456.78901234567, 5e-324, 1.7976931348623157e308]
    numbers += [n * 1.1 for n in range(1, 200)]
    events = [event("t1", i, "scroll", 100, value=n) for i, n in enumerate(numbers)]
    (item,) = hb.replay_and_extract_batch(
        [{"trial_id": "t1", "observations": events}], 400, "scroll_v1"
    )
    (segment,) = item["replay"]["streams"]["main"]["segments"]
    assert [e["value"] for e in segment["events"]] == numbers


def test_the_first_bad_trial_is_the_one_named() -> None:
    trials = [recording(f"t{i}", ["read"], available_ms=200 * (i < 300)) for i in range(600)]
    for _ in range(5):
        with pytest.raises(ValueError, match="'t300'"):
            hb.extract_features(trials, ["counts_v1"], [400])


def test_the_example_in_the_docs_prints_what_it_says(capsys: pytest.CaptureFixture[str]) -> None:
    page = (Path(__file__).parent.parent / "docs" / "features.md").read_text(encoding="utf-8")
    code = page.split("```python\n")[1].split("```")[0]
    printed = page.split("```text\n")[1].split("```")[0]
    exec(code, {})  # noqa: S102
    assert capsys.readouterr().out == printed


def test_the_core_takes_and_returns_text() -> None:
    raw = _core.extract_features_json("[]", '{"views": ["counts_v1"], "cutoffs_ms": [5]}')
    (table,) = json.loads(raw)
    assert table["rows"] == []
    assert table["feature_names"][-1] == "total_observed_events"


@pytest.mark.parametrize("bad", [float("nan"), float("inf")])
def test_a_number_that_is_not_finite_is_named_with_its_event(bad: float) -> None:
    events = recording("t", ["read", "read"])["observations"]
    events[1]["dx"] = bad
    trials = [recording("t0", []), recording("t1", ["read"])]
    trials.append({"trial_id": "t", "observations": events})
    place = r"^trials\[2\].observations\[1\].dx must be a finite number$"
    with pytest.raises(hb.HalbrandError, match=place):
        hb.extract_features(trials, ["counts_v1"], [100])
    with pytest.raises(hb.HalbrandError, match=place):
        hb.replay_and_extract_batch(trials, 100, "counts_v1")
    with pytest.raises(hb.HalbrandError, match=r"^records\[1\].dx must be a finite number$"):
        hb.to_server_clock(events, device_offset_ms=0, received_ms=100)


def test_no_error_repeats_text_from_an_event() -> None:
    secret = "my password is hunter2"
    good = event("t1", 0, "read", 100, clock_domain="device_monotonic")
    calls: list[Callable[[dict[str, Any]], object]] = [
        lambda e: hb.to_server_clock([e], device_offset_ms=0, received_ms=200),
        lambda e: hb.extract_features(
            [{"trial_id": "t1", "observations": [e]}], ["path_v1"], [200]
        ),
        lambda e: hb.extract_features(
            [{"trial_id": e["trial_id"], "observations": [good]}], ["path_v1"], [200]
        ),
    ]
    refused = set()
    for name in [*good, secret]:
        for changes in ({name: secret}, {name: float("nan")}, {name: secret, "dx": float("nan")}):
            for call in calls:
                try:
                    call({**good, **changes})
                except ValueError as error:
                    assert "hunter2" not in str(error)
                    refused.add(name)
    assert refused == {*good, secret}
