"""Turns the downloaded traces into Halbrand studies."""

from __future__ import annotations

import hashlib
import json
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from fetch import RUNS

import halbrand as hb
from halbrand.adapters import SHARED_ACTIONS, mini_swe_agent, openhands, to_observations
from halbrand.storage import RunBundle

MODELS = ("sonnet-4", "gpt-5", "kimi-k2", "qwen3-coder")
HARNESSES = ("openhands", "mini")
VIEWS = ("counts_v1", "counts_bit_v1", "order_v1")
CUTOFFS = (5, 10, 20, 40)
SEED = 111
VOCABULARIES = {
    "shared": (SHARED_ACTIONS, "read"),
    "tools": (("execute_bash", "str_replace_editor", "think", "bash"), "execute_bash"),
}
# (task, model, harness) -> {"shared": [(step, action)], "tools": [(step, tool)]}
Traces = dict[tuple[str, str, str], dict[str, list[tuple[int, str]]]]


def is_pilot(task: str) -> bool:
    return int(hashlib.sha256(f"pilot:{task}".encode()).hexdigest(), 16) % 8 == 0


def _read(path: Path) -> dict[str, list[tuple[int, str]]]:
    read = openhands if path.parts[-3] == "openhands" else mini_swe_agent
    actions = read(json.loads(path.read_text(encoding="utf-8")))
    return {"shared": actions.shared, "tools": actions.tools}


def read_traces(root: Path, *, pilot: bool, workers: int) -> Traces:
    """Reads the pilot tasks or all the others, never both."""
    paths = [
        p
        for model, harness in RUNS
        for p in sorted((root / harness / model).glob("*__*-*.json"))
        if not p.stem.startswith("swe-bench_") and is_pilot(p.stem) == pilot
    ]
    with ProcessPoolExecutor(workers) as pool:
        found = list(pool.map(_read, paths, chunksize=20))
    return {
        (p.stem, p.parts[-2], p.parts[-3]): actions
        for p, actions in zip(paths, found, strict=True)
    }


def study_toml(
    pair: tuple[str, str], vocabulary: str, view: str, cutoff: int, solver_seconds: int = 5
) -> str:
    words, second_action = VOCABULARIES[vocabulary]
    return f"""version = 1
recipe = "agent"
claim = "model_family"
candidates = {json.dumps(list(pair))}
vary = ["runner"]
views = ["{view}"]
cutoffs_steps = [{cutoff}]
primary = "{view}@{cutoff}"
seed = {SEED}

[audit]
solver_time_limit_s = {solver_seconds}

[extract]
vocabulary = {json.dumps(list(words))}
bit_target_kind = "{second_action}"
"""


def build_study(
    folder: Path,
    traces: Traces,
    pair: tuple[str, str],
    vocabulary: str,
    view: str,
    cutoff: int,
) -> hb.Study:
    """One study: two listed models, two unlisted ones, both harnesses, every task."""
    tasks = sorted({task for task, _, _ in traces})
    trials = [(t, m, h, f"{t}/{h}/{m}") for t in tasks for m in MODELS for h in HARNESSES]
    bundle = RunBundle.init(folder, study_toml(pair, vocabulary, view, cutoff))
    bundle.write_assignments(
        [
            {
                "trial_id": tid,
                "block_id": task,
                "planned_role": "known" if model in pair else "outsider",
                "terminal_status": "completed" if (task, model, harness) in traces else "failed",
            }
            for task, model, harness, tid in trials
        ]
    )
    bundle.write_observations(
        [
            event
            for task, model, harness, tid in trials
            if (task, model, harness) in traces
            for event in to_observations(tid, traces[task, model, harness][vocabulary])
            if event["available_ms"] <= cutoff
        ]
    )
    bundle.write_context(
        [{"trial_id": tid, "task_lineage": t, "runner": h} for t, _, h, tid in trials]
    )
    bundle.write_labels(
        [{"trial_id": tid, "target": m, "source": "self_declared"} for _, m, _, tid in trials],
        allow_self_declared=True,
    )
    return hb.Study(folder)
