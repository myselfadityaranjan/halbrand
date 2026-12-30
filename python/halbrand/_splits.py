"""Splits trials by task, and outsiders by the agent behind them."""

from __future__ import annotations

from collections import defaultdict
from typing import Any

from halbrand._bridge import assign_grouped_splits, sha256_hex

_OUTSIDER_ROLE = {
    "fit": "outsider_dev",
    "selection": "outsider_dev",
    "calibration": "outsider_calibration",
    "test": "outsider_test",
}
_ENOUGH_AGENTS = 3


def split_by_task_and_outsider(
    trials: list[tuple[dict[str, Any], str]], labels: dict[str, str], *, seed: int
) -> list[dict[str, Any]]:
    """Gives every task one split, and keeps the test outsiders unseen until the test.

    An outsider trial is used only if both its task and its agent belong to the same split. The
    rest are kept in the table as excluded, with the reason.
    """
    rows = assign_grouped_splits([(a["trial_id"], task) for a, task in trials], seed=seed)
    allowed = _roles_by_agent(
        {
            labels[a["trial_id"]]
            for a, _ in trials
            if a["planned_role"] == "outsider" and a["trial_id"] in labels
        },
        seed,
    )
    for (a, task), row in zip(trials, rows, strict=True):
        if a["planned_role"] != "outsider":
            continue
        agent = labels.get(a["trial_id"])
        role = _OUTSIDER_ROLE[row["role"]]
        row.update(role=role, group_id=f"{task}::outsider")
        if agent is None:
            row["excluded_reason"] = "outsider_agent_unknown"
        elif role not in allowed[agent]:
            row["excluded_reason"] = "outsider_agent_reserved_for_another_split"
    return rows


def _roles_by_agent(agents: set[str], seed: int) -> dict[str, set[str]]:
    ordered = sorted(agents, key=lambda agent: sha256_hex(f"{seed}:{agent}".encode()))
    test, dev, calibration = {"outsider_test"}, {"outsider_dev"}, {"outsider_calibration"}
    if len(ordered) >= _ENOUGH_AGENTS:
        turns = (test, dev, calibration)
        return {agent: turns[i % 3] for i, agent in enumerate(ordered)}
    # Development and calibration both come before the test, so they may share an agent.
    # With a single agent there is no unfamiliar one left to test.
    roles = {agent: dev | calibration for agent in ordered}
    if len(ordered) == 2:
        roles[ordered[0]] = test
    return roles


def outsider_warnings(
    outsiders: list[dict[str, Any]],
    labels: dict[str, str],
    roles: dict[str, str],
    *,
    expected: bool,
) -> list[str]:
    """Says what the outsider trials cannot show."""
    if not outsiders:
        if not expected:
            return []
        return [
            "no outsider trials: nothing here shows what happens with an unlisted agent; collect "
            "some, or set outside_candidate_test = false to study only the listed agents"
        ]
    warnings = []
    unlabelled = sum(a["trial_id"] not in labels for a in outsiders)
    if unlabelled:
        warnings.append(
            f"{unlabelled} outsider trials have no label naming their agent, so nothing shows "
            "whether the test agents are new"
        )
    agents: dict[str, set[str]] = defaultdict(set)
    for a in outsiders:
        tid = a["trial_id"]
        if tid in labels:
            agents[labels[tid]].update([roles[tid]] if tid in roles else [])
    if 0 < len(agents) < _ENOUGH_AGENTS:
        plural = "" if len(agents) == 1 else "s"
        effect = (
            "none is left for the test"
            if not any("outsider_test" in used for used in agents.values())
            else "the test says little about other unlisted agents"
        )
        warnings.append(
            f"{len(agents)} outsider agent{plural}: {effect}; use at least {_ENOUGH_AGENTS}"
        )
    reused = sorted(a for a, used in agents.items() if "outsider_test" in used and len(used) > 1)
    if reused:
        warnings.append(
            f"test outsiders are not new: {', '.join(reused)} also used before the test"
        )
    return warnings
