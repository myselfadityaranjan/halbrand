"""Exploratory, written after the results: does any threshold make a shared cell work?

    python studies/swe_bench_harness/explore.py ~/halbrand-data/swe-bench thresholds.json

`fine` picks the threshold on calibration trials from every score that occurs. `ceiling` picks it
on the test trials themselves, so no honest method that thresholds the same score can beat it.
"""

from __future__ import annotations

import itertools
import json
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from typing import Any

import analyse
import numpy as np
from build import CUTOFFS, VIEWS, build_study, read_traces

from halbrand.hollin.model_files import load_model
from halbrand.study import _extract_feature_map, _to_scoring_batch


def outcome(named: np.ndarray, right: np.ndarray, known: np.ndarray) -> dict[str, Any]:
    """Coverage, error and outsider naming, with the same bar as PLAN.md."""
    named_known = int((named & known).sum())
    coverage = named_known / int(known.sum())
    wrong = 1 - int((named & right).sum()) / named_known if named_known else None
    outsiders = int((named & ~known).sum()) / int((~known).sum())
    works = coverage >= 0.20 and wrong is not None and wrong <= 0.10 and outsiders <= 0.10
    return {
        "coverage": coverage,
        "wrong_when_named": wrong,
        "outsiders_named": outsiders,
        "works": works,
    }


def best_threshold(scores: np.ndarray, right: np.ndarray, known: np.ndarray) -> float:
    """The gate's own rule, over every score that occurs instead of nine fixed ones."""
    best, chosen = 0, np.inf
    for threshold in np.unique(scores):
        named = scores >= threshold
        if (named & ~known).sum() > 0.10 * (~known).sum():
            continue
        value = int((named & right).sum()) - 2 * int((named & known & ~right).sum())
        if value > best:
            best, chosen = value, threshold
    return chosen


def run_cell(pair: tuple[str, str], view: str, cutoff: int) -> dict[str, Any]:
    with tempfile.TemporaryDirectory() as folder:
        study = build_study(Path(folder) / "s.hb", analyse._traces, pair, "shared", view, cutoff)
        study.plan()
        study.train()
        labels = {r["trial_id"]: r["target"] for r in study.bundle.read_labels()}
        observations: dict[str, list[dict[str, Any]]] = {t: [] for t in labels}
        for o in study.bundle.read_observations():
            observations[o["trial_id"]].append(o)
        context = {c["trial_id"]: c for c in study.bundle.read_context()}
        features = _extract_feature_map(
            list(labels),
            observations,
            cutoff,
            view,
            study.bundle.read_study_config()["extract"],
            context,
        )
        splits = [s for s in study.bundle.read_splits() if s["excluded_reason"] is None]

        def scored(model: Any, roles: tuple[str, str]) -> tuple[np.ndarray, ...]:
            trials = [s["trial_id"] for s in splits if s["role"] in roles]
            batch = _to_scoring_batch(trials, features, view_name=view, cutoff_ms=cutoff)
            margins = model.score(batch)
            guess = [margins.classes[int(i)] for i in np.argmax(margins.scores, axis=1)]
            right = np.array([g == labels[t] for g, t in zip(guess, trials, strict=True)])
            known = np.array([labels[t] in pair for t in trials])
            return np.max(margins.scores, axis=1), right, known

        cell: dict[str, Any] = {"pair": list(pair), "view": view, "cutoff": cutoff}
        for name in ("logistic", "white_tree"):
            model, _ = load_model(study.bundle.read_model(name))
            threshold = best_threshold(*scored(model, ("calibration", "outsider_calibration")))
            scores, right, known = scored(model, ("test", "outsider_test"))
            peeked = [outcome(scores >= t, right, known) for t in np.unique(scores)]
            allowed = [
                o
                for o in peeked
                if o["outsiders_named"] <= 0.10 and (o["wrong_when_named"] or 0) <= 0.10
            ]
            cell[name] = {
                "forced_choice": float(right[known].mean()),
                "fine": outcome(scores >= threshold, right, known),
                "ceiling_coverage": max((o["coverage"] for o in allowed), default=0.0),
            }
        return cell


def main() -> None:
    traces = read_traces(Path(sys.argv[1]).expanduser(), pilot=False, workers=6)
    with ProcessPoolExecutor(6, initializer=analyse._share, initargs=(traces,)) as pool:
        grid = itertools.product(analyse.PAIRS, VIEWS, CUTOFFS)
        cells = [job.result() for job in [pool.submit(run_cell, *cell) for cell in grid]]
    Path(sys.argv[2]).write_text(json.dumps(cells, indent=1, sort_keys=True) + "\n")
    for name in ("logistic", "white_tree"):
        fine = sum(c[name]["fine"]["works"] for c in cells)
        possible = sum(c[name]["ceiling_coverage"] >= 0.20 for c in cells)
        print(f"{name}: works in {fine} of {len(cells)} cells; best case {possible}")


if __name__ == "__main__":
    main()
