"""Python and the browser package must return the same text for the same recording."""

from __future__ import annotations

import json
import random
import subprocess
from pathlib import Path
from typing import Any

import pytest

from halbrand import _core

TESTS = Path(__file__).resolve().parent
PACKAGE = TESTS.parent / "packages" / "halbrand-browser"

VIEWS = [
    "counts_v1",
    "counts_bit_v1",
    "order_v1",
    "path_v1",
    "timing_v1",
    "pointer_v1",
    "scroll_v1",
    "typing_v1",
    "rhythm_v1",
    "ngrams_v1",
    "trajectory_v1",
]
KINDS = ["read", "open", "point", "wait", "other"] + ["pointer_move", "scroll", "key_press"] * 3
MODES = ["mouse_keyboard"] * 8 + ["touch", "pen", "programmatic", "assisted", "unknown"]
FLAGS = ["automated_insert", "composition_span", "collection_gap", "privacy_boundary"]
SETTINGS: list[dict[str, Any]] = [
    {},
    {"vocabulary": ["open", "read"], "bit_target_kind": "open", "min_timing_pairs": 1},
    {
        "min_path_actions": 1,
        "scroll_burst_pause_ms": 80,
        "allowed_pointer_modes": ["touch", "mouse_keyboard", "assisted"],
        "allowed_typing_modes": ["touch", "mouse_keyboard"],
    },
]


def in_browser_package(folder: Path, calls: list[tuple[str, ...]]) -> list[dict[str, str]]:
    if not (PACKAGE / "dist/index.js").exists() or not (PACKAGE / "pkg").exists():
        pytest.fail(f"run `npm ci && npm run build` in {PACKAGE} first")
    sent, received = folder / "calls.json", folder / "results.json"
    sent.write_text(json.dumps(calls), encoding="utf-8")
    subprocess.run(
        ["node", TESTS / "west_gate_host.mjs", PACKAGE, sent, received], check=True, timeout=300
    )
    results: list[dict[str, str]] = json.loads(received.read_text(encoding="utf-8"))
    return results


def in_python(name: str, *args: str) -> dict[str, str]:
    try:
        return {"ok": getattr(_core, name)(*args)}
    except ValueError as error:
        return {"error": str(error)}


def assert_same(folder: Path, calls: list[tuple[str, ...]]) -> list[dict[str, str]]:
    """Runs every call in both, and returns the results."""
    ours = [in_python(*call) for call in calls]
    for call, mine, theirs in zip(calls, ours, in_browser_package(folder, calls), strict=True):
        if mine != theirs:
            a, b = mine.get("ok", str(mine)), theirs.get("ok", str(theirs))
            at = next((i for i, (x, y) in enumerate(zip(a, b, strict=False)) if x != y), len(a))
            place = slice(max(0, at - 200), at + 80)
            pytest.fail(f"{call[0]} differs\nPython:  {a[place]}\nBrowser: {b[place]}")
    return ours


def number(rng: random.Random, largest: int = 15) -> float | None:
    """Mostly numbers that no decimal writes exactly, some very small or up to 10**`largest`."""
    kind = rng.random()
    if kind < 0.05:
        return None
    if kind < 0.15:
        return float(rng.randint(-3, 3))
    if kind < 0.25:
        return rng.uniform(-1, 1) * 10.0 ** rng.randint(-300, largest)
    return rng.gauss(0, 40)


def recording(rng: random.Random, trial_id: str) -> list[dict[str, Any]]:
    """Up to two streams with gaps, pauses, corrections, copies, conflicts and late arrivals."""
    events = []
    for stream_id in ["main", "side"][: rng.choice([1, 1, 2])]:
        at = rng.randint(0, 200)
        seq = 0 if rng.random() < 0.9 else 1
        converted = rng.random() < 0.4
        for _ in range(rng.randint(0, 24)):
            event = {
                "trial_id": trial_id,
                "stream_id": stream_id,
                "seq": seq,
                "event_kind": rng.choice(KINDS),
                "occurred_ms": at,
                "available_ms": at + rng.choice([0, 5, 400]),
                "clock_domain": "mapped_cross_clock" if converted else "service_availability",
                "unit": "count",
                "value": number(rng, largest=300),
                "dx": number(rng),
                "dy": number(rng),
                "segment_id": int(rng.random() < 0.02),
                "input_mode": rng.choice(MODES),
                "quality_flags": [rng.choice(FLAGS)] if rng.random() < 0.05 else [],
                "revision": 1,
            }
            if converted:
                event["device_ms"] = max(0, at + rng.randint(-30, 30))
            events.append(event)
            if rng.random() < 0.03:
                events.append({**event, "available_ms": event["available_ms"] + 300})
            if rng.random() < 0.03:
                events.append({**event, "dx": 1.1, "revision": rng.choice([1, 2])})
            seq += 1 if rng.random() < 0.98 else 2
            at = max(0, at + rng.choice([0, 7, 40, 90, 90, 600, -20]))
    rng.shuffle(events)
    return events


def test_features_are_the_same_to_the_last_digit(tmp_path: Path) -> None:
    rng = random.Random(111)
    calls = []
    for call in range(30):
        ids = [f"t{call}-{i}" for i in range(100)]
        trials = [{"trial_id": tid, "observations": recording(rng, tid)} for tid in ids]
        cutoffs = [rng.randint(0, 300), rng.randint(300, 900), 100_000]
        request = {"views": VIEWS, "cutoffs_ms": cutoffs, "options": SETTINGS[call % 3]}
        calls.append(("extract_features_json", json.dumps(trials), json.dumps(request)))

    tables = [
        table for result in assert_same(tmp_path, calls) for table in json.loads(result["ok"])
    ]
    # Every view must have been compared on many trials that it could measure.
    issued = {
        view: sum(
            row["state"] == "issued"
            for table in tables
            if table["view_name"] == view
            for row in table["rows"]
        )
        for view in VIEWS
    }
    assert min(issued.values()) > 500, issued


def test_replays_and_converted_times_are_the_same(tmp_path: Path) -> None:
    rng = random.Random(222)
    calls = []
    for i in range(200):
        events = recording(rng, "t")
        request = {
            "views": [rng.choice(VIEWS)],
            "cutoffs_ms": [rng.randint(0, 2000)],
            "quarantine_policy": rng.choice(["quarantine", "fail_fast"]),
            "require_zero_origin": rng.random() < 0.5,
        }
        trials = [{"trial_id": "t", "observations": events}]
        calls.append(("replay_and_extract_json", json.dumps(trials), json.dumps(request)))

        device = "service_availability" if i % 20 == 0 else "device_monotonic"
        batch = [{**e, "device_ms": None, "clock_domain": device} for e in events]
        clock = {"device_offset_ms": rng.uniform(-20, 5000), "received_ms": rng.uniform(0, 9000)}
        calls.append(("to_server_clock_json", json.dumps(batch), json.dumps(clock)))
    results = assert_same(tmp_path, calls)
    assert sum("ok" in result for result in results) > 200
    assert sum("error" in result for result in results) > 10


def test_descriptions_and_errors_are_the_same(tmp_path: Path) -> None:
    settings = [json.dumps(options) for options in SETTINGS]
    calls: list[tuple[str, ...]] = [
        ("descriptor_for_view_json", view, options) for view in VIEWS for options in settings
    ]
    calls += [
        ("descriptor_for_view_json", "count_v9", "{}"),
        ("descriptor_for_view_json", "counts_v1", '{"vocabulary": []}'),
        ("extract_features_json", "[]", '{"views": ["counts_v1"], "cutoffs_ms": [null]}'),
        ("extract_features_json", "[", '{"views": ["counts_v1"], "cutoffs_ms": [5]}'),
        ("extract_features_json", "[]", '{"views": ["counts_v1"], "cutoffs_ms": [5], "x": 1}'),
        ("to_server_clock_json", "[]", '{"device_offset_ms": 1e300, "received_ms": 5}'),
        ("to_server_clock_json", '[{"seq": "text of a page"}]', '{"device_offset_ms": 0}'),
    ]
    event = {
        "trial_id": "t",
        "stream_id": "s",
        "seq": 0,
        "event_kind": "click",
        "occurred_ms": 1,
        "available_ms": 1,
        "clock_domain": "service_availability",
        "unit": "count",
    }
    trials = json.dumps([{"trial_id": "t", "observations": [event]}])
    for request in (
        '{"views": ["path_v1"], "cutoffs_ms": [5]}',
        '{"views": ["path_v1"], "cutoffs_ms": [5], "options": {"vocabulary": ["read"]}}',
    ):
        calls += [
            (name, trials, request) for name in ("extract_features_json", "replay_and_extract_json")
        ]
    results = assert_same(tmp_path, calls)
    assert ["error" in result for result in results] == [False] * (len(VIEWS) * len(SETTINGS)) + [
        True
    ] * 9 + [False] * 2
    assert not any("text of a page" in result.get("error", "") for result in results)


def test_the_shared_fixture_is_the_same(tmp_path: Path) -> None:
    fixture = json.loads((TESTS / "fixtures/west_gate/events_parity.json").read_text("utf-8"))
    trials = [{"trial_id": fixture["trial_id"], "observations": fixture["observations"]}]
    request = {"views": fixture["views"], "cutoffs_ms": fixture["cutoffs_ms"]}
    call = ("replay_and_extract_json", json.dumps(trials), json.dumps(request))
    (result,) = assert_same(tmp_path, [call])
    visible = [item["replay"]["total_visible_events"] for item in json.loads(result["ok"])]
    assert visible == [1, 3] * len(fixture["views"])
