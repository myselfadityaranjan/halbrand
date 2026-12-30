"""How often would this design give an answer? Tries it on the traces of the first study.

    python studies/harness_check/export.py ~/halbrand-data/swe-bench trials.json
    python studies/sealed_test/power.py trials.json

Each try gives `halbrand check` some tasks and the sealed analysis as many others. To weaken the
harness effect, the two harness names are swapped for both agents in some of the tasks: in half of
them, nothing is left of it. This needs `pip install numpy scikit-learn`.
"""

from __future__ import annotations

import argparse
import itertools
import json
import random
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from typing import Any

import numpy as np
from analyse import SAYS, Runs, complete, score_comparison

import halbrand as hb
from halbrand._core import check_trials_json

SWAPPED = {"as before": 0.0, "moderate": 0.25, "none": 0.5}
AGREE = {("YES", "harness matters"), ("NO", "no large effect")}
CONTRADICT = {("NO", "harness matters"), ("YES", "no large effect")}

Key = tuple[str, str, str]
study: dict[str, Any] = {}
trials: dict[Key, dict[str, Any]] = {}
features: Runs = {}


def load(path: Path) -> None:
    """Reads the traces once per process."""
    study.update(json.loads(path.read_text()))
    for trial in study.pop("trials"):
        if trial["completed"] and trial["observations"]:
            key = trial["agent"], trial["harness"], trial["group"]
            trials[key] = trial
            features[key] = {cutoff: [] for cutoff in study["cutoffs"]}
    key_of = {trial["trial_id"]: key for key, trial in trials.items()}
    batch = [{k: t[k] for k in ("trial_id", "observations")} for t in trials.values()]
    for view, cutoff in itertools.product(study["views"], study["cutoffs"]):
        for item in hb.replay_and_extract_batch(batch, cutoff, view, options=study["extract"]):
            values = np.where(item["view"]["validity_mask"], item["view"]["values"], 0.0)
            features[key_of[item["trial_id"]]][cutoff].append(values)


def one(job: tuple[tuple[str, str], float, int, int]) -> tuple[str, str, list[float]]:
    pair, swapped, tasks, seed = job
    dice = random.Random(f"{pair} {swapped} {tasks} {seed}")
    harnesses = sorted({h for _, h, _ in trials})
    slots = list(itertools.product(pair, harnesses))
    known = complete(features, pair, harnesses)
    names = {t: harnesses[:: dice.choices((1, -1), (1 - swapped, swapped))[0]] for t in known}
    drawn = dice.sample(known, 2 * tasks)
    halves = [
        {(a, names[t][harnesses.index(h)], t): (a, h, t) for a, h in slots for t in half}
        for half in (drawn[:tasks], drawn[tasks:])
    ]
    # The versions belong to the real harness names, so they are left out.
    renamed = [
        {**trials[key], "harness": h, "harness_version": None}
        for (_, h, _), key in halves[0].items()
    ]
    asked = json.dumps({**study, "agents": list(pair), "trials": renamed})
    answer = json.loads(check_trials_json(asked)[0])["comparisons"][0]["answer"]
    development, sealed = ({new: features[key] for new, key in half.items()} for half in halves)
    found = score_comparison(development, sealed, pair, (harnesses[0], harnesses[1]))
    return SAYS[answer], found["sealed"], [d["drop"] for d in found["drops"]]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("trials", type=Path)
    parser.add_argument("--tasks", type=int, default=40, help="in each half")
    parser.add_argument("--tries", type=int, default=12, help="for each of the six pairs of agents")
    args = parser.parse_args()
    load(args.trials)
    # Opus 4.5 ran in only one harness that recorded its actions.
    agents = sorted(a for a in study["agents"] if len({h for b, h, _ in trials if a == b}) == 2)
    pairs = list(itertools.combinations(agents, 2))
    with ProcessPoolExecutor(6, initializer=load, initargs=(args.trials,)) as pool:
        for name, swapped in SWAPPED.items():
            jobs = [(p, swapped, args.tasks, seed) for p in pairs for seed in range(args.tries)]
            found = list(pool.map(one, jobs))
            drop = np.mean([drops for *_, drops in found], axis=0).max()
            agree, contradict = (
                sum((check, sealed) in what for check, sealed, _ in found)
                for what in (AGREE, CONTRADICT)
            )
            rest = f"contradict {contradict}, open {len(found) - agree - contradict}"
            print(f"{name:10} drop {drop:4.0%}  agree {agree}, {rest}")


if __name__ == "__main__":
    main()
