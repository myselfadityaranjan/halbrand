"""Tells whether a comparison between agents could be about the harness they ran in."""

from __future__ import annotations

import itertools
import textwrap
from collections import defaultdict
from collections.abc import Mapping
from typing import Any

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.model_selection import GroupKFold
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

# Fixed before the first study on real traces: see rule 4 in studies/swe_bench_harness/PLAN.md.
NOTABLE = 0.10
# With fewer, more verdicts on real traces are wrong or unclear: see studies/harness_check.
MIN_TASKS = 30
_FOLDS = 5
_DRAWS = 5000
_MOST_ROWS = 10

# What each verdict answers, finds and advises, from the most to the least serious.
MEANING = {
    "confounded": (
        "YES",
        "These agents have no completed runs in the same harness, so any difference between them "
        "could come from it.",
        "Run them in the same harness before comparing them.",
    ),
    "depends_on_harness": (
        "YES",
        "What sets these agents apart in one harness does not carry over to the other.",
        "Compare them within one harness at a time, and say which.",
    ),
    "no_runs": (
        "CAN'T TELL",
        "At least one of these agents has no completed run with recorded actions.",
        "Find out why. `halbrand import` lists the traces it could not read.",
    ),
    "one_harness": (
        "CAN'T TELL",
        "These agents have completed runs in only one shared harness, so nothing shows whether a "
        "difference holds elsewhere.",
        "Say which harness the comparison is about, or run both agents in a second one.",
    ),
    "too_few_tasks": (
        "CAN'T TELL",
        "Too few independent tasks were run by both agents in both harnesses.",
        f"Collect at least {MIN_TASKS} such tasks.",
    ),
    "unclear": (
        "CAN'T TELL",
        "The harness may matter, but these tasks do not settle it.",
        "Collect more tasks.",
    ),
    "no_difference": ("NO", "These agents act too much alike to tell apart.", ""),
    "holds": ("NO", "What sets these agents apart holds in both harnesses.", ""),
}
CLEAR = ("no_difference", "holds")

# (agent, harness, what else must match) -> trial
Runs = Mapping[tuple[str, str, tuple[Any, ...]], str]
# "view@cutoff" -> trial -> extracted view
Features = Mapping[str, Mapping[str, dict[str, Any]]]


def match_runs(
    trials: list[dict[str, Any]], labels: Mapping[str, str], context: Mapping[str, dict[str, Any]]
) -> dict[tuple[str, str, tuple[Any, ...]], str]:
    """Lines up runs of the same task and condition; repeated runs pair up in table order."""
    runs: dict[tuple[str, str, tuple[Any, ...]], str] = {}
    for a in trials:
        row = context[a["trial_id"]]
        slot = (labels[a["trial_id"]], row["runner"])
        task = (a["block_id"], row.get("condition") or "default")
        repeat = next(n for n in itertools.count() if (*slot, (*task, n)) not in runs)
        runs[(*slot, (*task, repeat))] = a["trial_id"]
    return runs


def check_harness(
    runs: Runs,
    groups: Mapping[str, str],
    features: Features,
    agents: list[str],
    *,
    seed: int,
) -> list[dict[str, Any]]:
    """Compares every pair of agents, once for each pair of harnesses that both of them used.

    `features` holds one table per view and cutoff, from trial to extracted view. A comparison uses
    the tables that have all of its trials. `groups` names the related trials that must stay on one
    side when a classifier is tested.
    """
    used = defaultdict(set)
    for agent, harness, _ in runs:
        used[agent].add(harness)
    rows = []
    for pair in itertools.combinations(agents, 2):
        shared = sorted(used[pair[0]] & used[pair[1]])
        if len(shared) < 2:
            unshared = "confounded" if all(used[agent] for agent in pair) else "no_runs"
            rows.append(
                {
                    "agents": list(pair),
                    "harnesses": shared,
                    "verdict": "one_harness" if shared else unshared,
                    "ran_in": {agent: sorted(used[agent]) for agent in pair},
                }
            )
            continue
        for harnesses in itertools.combinations(shared, 2):
            rows.append(
                {
                    "agents": list(pair),
                    "harnesses": list(harnesses),
                    **_compare(runs, groups, features, pair, harnesses, seed),
                }
            )
    return rows


def _compare(
    runs: Runs,
    groups: Mapping[str, str],
    features: Features,
    pair: tuple[str, str],
    harnesses: tuple[str, str],
    seed: int,
) -> dict[str, Any]:
    """How well the agents can be told apart, when a classifier stays in its harness or moves."""
    slots = list(itertools.product(pair, harnesses))
    # Only what both agents ran in both harnesses, so that nothing else differs.
    tasks = sorted(t for t in {t for _, _, t in runs} if all((*s, t) in runs for s in slots))
    task_groups = np.array([groups[runs[(*slots[0], t)]] for t in tasks])
    names = sorted(set(task_groups))
    if len(names) < MIN_TASKS:
        return {"verdict": "too_few_tasks", "tasks": len(names), "runs": 4 * len(tasks)}

    needed = {runs[(*s, t)] for s in slots for t in tasks}
    tables = {name: table for name, table in features.items() if needed <= table.keys()}
    y = np.repeat([0, 1], len(tasks))
    hits: dict[str, list[np.ndarray]] = {"same": [], "other": [], "both": []}
    folds = GroupKFold(_FOLDS, shuffle=True, random_state=seed)
    for table in tables.values():
        x = {
            h: np.array([_values(table[runs[agent, h, t]]) for agent in pair for t in tasks])
            for h in harnesses
        }
        for train, test in folds.split(tasks, groups=task_groups):
            fit_on, test_on = (np.concatenate([i, i + len(tasks)]) for i in (train, test))
            fitted = {h: _fit(x[h][fit_on], y[fit_on]) for h in harnesses}
            both = _fit(np.concatenate([x[h][fit_on] for h in harnesses]), np.tile(y[fit_on], 2))
            for here, there in (harnesses, harnesses[::-1]):
                for kind, model in (
                    ("same", fitted[here]),
                    ("other", fitted[there]),
                    ("both", both),
                ):
                    hit = np.full(len(y), np.nan)
                    hit[test_on] = model.predict(x[here][test_on]) == y[test_on]
                    hits[kind].append(hit)

    # One score per group of related tasks, so that the interval reflects independent evidence.
    member = np.array([np.tile(task_groups == name, 2) for name in names])
    score = {}
    for kind, found in hits.items():
        per_trial = np.nanmean(np.array(found), axis=0)
        score[kind] = np.array([per_trial[m].mean() for m in member])
    draws = np.random.default_rng(seed).integers(0, len(names), (_DRAWS, len(names)))

    def interval(values: np.ndarray) -> list[float]:
        return [float(q) for q in np.quantile(values[draws].mean(axis=1), [0.025, 0.975])]

    drop = score["same"] - score["other"]
    result = {
        "tasks": len(names),
        "runs": 4 * len(tasks),
        "accuracy": {kind: float(v.mean()) for kind, v in score.items()},
        "same_harness_interval": interval(score["same"]),
        "drop": float(drop.mean()),
        "drop_interval": interval(drop),
        "measured_on": list(tables),
    }
    return {"verdict": _verdict(result), **result}


def _verdict(result: dict[str, Any]) -> str:
    low, high = result["drop_interval"]
    if result["drop"] >= NOTABLE and low > 0:
        return "depends_on_harness"
    if result["same_harness_interval"][1] < 0.5 + NOTABLE:
        return "no_difference"
    if result["same_harness_interval"][0] > 0.5 and high < NOTABLE:
        return "holds"
    return "unclear"


def _values(view: dict[str, Any]) -> list[float]:
    return [v if ok else 0.0 for v, ok in zip(view["values"], view["validity_mask"], strict=True)]


def _fit(x: np.ndarray, y: np.ndarray) -> Any:
    return make_pipeline(StandardScaler(), LogisticRegression(max_iter=2000)).fit(x, y)


def worst(rows: list[dict[str, Any]]) -> str:
    verdicts: list[str] = [row["verdict"] for row in rows]
    return min(verdicts, key=list(MEANING).index)


def as_text(report: dict[str, Any]) -> str:
    """The whole check on one screen, with the most serious findings first."""
    lines = ["Could the harness explain the differences between these agents?"]
    for verdict, (answer, finding, advice) in MEANING.items():
        rows = [r for r in report["comparisons"] if r["verdict"] == verdict]
        if not rows:
            continue
        lines += ["", *textwrap.wrap(f"{answer}. {finding}", 96)]
        rows.sort(key=lambda r: -r.get("drop", 0.0))
        lines += _table(rows[:_MOST_ROWS])
        if len(rows) > _MOST_ROWS:
            lines.append(f"  ... and {len(rows) - _MOST_ROWS} more, listed with --json")
        if advice:
            lines.append(f"  -> {advice}")
    if any("accuracy" in r for r in report["comparisons"]):
        note = (
            "Within and across: how often a classifier tells the two agents apart when it learned "
            "in the same harness or in the other one. 50% is chance. "
        )
    else:
        note = ""
    note += "Only the type and order of actions count here, not which agent solves more tasks."
    if idle := report["without_actions"]:
        note += f" {idle} completed runs have no recorded actions and were left out."
    return "\n".join([*lines, "", *textwrap.wrap(note, 96)])


def _table(rows: list[dict[str, Any]]) -> list[str]:
    cells = [["Agents", "Harness", "Tasks", "Within", "Across"]]
    for row in rows:
        where = ", ".join(row["harnesses"]) or "; ".join(
            f"{agent}: {', '.join(found) or 'none'}" for agent, found in row["ran_in"].items()
        )
        scores = [f"{row['accuracy'][k]:.0%}" for k in ("same", "other")] if "drop" in row else []
        cells.append([" vs ".join(row["agents"]), where, str(row.get("tasks", "")), *scores])
    if "drop" not in rows[0]:
        cells[0] = cells[0][: 3 if "tasks" in rows[0] else 2]
    widths = [max(len(line[i]) for line in cells if i < len(line)) for i in range(len(cells[0]))]
    return [
        "  "
        + "  ".join(
            cell.ljust(width) if i < 2 else cell.rjust(width)
            for i, (cell, width) in enumerate(zip(line, widths, strict=False))
        ).rstrip()
        for line in cells
    ]
