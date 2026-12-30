"""How often is `halbrand check` right, and how many tasks does it need?

    python studies/harness_check/calibrate.py ~/halbrand-data/swe-bench calibration.json

Uses the traces of ../swe_bench_harness. Each case draws tasks at random, from those where both
agents did something in both harnesses, and asks for a verdict:

- `real`: the traces as they are. With all tasks, every pair depends on its harness.
- `harness_shuffled`: for each task, a coin decides whether the two harnesses swap names, for both
  agents at once. The agents still differ, but no longer by harness, so `depends_on_harness` is
  a false alarm.
- `agents_shuffled`: the same with the two agents. Nothing tells them apart any more, so anything
  other than `no_difference` or `unclear` is a false alarm.
"""

from __future__ import annotations

import itertools
import json
import os
import sys
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from typing import Any

os.environ.setdefault("OMP_NUM_THREADS", "1")
sys.path.insert(0, str(Path(__file__).parent.parent / "swe_bench_harness"))

import numpy as np
from build import CUTOFFS, HARNESSES, MODELS, SHARED_ACTIONS, VIEWS, read_traces

import halbrand as hb
from halbrand import _harness
from halbrand.adapters import to_observations

SIZES = (10, 20, 30, 50, 100)
REPEATS = 20
CASES = ("real", "harness_shuffled", "agents_shuffled")
_shared: dict[str, Any] = {}


def _share(features: dict[str, dict[str, Any]], tasks: list[str]) -> None:
    _harness.MIN_TASKS = 0  # so that small samples get a verdict too
    _shared.update(features=features, tasks=tasks)


def extract(traces: dict[Any, Any]) -> dict[str, dict[str, Any]]:
    same = {
        "stream_id": "main",
        "unit": "count",
        "segment_id": 0,
        "input_mode": "programmatic",
        "quality_flags": [],
        "revision": 1,
    }
    batch = [
        {
            "trial_id": "/".join(key),
            "observations": [e | same for e in to_observations("/".join(key), a["shared"])],
        }
        for key, a in traces.items()
    ]
    options = {"vocabulary": list(SHARED_ACTIONS), "bit_target_kind": "read"}
    return {
        f"{view}@{cutoff}": {
            item["trial_id"]: {k: item["view"][k] for k in ("values", "validity_mask", "state")}
            for item in hb.replay_and_extract_batch(batch, cutoff, view, options=options)
        }
        for view in VIEWS
        for cutoff in CUTOFFS
    }


def did_something(trial: str) -> bool:
    return any(table[trial]["state"] == "issued" for table in _shared["features"].values())


def judge(case: str, pair: tuple[str, str], size: int, repeat: int) -> tuple[str, int, str]:
    rng = np.random.default_rng([CASES.index(case), *map(MODELS.index, pair), size, repeat])
    runs, groups = {}, {}
    tasks = [
        t
        for t in _shared["tasks"]
        if all(did_something(f"{t}/{a}/{h}") for a, h in itertools.product(pair, HARNESSES))
    ]
    for task in rng.choice(tasks, size, replace=False):
        swap = rng.random() < 0.5
        for (i, agent), (j, harness) in itertools.product(enumerate(pair), enumerate(HARNESSES)):
            shown_agent = pair[1 - i] if swap and case == "agents_shuffled" else agent
            shown_harness = HARNESSES[1 - j] if swap and case == "harness_shuffled" else harness
            trial = f"{task}/{agent}/{harness}"
            runs[shown_agent, shown_harness, (str(task),)] = trial
            groups[trial] = str(task)
    [row] = _harness.check_harness(runs, groups, _shared["features"], list(pair), seed=repeat)
    return case, size, row["verdict"]


def main() -> None:
    traces = read_traces(Path(sys.argv[1]).expanduser(), pilot=False, workers=10)
    features, tasks = extract(traces), sorted({task for task, _, _ in traces})
    jobs = list(
        itertools.product(CASES, itertools.combinations(MODELS, 2), SIZES, range(REPEATS))
    )
    table: dict[str, dict[int, Counter[str]]] = {c: defaultdict(Counter) for c in CASES}
    with ProcessPoolExecutor(12, initializer=_share, initargs=(features, tasks)) as pool:
        for case, size, verdict in pool.map(judge, *zip(*jobs, strict=True), chunksize=8):
            table[case][size][verdict] += 1
    Path(sys.argv[2]).write_text(json.dumps(table, indent=1, sort_keys=True) + "\n")
    for case in CASES:
        for size in SIZES:
            print(f"{case:17}{size:4} tasks", dict(table[case][size].most_common()))


if __name__ == "__main__":
    main()
