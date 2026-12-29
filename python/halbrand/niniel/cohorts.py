"""Deterministic synthetic cohorts and study presets for Halbrand (`niniel`).

All cohorts are strictly artificial and content-free, using default seed `111`.
Includes exact reproductions of the Blueprint companion lab plus a 9-agent
cross-runner suite, 3/7/9 experimental configurations, and the `grey_havens`
archival evaluation dataset.
"""

from __future__ import annotations

import statistics
from typing import Any, Literal

import numpy as np

DEFAULT_SEED = 111


def experiment_preset(
    candidate_count: Literal[3, 7, 9] = 9,
    *,
    seed: int = DEFAULT_SEED,
) -> str:
    """Returns a valid `study.toml` v1 preset for 3, 7, or 9 synthetic candidates."""
    if candidate_count not in (3, 7, 9):
        raise ValueError("preset candidate_count must be one of 3, 7, or 9")
    candidates = [f"agent-{i:02d}" for i in range(1, candidate_count + 1)]
    cand_toml = ", ".join(f'"{c}"' for c in candidates)
    return f"""version = 1
recipe = "agent"
claim = "model_family"
candidates = [{cand_toml}]
vary = ["runner", "task_family", "action_limit"]
group_by = ["application_family", "task_lineage"]
views = ["counts_v1", "counts_bit_v1", "path_v1", "order_v1"]
cutoffs_ms = [450, 800]
primary = "path_v1@800"
outside_candidate_test = true
seed = {seed}

[audit]
min_complete_blocks = 1
max_known_errors = 0
max_outside_names = 0
solver_width_cap = 16
"""


def east_west_panel() -> dict[str, Any]:
    """Exact 12-row East/West synthetic development table from Blueprint pp. 19-21."""
    raw = {
        ("east", "A", "X"): ("R", "O", "R"),
        ("east", "A", "Y"): ("O", "R", "O"),
        ("east", "B", "X"): ("P", "R", "O"),
        ("east", "B", "Y"): ("P", "O", "R"),
        ("east", "C", "X"): ("W", "R", "O"),
        ("east", "C", "Y"): ("O", "O", "R"),
        ("west", "A", "X"): ("S", "O", "R"),
        ("west", "A", "Y"): ("R", "R", "O"),
        ("west", "B", "X"): ("P", "O", "R"),
        ("west", "B", "Y"): ("P", "R", "O"),
        ("west", "C", "X"): ("S", "R", "O"),
        ("west", "C", "Y"): ("W", "O", "R"),
    }
    times = (200, 550, 760)
    assignments: list[dict[str, Any]] = []
    observations: list[dict[str, Any]] = []
    context: list[dict[str, Any]] = []
    labels: list[dict[str, Any]] = []

    for (block, actor, runner), events in sorted(raw.items()):
        tid = f"{block}/{actor}/{runner}"
        role = "outsider" if actor == "C" else "known"
        assignments.append(
            {
                "trial_id": tid,
                "block_id": block,
                "planned_role": role,
                "source_revision": "east-west-v1",
                "started_ms": 0,
                "terminal_status": "completed",
            }
        )
        context.append(
            {
                "trial_id": tid,
                "task_lineage": block,
                "application_family": "synthetic_booking",
                "runner": runner,
                "input_mode": "programmatic",
                "condition": "default",
                "platform": "synthetic",
                "protocol": "east_west",
                "source_granularity": "event_stream",
            }
        )
        labels.append(
            {
                "trial_id": tid,
                "interval_start_ms": 0,
                "interval_end_ms": 800,
                "target": actor,
                "source": "verified_lab",
                "confidence": 1.0,
            }
        )
        for seq, (kind, avail) in enumerate(zip(events, times, strict=True)):
            observations.append(
                {
                    "trial_id": tid,
                    "stream_id": "main",
                    "seq": seq,
                    "event_kind": kind,
                    "occurred_ms": avail - 10,
                    "available_ms": avail,
                    "clock_domain": "service_availability",
                    "unit": "count",
                    "segment_id": 0,
                    "input_mode": "programmatic",
                    "quality_flags": [],
                    "revision": 1,
                }
            )
    return {
        "raw": raw,
        "assignments": assignments,
        "observations": observations,
        "context": context,
        "labels": labels,
        "vocabulary": ["O", "P", "R", "S", "W"],
    }


def companion_agent_cohort(
    *,
    fit_blocks: int = 40,
    test_blocks: int = 20,
    calibration_blocks: int = 20,
) -> dict[str, Any]:
    """Exact reproduction of Blueprint pp. 35-36 & `halbrand-lab/lab.py` agent cohort.

    The fit, test and outsider-test trials are the blueprint's. Calibration trials and the
    outsiders D (development) and E (calibration) are added so that every stage has data.
    """
    outsider_paths = {
        "C": (("read", "open"), ("open", "open")),
        "D": (("open", "read"), ("read", "read")),
        "E": (("read", "open"), ("read", "read")),
    }
    assignments: list[dict[str, Any]] = []
    observations: list[dict[str, Any]] = []
    context: list[dict[str, Any]] = []
    labels: list[dict[str, Any]] = []
    splits: list[dict[str, Any]] = []

    def emit(split_name: str, role_name: str, n_blocks: int, agents: tuple[str, ...]) -> None:
        for i in range(n_blocks):
            block_id = f"{split_name}-{i:05d}"
            for agent in agents:
                for runner in ("X", "Y"):
                    tid = f"{block_id}/{agent}/{runner}"
                    if agent in outsider_paths:
                        path = outsider_paths[agent][i % 2]
                        planned = "outsider"
                    else:
                        usual = (agent == "A") != (i % 5 == 0)
                        path = ("read", "open") if usual else ("open", "read")
                        planned = "known"

                    seq_items: list[tuple[int, str]] = [(70, "point")]
                    if runner == "Y":
                        seq_items.append((140, "point"))
                    seq_items.extend([(300, path[0]), (600, path[1])])

                    assignments.append(
                        {
                            "trial_id": tid,
                            "block_id": block_id,
                            "planned_role": planned,
                            "source_revision": "companion-v1",
                            "started_ms": 0,
                            "terminal_status": "completed",
                        }
                    )
                    context.append(
                        {
                            "trial_id": tid,
                            "task_lineage": block_id,
                            "application_family": "synthetic_web",
                            "runner": runner,
                            "input_mode": "programmatic",
                            "condition": "default",
                            "platform": "synthetic",
                            "protocol": "companion",
                            "source_granularity": "event_stream",
                        }
                    )
                    labels.append(
                        {
                            "trial_id": tid,
                            "interval_start_ms": 0,
                            "interval_end_ms": 800,
                            "target": agent,
                            "source": "verified_lab",
                            "confidence": 1.0,
                        }
                    )
                    splits.append(
                        {
                            "trial_id": tid,
                            "group_id": block_id,
                            "role": role_name,
                            "excluded_reason": None,
                        }
                    )
                    for seq, (avail, kind) in enumerate(seq_items):
                        observations.append(
                            {
                                "trial_id": tid,
                                "stream_id": "main",
                                "seq": seq,
                                "event_kind": kind,
                                "occurred_ms": avail - 10,
                                "available_ms": avail,
                                "clock_domain": "service_availability",
                                "unit": "count",
                                "segment_id": 0,
                                "input_mode": "programmatic",
                                "quality_flags": [],
                                "revision": 1,
                            }
                        )

    emit("fit", "fit", fit_blocks, ("A", "B"))
    emit("test", "test", test_blocks, ("A", "B"))
    emit("outsider", "outsider_test", test_blocks, ("C",))
    emit("calibration", "calibration", calibration_blocks, ("A", "B"))
    emit("outsider-dev", "outsider_dev", calibration_blocks, ("D",))
    emit("outsider-cal", "outsider_calibration", calibration_blocks, ("E",))

    study_toml = f"""version = 1
recipe = "agent"
claim = "model_family"
candidates = ["A", "B"]
vary = ["runner"]
group_by = ["task_lineage"]
views = ["counts_v1", "path_v1", "order_v1"]
cutoffs_ms = [450, 800]
primary = "path_v1@800"
outside_candidate_test = true
seed = {DEFAULT_SEED}
"""
    return {
        "study_toml": study_toml,
        "assignments": assignments,
        "observations": observations,
        "context": context,
        "labels": labels,
        "splits": splits,
    }


def companion_continuity_cohort(
    *,
    people_per_cohort: int = 30,
    min_samples: int = 3,
    shift: int = 6,
) -> dict[str, Any]:
    """Exact reproduction of Blueprint pp. 22 & 37 synthetic 1-to-1 continuity cohorts."""

    def synthetic_profile(i: int, split: str) -> list[int]:
        center = 60 + ((7 * i + (3 if split == "dev" else 0)) % 31)
        return [center - 2, center, center + 1]

    def build_comparisons(split: str, offset: int) -> list[tuple[bool, int | None]]:
        ids = [(split, i) for i in range(people_per_cohort)]
        templates = {u: int(statistics.median(synthetic_profile(u[1], split))) for u in ids}
        out: list[tuple[bool, int | None]] = []
        for target in ids:
            i = target[1]
            for probe in (target, ids[(i + 1) % people_per_cohort]):
                delta = ((probe[1] * 5 + (2 if split == "dev" else 1)) % 9) - 4
                measured = templates[probe] + delta + offset
                samples = [measured - 1, measured, measured + 1]
                if probe[1] % 11 == 0:
                    samples = samples[:1]
                dist = (
                    None
                    if len(samples) < min_samples
                    else abs(int(statistics.median(samples)) - templates[target])
                )
                out.append((probe == target, dist))
        return out

    dev_0 = build_comparisons("dev", 0)
    dev_shift = build_comparisons("dev", shift)
    eval_0 = build_comparisons("eval", 0)
    eval_shift = build_comparisons("eval", shift)

    # Also prepare genuine/nonmate maps for Rust estel profile_threshold_gap
    genuine: dict[str, list[int]] = {}
    nonmates: dict[str, int] = {}
    for idx, pair in enumerate(zip(dev_0, dev_shift, strict=True)):
        if pair[0][0]:
            if pair[0][1] is not None and pair[1][1] is not None:
                genuine[str(idx // 2)] = [int(pair[0][1]), int(pair[1][1])]
        else:
            for cond_i, (_, d) in enumerate(pair):
                if d is not None:
                    nonmates[f"{idx // 2}/{cond_i}"] = int(d)

    return {
        "dev_familiar": dev_0,
        "dev_shifted": dev_shift,
        "eval_familiar": eval_0,
        "eval_shifted": eval_shift,
        "gap_genuine": genuine,
        "gap_nonmates": nonmates,
        "assigned_pairs": people_per_cohort,
        "assigned_nonmates": 2 * people_per_cohort,
    }


def nine_agent_benchmark(
    *,
    blocks: int = 30,
    runners: tuple[str, ...] = ("runner-1", "runner-2", "runner-3"),
    seed: int = DEFAULT_SEED,
) -> dict[str, Any]:
    """9-agent cross-runner synthetic study (`seed = 111`) with three outsider agents."""
    rng = np.random.default_rng(seed)
    candidates = [f"agent-{i:02d}" for i in range(1, 10)]
    # Each of the 9 agents has a distinct canonical 3-step action signature (with stochastic noise)
    signatures = [
        ("read", "open", "read"),
        ("read", "read", "open"),
        ("open", "read", "open"),
        ("open", "open", "read"),
        ("read", "scroll", "open"),
        ("scroll", "read", "open"),
        ("open", "scroll", "read"),
        ("scroll", "open", "read"),
        ("read", "wait", "open"),
    ]
    outsider_signatures = {
        "agent-outsider-1": ("wait", "scroll", "wait"),
        "agent-outsider-2": ("scroll", "wait", "scroll"),
        "agent-outsider-3": ("wait", "wait", "open"),
    }

    assignments: list[dict[str, Any]] = []
    observations: list[dict[str, Any]] = []
    context: list[dict[str, Any]] = []
    labels: list[dict[str, Any]] = []

    for b_idx in range(blocks):
        block_id = f"block-{b_idx:03d}"
        app_family = f"app-{b_idx % 3}"
        all_actors = candidates + list(outsider_signatures)
        for a_idx, actor in enumerate(all_actors):
            is_out = actor in outsider_signatures
            sig = outsider_signatures[actor] if is_out else signatures[a_idx]
            for r_idx, runner in enumerate(runners):
                tid = f"{block_id}/{actor}/{runner}"
                assignments.append(
                    {
                        "trial_id": tid,
                        "block_id": block_id,
                        "planned_role": "outsider" if is_out else "known",
                        "source_revision": "niniel-9agent-v1",
                        "started_ms": 0,
                        "terminal_status": "completed",
                    }
                )
                context.append(
                    {
                        "trial_id": tid,
                        "task_lineage": block_id,
                        "application_family": app_family,
                        "runner": runner,
                        "input_mode": "programmatic",
                        "condition": "default",
                        "platform": "synthetic_browser",
                        "protocol": "nine_agent",
                        "source_granularity": "event_stream",
                    }
                )
                labels.append(
                    {
                        "trial_id": tid,
                        "interval_start_ms": 0,
                        "interval_end_ms": 800,
                        "target": actor,
                        "source": "verified_lab",
                        "confidence": 1.0,
                    }
                )
                # Runner injects r_idx + 1 point events (nuisance factor!)
                seq_events: list[tuple[int, str]] = [
                    (40 + 30 * p, "point") for p in range(r_idx + 1)
                ]
                chosen_sig = list(sig)
                # Small realistic label/action jitter on ~10% of blocks
                if not is_out and rng.random() < 0.08:
                    chosen_sig[0], chosen_sig[1] = chosen_sig[1], chosen_sig[0]
                action_times = (240, 520, 740)
                for t_avail, kind in zip(action_times, chosen_sig, strict=True):
                    seq_events.append((t_avail, kind))

                for seq, (avail, kind) in enumerate(seq_events):
                    observations.append(
                        {
                            "trial_id": tid,
                            "stream_id": "main",
                            "seq": seq,
                            "event_kind": kind,
                            "occurred_ms": avail - 15,
                            "available_ms": avail,
                            "clock_domain": "service_availability",
                            "unit": "count",
                            "segment_id": 0,
                            "input_mode": "programmatic",
                            "quality_flags": [],
                            "revision": 1,
                        }
                    )

    return {
        "study_toml": experiment_preset(9, seed=seed),
        "candidates": candidates,
        "runners": list(runners),
        "assignments": assignments,
        "observations": observations,
        "context": context,
        "labels": labels,
    }


def grey_havens_archive(*, seed: int = DEFAULT_SEED) -> dict[str, Any]:
    """`grey_havens` archival evaluation dataset with participant IDs for withdrawal audits."""
    base = nine_agent_benchmark(blocks=7, runners=("runner-1", "runner-2"), seed=seed)
    # Tag archival participant/source identifiers for withdrawal lineage verification
    for idx, row in enumerate(base["assignments"]):
        row["source_revision"] = "grey_havens-archive-v1"
        row["participant_id"] = f"gh-subject-{idx % 7:02d}"
    # Add one explicit timed-out attempt with zero observations (Blueprint Fault 09)
    base["assignments"].append(
        {
            "trial_id": "block-000/timed-out-probe/runner-1",
            "block_id": "block-000",
            "planned_role": "known",
            "source_revision": "grey_havens-archive-v1",
            "started_ms": 0,
            "terminal_status": "timed_out",
            "reason": "browser_navigation_timeout",
            "participant_id": "gh-subject-00",
        }
    )
    return base
