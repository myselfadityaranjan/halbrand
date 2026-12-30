"""Bringing recordings from devices into a study: times, repeated batches and lost events."""

from __future__ import annotations

from pathlib import Path
from typing import Any

import pyarrow.parquet as pq
import pytest

import halbrand as hb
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


def test_a_study_written_before_device_times_were_kept_can_be_read(tmp_path: Path) -> None:
    rows = [trial("b0", agent, "X", ["read", "open"]) for agent in ("A", "B")]
    bundle = make_study(tmp_path / "s.hb", rows).bundle
    path = bundle.root / "observations.parquet"
    pq.write_table(pq.read_table(path).drop_columns(["device_ms"]), path)
    manifest = bundle.read_manifest()
    manifest["artifact_checksums"][path.name] = hb.sha256_hex(path.read_bytes())
    bundle.write_manifest(manifest)
    events = bundle.read_observations()
    assert len(events) == 4
    assert all(e.get("device_ms") is None for e in events)
    mine = [e for e in events if e["trial_id"] == "b0/A/X"]
    (item,) = hb.replay_and_extract_batch(
        [{"trial_id": "b0/A/X", "observations": mine}], 800, "path_v1"
    )
    assert item["view"]["exact_key"] == "read>open"


def test_a_queue_reports_losses_per_trial() -> None:
    events = [event("t1", i, "read", 100) for i in range(5)]
    events += [event("t2", 0, "read", 100)]
    result = hb.replay_bounded_queue("t1", events, capacity=3, cutoff_ms=400)
    assert result["ingestion"]["dropped_by_trial"] == {"t1": 2, "t2": 1}
    assert result["replay"]["degraded_reason"] == "ingestion_queue_saturated_dropped_2"
