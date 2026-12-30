"""Runs the study in PLAN.md and applies its decision rules.

    python studies/swe_bench_harness/analyse.py ~/halbrand-data/swe-bench results.json

Add --pilot to run the same code on the pilot tasks instead.
"""

from __future__ import annotations

import argparse
import itertools
import json
import math
import os
import tempfile
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from statistics import mean, median
from typing import Any

os.environ.setdefault("OMP_NUM_THREADS", "1")

import numpy as np
from build import (
    CUTOFFS,
    HARNESSES,
    MODELS,
    SEED,
    VIEWS,
    VOCABULARIES,
    Traces,
    build_study,
    read_traces,
    study_toml,
)
from sklearn.linear_model import LogisticRegression
from sklearn.model_selection import KFold, cross_val_score
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

import halbrand as hb

PAIRS = list(itertools.combinations(MODELS, 2))
DEVELOPMENT = ("fit", "selection", "outsider_dev")
_traces: Traces = {}
CHECKS = ("notebook", "zero_strict", "zero_tolerant", "audit_strict", "audit_tolerant")


class Features:
    """What a model would see of every trial, for one view and cutoff."""

    def __init__(self, study: hb.Study, view: str, cutoff: int) -> None:
        observations: dict[str, list[dict[str, Any]]] = defaultdict(list)
        for o in study.bundle.read_observations():
            observations[o["trial_id"]].append(o)
        found = hb.replay_and_extract_batch(
            [
                {"trial_id": a["trial_id"], "observations": observations[a["trial_id"]]}
                for a in study.bundle.read_assignments()
            ],
            cutoff,
            view,
            options=study.bundle.read_study_config()["extract"],
        )
        self.view = {item["trial_id"]: item["view"] for item in found}

    def matrix(self, trials: list[str]) -> np.ndarray:
        rows = [
            [v if ok else 0.0 for v, ok in zip(f["values"], f["validity_mask"], strict=True)]
            for f in (self.view[t] for t in trials)
        ]
        return np.array(rows, dtype=float)


def regression() -> Any:
    return make_pipeline(StandardScaler(), LogisticRegression(max_iter=2000))


def repeats(keys: dict[str, str | None]) -> float:
    """Share of trials whose key also occurs on a different task."""
    tasks = defaultdict(set)
    for trial, key in keys.items():
        tasks[key].add(trial.split("/")[0])
    return mean(key is not None and len(tasks[key]) > 1 for key in keys.values())


def within(point: dict[str, Any], budget: int) -> bool | None:
    """Can the target be met within the budget? None if the solver could not settle it."""
    if point["status"] == "impossible":
        return False
    if point["minimum"] is not None:
        return point["minimum"] <= budget
    if point["at_most"] is not None and point["at_most"] <= budget:
        return True
    return False if point["at_least"] > budget else None


def run_cell(pair: tuple[str, str], vocabulary: str, view: str, cutoff: int) -> dict[str, Any]:
    """Every check and the outcome for one pair of listed models, view and cutoff."""
    with tempfile.TemporaryDirectory() as folder:
        study = build_study(Path(folder) / "s.hb", _traces, pair, vocabulary, view, cutoff)
        plan = study.plan()
        labels = {r["trial_id"]: r["target"] for r in study.bundle.read_labels()}
        dev = [
            s["trial_id"]
            for s in study.bundle.read_splits()
            if s["role"] in DEVELOPMENT and s["excluded_reason"] is None
        ]
        known = [t for t in dev if labels[t] in pair]
        dev_tasks = len({t.split("/")[0] for t in known})
        target = math.ceil(0.10 * dev_tasks)
        budget = math.floor(0.10 * (len(dev) - len(known)))
        tolerance = math.floor(0.05 * len(known))
        points = {
            "strict": solve(study, pair, vocabulary, view, cutoff, target, budget, 0),
            "tolerant": solve(study, pair, vocabulary, view, cutoff, target, budget, tolerance),
        }

        features = Features(study, view, cutoff)
        usable = [t for t in known if features.view[t]["state"] == "issued"]
        y = [labels[t] for t in usable]
        larger = max(Counter(y).values()) / len(y)
        folds = KFold(5, shuffle=True, random_state=SEED)
        accuracy = float(
            cross_val_score(regression(), features.matrix(usable), y, cv=folds).mean()
        )

        chosen = study.train()["selected_model"]
        result = study.evaluate()["models"][chosen]
        coverage = result["scorecard"]["known"]["coverage"]
        wrong = result["scorecard"]["known"]["selective_error"]
        outsiders_named = result["scorecard"]["outsider"]["naming_rate_assigned"]
        return {
            "pair": list(pair),
            "vocabulary": vocabulary,
            "view": view,
            "cutoff": cutoff,
            "development": {
                "tasks": dev_tasks,
                "outsider_trials": len(dev) - len(known),
                "target": target,
                "budget": budget,
                "tolerance": tolerance,
            },
            "repeats": {
                kind: repeats({t: features.view[t][kind] for t in dev})
                for kind in ("input_key", "exact_key")
            },
            "minimum": {name: point["minimum"] for name, point in points.items()},
            "checks": {
                "notebook": accuracy >= larger + 0.10,
                "zero_strict": within(points["strict"], 0),
                "zero_tolerant": within(points["tolerant"], 0),
                "audit_strict": within(points["strict"], budget),
                "audit_tolerant": within(points["tolerant"], budget),
            },
            "notebook": {"accuracy": accuracy, "larger_class": larger},
            "context_shortcut_accuracy": plan["context_shortcut_accuracy"],
            "test": {
                "model": chosen,
                "gate": result["gate"]["status"],
                "coverage": coverage,
                "wrong_when_named": wrong,
                "outsiders_named": outsiders_named,
            },
            "works": coverage >= 0.20
            and wrong is not None
            and wrong <= 0.10
            and outsiders_named <= 0.10,
        }


def solve(
    study: hb.Study,
    pair: tuple[str, str],
    vocabulary: str,
    view: str,
    cutoff: int,
    target: int,
    budget: int,
    errors: int,
) -> dict[str, Any]:
    """The audit's answer at the target, with more time if a check is still open."""
    for seconds in (5, 120):
        toml = study_toml(pair, vocabulary, view, cutoff, solver_seconds=seconds)
        study.bundle.study_toml_path.write_text(toml, encoding="utf-8")
        study.plan()
        audit = study.audit(target=target, budget=budget, max_known_errors=errors)
        curve = audit["views"][f"{view}@{cutoff}"]["feature_vector"]["frontier"]["curve"]
        if all(within(curve[target], allowed) is not None for allowed in (0, budget)):
            break
    return curve[target]


def run_harness_test(pair: tuple[str, str]) -> dict[str, Any]:
    """Forced-choice accuracy when the harness changes between training and test."""
    per_task: dict[str, dict[str, list[bool]]] = defaultdict(lambda: defaultdict(list))
    by_cell = []
    for view in VIEWS:
        with tempfile.TemporaryDirectory() as folder:
            study = build_study(
                Path(folder) / "s.hb", _traces, pair, "shared", view, CUTOFFS[-1]
            )
            study.plan()
            labels = {r["trial_id"]: r["target"] for r in study.bundle.read_labels()}
            test = {s["trial_id"] for s in study.bundle.read_splits() if s["role"] == "test"}
            trials: dict[tuple[str, bool], list[str]] = defaultdict(list)
            for t, model in labels.items():
                if model in pair:
                    trials[t.split("/")[1], t in test].append(t)
            for cutoff in CUTOFFS:
                features = Features(study, view, cutoff)
                fitted = {}
                for name in (*HARNESSES, "both"):
                    used = HARNESSES if name == "both" else (name,)
                    rows = [t for h in used for t in trials[h, False]]
                    y = [labels[t] for t in rows]
                    fitted[name] = regression().fit(features.matrix(rows), y)
                scores = defaultdict(list)
                for harness, other in (HARNESSES, HARNESSES[::-1]):
                    rows = trials[harness, True]
                    x = features.matrix(rows)
                    for kind, source in (("same", harness), ("other", other), ("both", "both")):
                        for t, guess in zip(rows, fitted[source].predict(x), strict=True):
                            per_task[t.split("/")[0]][kind].append(guess == labels[t])
                            scores[kind].append(guess == labels[t])
                accuracy = {k: float(np.mean(v)) for k, v in scores.items()}
                by_cell.append({"view": view, "cutoff": cutoff, **accuracy})
    tasks = sorted(per_task)
    table = {
        k: np.array([np.mean(per_task[t][k]) for t in tasks]) for k in ("same", "other", "both")
    }
    drops = table["same"] - table["other"]
    draws = np.random.default_rng(SEED).integers(0, len(tasks), (5000, len(tasks)))
    low, high = np.quantile(drops[draws].mean(axis=1), [0.025, 0.975])
    return {
        "pair": list(pair),
        "test_tasks": len(tasks),
        "accuracy": {k: float(v.mean()) for k, v in table.items()},
        "drop": float(drops.mean()),
        "interval": [float(low), float(high)],
        "shortcut": bool(drops.mean() >= 0.10 and low > 0),
        "cells": by_cell,
    }


def balanced_accuracy(cells: list[dict], check: str) -> float | None:
    """Mean of the hit rates on cells that work and cells that do not."""
    rates = []
    for works in (True, False):
        answers = [c["checks"][check] for c in cells if c["works"] == works]
        if not answers:
            return None
        rates.append(mean(a is works for a in answers))
    return mean(rates)


def decide(cells: list[dict], harness: list[dict]) -> dict[str, Any]:
    """Applies the rules in PLAN.md to the shared-vocabulary cells."""
    shared = [c for c in cells if c["vocabulary"] == "shared"]
    share = {
        kind: {
            view: {
                str(cutoff): median(
                    c["repeats"][kind]
                    for c in shared
                    if (c["view"], c["cutoff"]) == (view, cutoff)
                )
                for cutoff in CUTOFFS
            }
            for view in VIEWS
        }
        for kind in ("input_key", "exact_key")
    }
    differ = [
        c for c in shared if c["checks"]["audit_tolerant"] != c["checks"]["zero_tolerant"]
    ]
    scores = {check: balanced_accuracy(shared, check) for check in CHECKS}
    best_other = max(scores["notebook"] or 0, scores["zero_tolerant"] or 0)
    ahead = scores["audit_tolerant"] is not None and (
        scores["audit_tolerant"] >= best_other + 0.10
    )
    enough = len(differ) >= 0.10 * len(shared)
    return {
        "1_repeats": {
            "median_share": share,
            "retired_views": [v for v, s in share["input_key"].items() if max(s.values()) < 0.10],
        },
        "2_difference": {
            "cells": len(shared),
            "differ": len(differ),
            "drop_optimizer": not enough,
        },
        "3_being_right": {
            "cells_that_work": sum(c["works"] for c in shared),
            "said_yes": {k: sum(c["checks"][k] is True for c in shared) for k in CHECKS},
            "unsettled": {k: sum(c["checks"][k] is None for c in shared) for k in CHECKS},
            "balanced_accuracy": scores,
            "audit_is_headline": enough and ahead,
        },
        "4_harness": {
            "pairs_with_shortcut": sum(h["shortcut"] for h in harness),
            "pairs": len(harness),
        },
    }


def _share(traces: Traces) -> None:
    """Gives each worker its own copy of the traces once."""
    _traces.update(traces)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--pilot", action="store_true")
    parser.add_argument("--workers", type=int, default=10)
    args = parser.parse_args()

    traces = read_traces(args.data.expanduser(), pilot=args.pilot, workers=args.workers)
    print(f"{len(traces)} traces, {len({t for t, _, _ in traces})} tasks", flush=True)
    with ProcessPoolExecutor(args.workers, initializer=_share, initargs=(traces,)) as pool:
        tests = [pool.submit(run_harness_test, pair) for pair in PAIRS]
        jobs = [
            pool.submit(run_cell, *cell)
            for cell in itertools.product(PAIRS, VOCABULARIES, VIEWS, CUTOFFS)
        ]
        cells = [job.result() for job in jobs]
        harness = [job.result() for job in tests]
    results = {
        "tasks": len({t for t, _, _ in traces}),
        "traces": len(traces),
        "decisions": decide(cells, harness),
        "harness": harness,
        "cells": cells,
    }
    args.out.write_text(json.dumps(results, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps(results["decisions"], indent=1))


if __name__ == "__main__":
    main()
