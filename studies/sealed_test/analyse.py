"""Applies the rules of PLAN.md to the logs of the sealed test.

    python studies/sealed_test/analyse.py development DATA   # what `halbrand check` says
    python studies/sealed_test/analyse.py sealed DATA        # opens the sealed half, once

The first command refuses to start until the checksums of the sealed logs are committed, and the
second until the answers of the first are committed too.
"""

from __future__ import annotations

import argparse
import itertools
import json
import subprocess
import sys
import tempfile
from collections import defaultdict
from collections.abc import Iterable, Mapping
from pathlib import Path
from typing import Any

import numpy as np
from run import HARNESSES, HERE, checksums

import halbrand as hb
from halbrand._harness import MIN_TASKS, NOTABLE, _fit, _values
from halbrand.adapters import import_traces

DRAWS = 5000
SEED = 2026
SAYS = {"depends_on_harness": "YES", "holds": "NO", "no_difference": "NO"}

# (agent, harness, task) -> one row of numbers per view and cutoff
Runs = dict[tuple[str, str, str], list[list[float]]]


def study(logs: Path, out: Path) -> hb.Study:
    """Every completed run in a folder of Harbor jobs, all of them open to `halbrand check`."""
    import_traces(logs, out, layout="harbor")
    found = hb.Study(out)
    found.bundle.write_splits(
        [
            {"trial_id": a["trial_id"], "group_id": a["block_id"], "role": "fit"}
            for a in found.bundle.read_assignments()
        ]
    )
    return found


def read_runs(found: hb.Study) -> Runs:
    """What the classifiers see of each completed run that has at least one action."""
    bundle = found.bundle
    config = bundle.read_study_config()
    agent = {row["trial_id"]: row["target"] for row in bundle.read_labels()}
    harness = {row["trial_id"]: row["runner"] for row in bundle.read_context()}
    events = defaultdict(list)
    for event in bundle.read_observations():
        events[event["trial_id"]].append(event)
    done = [
        a
        for a in bundle.read_assignments()
        if a["terminal_status"] == "completed" and events[a["trial_id"]]
    ]
    batch = [{"trial_id": a["trial_id"], "observations": events[a["trial_id"]]} for a in done]
    views: dict[str, list[list[float]]] = defaultdict(list)
    for view, cutoff in itertools.product(config["views"], config["cutoffs_steps"]):
        for item in hb.replay_and_extract_batch(batch, cutoff, view, options=config["extract"]):
            views[item["trial_id"]].append(_values(item["view"]))
    return {(agent[t], harness[t], a["block_id"]): views[t] for a in done for t in [a["trial_id"]]}


def complete(runs: Runs, pair: Iterable[str], harnesses: Iterable[str]) -> list[str]:
    """The tasks that both agents completed in all of these harnesses."""
    slots = list(itertools.product(pair, harnesses))
    return sorted(t for t in {t for _, _, t in runs} if all((a, h, t) in runs for a, h in slots))


def accuracy(
    development: Runs,
    sealed: Runs,
    pair: tuple[str, str],
    learn_in: tuple[str, ...],
    score_in: str,
    tasks: tuple[list[str], list[str]],
) -> np.ndarray:
    """For each sealed task, how often classifiers from the development tasks name the agent."""
    learn, score = tasks
    hits = []
    for view in range(len(next(iter(development.values())))):
        x = [development[a, h, t][view] for h in learn_in for a in pair for t in learn]
        y = np.tile(np.repeat([0, 1], len(learn)), len(learn_in))
        asked = [sealed[a, score_in, t][view] for a in pair for t in score]
        truth = np.repeat([0, 1], len(score))
        hits.append(_fit(np.array(x), y).predict(np.array(asked)) == truth)
    return np.mean(hits, axis=0).reshape(2, -1).mean(axis=0)


def interval(values: np.ndarray) -> list[float]:
    draws = np.random.default_rng(SEED).integers(0, len(values), (DRAWS, len(values)))
    return [float(q) for q in np.nanquantile(np.nanmean(values[draws], axis=1), [0.025, 0.975])]


def outcome(drop: float, low: float, high: float) -> str:
    if drop >= NOTABLE and low > 0:
        return "harness matters"
    return "no large effect" if high < NOTABLE else "open"


def score_comparison(
    development: Runs, sealed: Runs, pair: tuple[str, str], harnesses: tuple[str, str]
) -> dict[str, Any]:
    tasks = complete(development, pair, harnesses), complete(sealed, pair, harnesses)
    found = {"development_tasks": len(tasks[0]), "sealed_tasks": len(tasks[1])}
    if min(map(len, tasks)) < MIN_TASKS:
        return {"sealed": "open", **found}
    same, other = (
        np.mean(
            [accuracy(development, sealed, pair, (learn,), score, tasks) for learn, score in ways],
            axis=0,
        )
        for ways in ([(h, h) for h in harnesses], [harnesses, harnesses[::-1]])
    )
    low, high = interval(same - other)
    drop = float((same - other).mean())
    return {
        "sealed": outcome(drop, low, high),
        **found,
        "same_harness": float(same.mean()),
        "other_harness": float(other.mean()),
        "drop": drop,
        "drop_interval": [low, high],
    }


def third_harness(development: Runs, sealed: Runs, rows: list[dict[str, Any]]) -> dict[str, Any]:
    """Question 3: does training in two harnesses carry over to one that was left out?"""
    matters = {
        (*row["agents"], h)
        for row in rows
        if row["sealed"] == "harness matters"
        for h in row["harnesses"]
    }
    harnesses = sorted({h for _, h, _ in development})
    names = sorted({t for _, _, t in sealed})
    gaps, gains, cases = [], [], []
    for *pair, left_out in sorted(matters):
        others = tuple(h for h in harnesses if h != left_out)
        tasks = complete(development, pair, harnesses), complete(sealed, pair, harnesses)
        if len(others) != 2 or min(map(len, tasks)) < MIN_TASKS:
            continue
        there, both, first, second = (
            accuracy(development, sealed, tuple(pair), learn_in, left_out, tasks)
            for learn_in in ((left_out,), others, others[:1], others[1:])
        )
        one = (first + second) / 2
        for values, into in ((there - one, gaps), (both - one, gains)):
            row = np.full(len(names), np.nan)
            row[[names.index(t) for t in tasks[1]]] = values
            into.append(row)
        found = {"gap": float((there - one).mean()), "gain": float((both - one).mean())}
        cases.append({"agents": pair, "left_out": left_out, **found})
    if not cases:
        return {"answer": "not answered", "cases": []}
    # One value per task, so that the interval treats a task's cases as one piece of evidence.
    kept = ~np.isnan(gaps).all(axis=0)
    gap, gain = (np.nanmean(np.array(rows)[:, kept], axis=0) for rows in (gaps, gains))
    return {
        **judge_third(float(gap.mean()), float(gain.mean()), interval(gain)),
        "gap": float(gap.mean()),
        "gain": float(gain.mean()),
        "gain_interval": interval(gain),
        "cases": cases,
    }


def judge_third(gap: float, gain: float, gain_interval: list[float]) -> dict[str, Any]:
    if gap <= 0:
        return {"answer": "not answered"}
    enough = gain >= gap / 2 and gain_interval[0] > 0
    return {"answer": "carries over" if enough else "not enough", "share_closed": gain / gap}


def judge(rows: list[Mapping[str, Any]]) -> dict[str, Any]:
    """Questions 1 and 2, from each comparison's `check` and `sealed` answers."""
    n = len(rows)
    matters = sum(r["sealed"] == "harness matters" for r in rows)
    small = sum(r["sealed"] == "no large effect" for r in rows)
    settled = [r for r in rows if r["check"] in ("YES", "NO") and r["sealed"] != "open"]
    wrong = sum((r["check"] == "YES") != (r["sealed"] == "harness matters") for r in settled)
    if 2 * matters >= n:
        real = "real"
    elif 6 * matters <= n and 2 * small >= n:
        real = "did not repeat"
    else:
        real = "mixed"
    if wrong >= 2:
        trusted = "loses the headline"
    else:
        trusted = "trusted" if 2 * len(settled) >= n else "unconfirmed"
    return {
        "comparisons": n,
        "harness_matters": matters,
        "no_large_effect": small,
        "settled": len(settled),
        "contradictions": wrong,
        "harness_effect": real,
        "check": trusted,
    }


def planned(found: list[dict[str, Any]], models: list[str]) -> list[dict[str, Any]]:
    """One row per planned comparison, since the check leaves out those that have no runs."""
    by_what = {(frozenset(r["agents"]), frozenset(r["harnesses"])): r for r in found}
    pairs = itertools.combinations(models, 2), itertools.combinations(HARNESSES, 2)
    rows = []
    for agents, harnesses in itertools.product(*pairs):
        missing = {"agents": list(agents), "harnesses": list(harnesses), "verdict": "no_runs"}
        row = by_what.get((frozenset(agents), frozenset(harnesses)), missing)
        rows.append({"check": SAYS.get(row["verdict"], "CAN'T TELL"), **row})
    return rows


def _committed(path: Path) -> bool:
    def git(*words: str) -> str:
        return subprocess.run(
            ["git", *words, "--", path.name], cwd=path.parent, capture_output=True, text=True
        ).stdout

    return bool(git("ls-files")) and not git("status", "--porcelain")


def _require(out: Path, names: list[str], rehearsal: bool) -> None:
    paths = [out / name for name in names]
    if missing := [p.name for p in paths if not p.exists() or not (rehearsal or _committed(p))]:
        raise SystemExit(f"commit {' and '.join(missing)} first")


def develop(data: Path, out: Path, *, rehearsal: bool = False) -> list[dict[str, Any]]:
    _require(out, ["sealed_sums.json"], rehearsal)
    with tempfile.TemporaryDirectory() as scratch:
        report = study(data / "runs" / "development", Path(scratch) / "d.hb").check()
    rows = planned(report["comparisons"], json.loads((out / "pilot.json").read_text())["models"])
    (out / "development.json").write_text(json.dumps(rows, indent=1) + "\n")
    return rows


def open_sealed(data: Path, out: Path, *, rehearsal: bool = False) -> dict[str, Any]:
    if (out / "results.json").exists():
        raise SystemExit("the sealed half has been opened already: see results.json")
    _require(out, ["development.json", "sealed_sums.json"], rehearsal)
    if json.loads((out / "sealed_sums.json").read_text()) != checksums(data / "runs" / "sealed"):
        raise SystemExit("the sealed logs are not the ones in sealed_sums.json")
    rows = json.loads((out / "development.json").read_text())
    with tempfile.TemporaryDirectory() as scratch:
        development, sealed = (
            read_runs(study(data / "runs" / half, Path(scratch) / f"{half}.hb"))
            for half in ("development", "sealed")
        )
    for row in rows:
        pair, harnesses = tuple(row["agents"]), tuple(row["harnesses"])
        row |= score_comparison(development, sealed, pair, harnesses)
    found = {
        **judge(rows),
        "third_harness": third_harness(development, sealed, rows),
        "rows": rows,
    }
    (out / "results.json").write_text(json.dumps(found, indent=1) + "\n")
    return found


def as_table(rows: list[dict[str, Any]]) -> str:
    lines = [f"{'Agents':52} {'Harnesses':30} {'Check':10} {'Sealed':16} Drop"]
    for r in rows:
        drop = f"{r['drop']:+.0%}" if "drop" in r else ""
        pair, harnesses = " vs ".join(r["agents"]), ", ".join(r["harnesses"])
        lines.append(f"{pair:52} {harnesses:30} {r['check']:10} {r.get('sealed', ''):16} {drop}")
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("half", choices=("development", "sealed"))
    parser.add_argument("data", type=Path)
    args = parser.parse_args()
    data = args.data.expanduser().resolve()
    if args.half == "development":
        print(as_table(develop(data, HERE)))
        return
    found = open_sealed(data, HERE)
    print(as_table(found.pop("rows")))
    print(json.dumps(found, indent=1))


if __name__ == "__main__":
    sys.exit(main())
