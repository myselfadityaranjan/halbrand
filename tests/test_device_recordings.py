"""Bringing recordings from devices into a study: times, repeated batches and lost events."""

from __future__ import annotations

from decimal import Decimal
from fractions import Fraction
from pathlib import Path
from typing import Any

import numpy as np
import pytest

import halbrand as hb
from halbrand._bridge import replay_bounded_queue
from study_factory import event, make_study, trial


def on_device(trial_id: str, times: list[int]) -> list[dict[str, Any]]:
    clock = {"clock_domain": "device_monotonic"}
    return [event(trial_id, i, "read", t + 10, **clock) for i, t in enumerate(times)]


def test_device_times_become_server_times() -> None:
    page = on_device("t1", [100, 150])
    converted = hb.to_server_clock(page, device_offset_ms=1000, received_ms=1120)
    times = [(e["occurred_ms"], e["available_ms"], e["device_ms"]) for e in converted]
    # The second event cannot have happened after the server received it.
    assert times == [(1100, 1120, 100), (1120, 1120, 150)]
    assert {e["clock_domain"] for e in converted} == {"mapped_cross_clock"}
    with pytest.raises(ValueError, match="convert each event once"):
        hb.to_server_clock(converted, device_offset_ms=0, received_ms=2000)
    with pytest.raises(ValueError, match="before the start of the trial"):
        hb.to_server_clock(page, device_offset_ms=-1101, received_ms=2000)


def test_the_clocks_of_browsers_count_in_fractions() -> None:
    page = on_device("t1", [100])
    sent_ms, received_ms = 5000.4000000059605, 6000.0
    converted = hb.to_server_clock(
        page, device_offset_ms=received_ms - sent_ms, received_ms=received_ms
    )
    assert [(e["occurred_ms"], e["available_ms"]) for e in converted] == [(1100, 6000)]
    (first,) = hb.to_server_clock(page, device_offset_ms=0, received_ms=-0.4)
    assert first["available_ms"] == 0


@pytest.mark.parametrize("number", [Decimal("4.6"), Fraction(23, 5), np.float32(4.6), np.int64(5)])
def test_a_clock_can_have_numbers_of_any_library(number: Any) -> None:
    page = on_device("t1", [100])
    (converted,) = hb.to_server_clock(page, device_offset_ms=number, received_ms=number * 100)
    times = (converted["occurred_ms"], converted["available_ms"])
    assert times == (105, round(float(number) * 100))


@pytest.mark.parametrize(
    "bad", ["my secret", "5", None, [1], True, 1j, 10**400, Decimal("sNaN"), Decimal("inf"), np.nan]
)
def test_a_clock_that_is_no_number_is_named(bad: Any) -> None:
    page = on_device("t1", [100])
    for name in ("device_offset_ms", "received_ms"):
        clock = {"device_offset_ms": 5, "received_ms": 5, name: bad}
        with pytest.raises(hb.HalbrandError, match=f"^{name} must be a finite number$"):
            hb.to_server_clock(page, **clock)


def test_a_clock_that_is_too_far_away_is_named() -> None:
    page = on_device("t1", [100])
    for name in ("device_offset_ms", "received_ms"):
        clock = {"device_offset_ms": 5, "received_ms": 5, name: 2**53}
        problem = "must be from -9007199254740991 to 9007199254740991"
        with pytest.raises(hb.HalbrandError, match=f"^clock.{name}: {problem}"):
            hb.to_server_clock(page, **clock)


def test_a_study_keeps_a_recording_that_was_sent_twice(tmp_path: Path) -> None:
    rows = [trial(b, a, "X", ["read"]) for b in ("b0", "b1") for a in ("A", "B")]
    bundle = make_study(tmp_path / "s.hb", rows).bundle
    page = on_device("b0/A/X", [2, 150])
    sent = [
        *hb.to_server_clock(page, device_offset_ms=0, received_ms=120 + 40),
        *hb.to_server_clock(page, device_offset_ms=3, received_ms=700),
        # This estimate places the first event before the start of the trial.
        *hb.to_server_clock(page, device_offset_ms=-5, received_ms=750),
    ]
    bundle.write_observations(sent)
    stored = bundle.read_observations()
    assert [e["device_ms"] for e in stored] == [2, 150] * 3

    (item,) = hb.replay_and_extract_batch(
        [{"trial_id": "b0/A/X", "observations": stored}], 800, "path_v1"
    )
    assert item["view"]["state"] == "issued"
    assert item["view"]["exact_key"] == "read>read"
    assert item["replay"]["duplicates_deduplicated"] == 4


def test_a_study_written_before_device_times_were_kept_can_be_read() -> None:
    old = hb.RunBundle(Path(__file__).parent / "fixtures" / "bundles" / "before-newer-columns")
    events = [e for e in old.read_observations() if e["trial_id"] == "fit-00001/A/X"]
    assert [(e["event_kind"], e["device_ms"]) for e in events] == [
        ("point", None),
        ("read", None),
        ("open", None),
    ]
    (item,) = hb.replay_and_extract_batch(
        [{"trial_id": "fit-00001/A/X", "observations": events}], 800, "path_v1"
    )
    assert item["view"]["exact_key"] == "read>open"


def test_a_queue_reports_losses_per_trial() -> None:
    events = [event("t1", i, "read", 100) for i in range(5)]
    events += [event("t2", 0, "read", 100)]
    result = replay_bounded_queue("t1", events, capacity=3, cutoff_ms=400)
    assert result["ingestion"]["dropped_by_trial"] == {"t1": 2, "t2": 1}
    assert result["replay"]["degraded_reason"] == "ingestion_queue_saturated_dropped_2"
