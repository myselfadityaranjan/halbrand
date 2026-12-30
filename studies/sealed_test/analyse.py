"""Applies the rules of PLAN.md to the logs of the sealed test.

    python studies/sealed_test/analyse.py development DATA   # what `halbrand check` says
    python studies/sealed_test/analyse.py sealed DATA        # opens the sealed half, once

The first command refuses to start until the checksums of the sealed logs are committed, and the
second until the answers of the first are committed too. Both need `pip install numpy scikit-learn`.
"""

from __future__ import annotations

import argparse
import itertools
import json
import subprocess
import sys
import tempfile
from collections import Counter, defaultdict
from collections.abc import Iterable, Mapping
from pathlib import Path
from typing import Any

import numpy as np
from run import HARNESSES, HERE, checksums, refuse_second_runs
from sklearn.linear_model import LogisticRegression

import halbrand as hb
from halbrand.adapters import import_traces

DRAWS = 5000
SEED = 2026
MIN_TASKS = 30
NOTABLE = 0.10
SAYS = {"yes": "YES", "no": "NO", "cannot_tell": "CAN'T TELL"}

# (agent, harness, task) -> cutoff -> one row of numbers per view
Runs = dict[tuple[str, str, str], dict[int, list[np.ndarray]]]


def study(logs: Path, out: Path) -> hb.Study:
    """Every run in a folder of Harbor jobs, all of them open to `halbrand check`."""
    import_traces(logs, out, layout="harbor")
    return hb.Study(out)


def read_runs(found: hb.Study) -> Runs:
    """What the classifiers see of each completed run that has at least one action."""
    bundle = found.bundle
    config = bundle.read_study_config()
    agent = {row["trial_id"]: row["target"] for row in bundle.read_labels()}
    context = bundle.read_context()
    harness = {row["trial_id"]: row["runner"] for row in context}
    events = defaultdict(list)
    for event in bundle.read_observations():
        events[event["trial_id"]].append(event)
    slots = Counter((r["task_lineage"], agent[r["trial_id"]], r["runner"]) for r in context)
    if twice := sorted(slot for slot, n in slots.items() if n > 1):
        task, who, where = twice[0]
        raise SystemExit(f"there is more than one run of {task} by {who} in {where}")
    done = [
        a
        for a in bundle.read_assignments()
        if a["terminal_status"] == "completed" and events[a["trial_id"]]
    ]
    batch = [{"trial_id": a["trial_id"], "observations": events[a["trial_id"]]} for a in done]
    seen: dict[str, dict[int, list[np.ndarray]]] = defaultdict(lambda: defaultdict(list))
    for view, cutoff in itertools.product(config["views"], config["cutoffs_steps"]):
        for item in hb.replay_and_extract_batch(batch, cutoff, view, options=config["extract"]):
            values = np.where(item["view"]["validity_mask"], item["view"]["values"], 0.0)
            seen[item["trial_id"]][cutoff].append(values)
    return {(agent[t], harness[t], a["block_id"]): seen[t] for a in done for t in [a["trial_id"]]}


def complete(runs: Runs, pair: Iterable[str], harnesses: Iterable[str]) -> list[str]:
    """The tasks that both agents completed in all of these harnesses."""
    slots = list(itertools.product(pair, harnesses))
    return sorted(t for t in {t for _, _, t in runs} if all((a, h, t) in runs for a, h in slots))


def told_apart(
    development: Runs,
    sealed: Runs,
    pair: tuple[str, str],
    learn_in: tuple[str, ...],
    score_in: str,
    tasks: tuple[list[str], list[str]],
) -> np.ndarray:
    """Whether classifiers from the development tasks say which run is whose in each sealed task.

    One row per cutoff and one column per task. This is the question that `halbrand check` asks,
    written a second time and with another library, so that a mistake in one shows in the other.
    """
    learn, score = tasks

    def differences(runs: Runs, harness: str, names: list[str], at: tuple[int, int]) -> np.ndarray:
        cutoff, view = at
        first, second = ([runs[a, harness, t][cutoff][view] for t in names] for a in pair)
        return np.array(first) - np.array(second)

    def scale(harness: str, at: tuple[int, int]) -> np.ndarray:
        size = np.sqrt((differences(development, harness, learn, at) ** 2).mean(axis=0))
        return np.where(size > 0, size, 1.0)

    example = next(iter(development.values()))
    right = []
    for cutoff, views in example.items():
        votes = np.zeros(len(score))
        for at in ((cutoff, view) for view in range(len(views))):
            x = np.concatenate(
                [differences(development, h, learn, at) / scale(h, at) for h in learn_in]
            )
            # Each pair is shown both ways round, and so counts half.
            model = LogisticRegression(fit_intercept=False, max_iter=5000, tol=1e-8)
            both, half = np.concatenate([x, -x]), np.full(2 * len(x), 0.5)
            model.fit(both, np.repeat([1, 0], len(x)), sample_weight=half)
            votes += model.decision_function(
                differences(sealed, score_in, score, at) / scale(score_in, at)
            )
        right.append((np.sign(votes) + 1) / 2)
    return np.array(right)


def interval(values: np.ndarray, tests: int = 1) -> list[float]:
    """Holds for all of `tests` intervals together in 95 of 100 cases."""
    draws = np.random.default_rng(SEED).integers(0, len(values), (DRAWS, len(values)))
    tail = 0.025 / tests
    return [float(q) for q in np.quantile(values[draws].mean(axis=1), [tail, 1 - tail])]


def outcome(drops: list[dict[str, Any]]) -> str:
    if any(d["drop"] >= NOTABLE and d["interval"][0] > 0 for d in drops):
        return "harness matters"
    return "no large effect" if all(d["interval"][1] < NOTABLE for d in drops) else "open"


def score_comparison(
    development: Runs, sealed: Runs, pair: tuple[str, str], harnesses: tuple[str, str]
) -> dict[str, Any]:
    tasks = complete(development, pair, harnesses), complete(sealed, pair, harnesses)
    found = {"development_tasks": len(tasks[0]), "sealed_tasks": len(tasks[1])}
    if min(map(len, tasks)) < MIN_TASKS:
        return {"sealed": "open", **found}
    within, across = (
        np.mean(
            [
                told_apart(development, sealed, pair, (learn,), score, tasks)
                for learn, score in ways
            ],
            axis=0,
        )
        for ways in ([(h, h) for h in harnesses], [harnesses, harnesses[::-1]])
    )
    drops = [
        {
            "cutoff": cutoff,
            "within": float(w.mean()),
            "across": float(a.mean()),
            "drop": float((w - a).mean()),
            "interval": interval(w - a, tests=len(within)),
        }
        for cutoff, w, a in zip(next(iter(development.values())), within, across, strict=True)
    ]
    return {
        "sealed": outcome(drops),
        **found,
        "drops": drops,
        "drop": max(d["drop"] for d in drops),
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
            told_apart(development, sealed, tuple(pair), learn_in, left_out, tasks).mean(axis=0)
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
        missing = {"agents": list(agents), "harnesses": list(harnesses), "answer": "cannot_tell"}
        row = by_what.get((frozenset(agents), frozenset(harnesses)), missing)
        rows.append({"check": SAYS[row["answer"]], **row})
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
    refuse_second_runs(data / "runs" / "development")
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
