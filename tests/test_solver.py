"""Every exact solver must agree with brute force, at any size and with allowed mistakes."""

from __future__ import annotations

import itertools
import random
from pathlib import Path
from typing import Any

import pytest

import halbrand as hb
from study_factory import make_study, trial

Groups = dict[str, list[tuple[str, str]]]


def random_table(rng: random.Random) -> tuple[Groups, dict[str, str | None], list[str]]:
    groups: Groups = {}
    for g in range(rng.randint(1, 6)):
        rows = []
        for _ in range(rng.randint(1, 3)):
            key = rng.randrange(5)
            label = (key + (rng.random() < 0.2)) % 2
            rows.append((f"k{key}", "AB"[label]))
        groups[f"g{g}"] = rows
    outsiders = {
        f"o{i}": f"k{rng.randrange(6)}" if rng.random() < 0.8 else None
        for i in range(rng.randint(1, 6))
    }
    return groups, outsiders, [g for g in groups if rng.random() < 0.2]


def brute_force(
    groups: Groups, outsiders: dict[str, str | None], incomplete: list[str], errors: int
) -> list[int | None]:
    """Tries every rule that maps a key to A, B or silence."""
    keys = sorted({k for rows in groups.values() for k, _ in rows})
    known = [row for rows in groups.values() for row in rows]
    best: list[int | None] = [None] * (len(groups) + 1)
    for names in itertools.product((None, "A", "B"), repeat=len(keys)):
        rule = dict(zip(keys, names, strict=True))
        if sum(rule[k] not in (None, label) for k, label in known) > errors:
            continue
        done = sum(
            g not in incomplete and all(rule[k] == label for k, label in rows)
            for g, rows in groups.items()
        )
        cost = sum(rule.get(k) is not None for k in outsiders.values() if k)
        for target in range(done + 1):
            if best[target] is None or cost < best[target]:
                best[target] = cost
    return best


@pytest.mark.parametrize("errors", [0, 1, 2, 4])
def test_integer_program_matches_brute_force(errors: int) -> None:
    rng = random.Random(111 + errors)
    for _ in range(40):
        groups, outsiders, incomplete = random_table(rng)
        got = hb.solve_frontier(
            groups,
            outsiders,
            incomplete_groups=incomplete,
            max_known_errors=errors,
            enum_width_limit=0,
        )
        expected = brute_force(groups, outsiders, incomplete, errors)
        assert [p["minimum"] for p in got["curve"]] == expected
        assert got["status"] == "exact"
        assert all(p["known_errors"] <= errors for p in got["curve"] if p["minimum"] is not None)


def planted(blocks: int, burdened: int) -> tuple[Groups, dict[str, str]]:
    """Each block has its own keys, so the cheapest `k` blocks are known in advance."""
    groups = {f"b{i:03d}": [(f"a{i}", "A"), (f"b{i}", "B")] for i in range(blocks)}
    return groups, {f"o{i:03d}": f"a{i}" for i in range(burdened)}


def test_study_sized_table_is_solved_exactly() -> None:
    groups, outsiders = planted(200, 120)
    got = hb.solve_frontier(groups, outsiders)
    assert got["status"] == "exact"
    assert [p["minimum"] for p in got["curve"]] == [max(0, k - 80) for k in range(201)]
    assert len(got["curve"][90]["outside_rows_named"]) == 10


def test_unfinished_solve_keeps_what_it_proved() -> None:
    groups, outsiders = planted(30, 30)
    got = hb.compute_frontier(groups, outsiders, bnb_node_budget=2000)
    assert got["status"] == "unresolved"
    states = [p["status"] for p in got["curve"]]
    assert states[0] == "exact" and states[1] == "exact" and "unresolved" in states
    for point in got["curve"]:
        if point["status"] == "exact":
            assert point["minimum"] == point["target"]
        else:
            assert point["minimum"] is None
            assert point["at_least"] <= point["target"] <= point["at_most"]


def test_time_limit_leaves_bounds_not_guesses() -> None:
    groups, outsiders = planted(60, 60)
    got = hb.solve_frontier(groups, outsiders, time_limit_s=0.0, first_target=30)
    assert got["status"] == "unresolved"
    for point in got["curve"]:
        if point["status"] == "unresolved":
            assert point["at_least"] <= point["target"]
            assert point["at_most"] is None or point["at_most"] >= point["target"]


# --- Through Study -----------------------------------------------------------------------

KNOWN = {"A": ("read", "open"), "B": ("open", "read")}


def crossed(blocks: int) -> list[dict[str, Any]]:
    rows = [
        trial(f"b{i}", a, r, KNOWN[a]) for i in range(blocks) for a in KNOWN for r in ("X", "Y")
    ]
    return rows + [trial("b0", "C", "X", ("wait",) * 3, split="outsider_dev", outsider=True)]


@pytest.mark.parametrize(
    ("allowed", "status", "blocks"), [(0, "no_listed_view_passes", 0), (1, "test_on_fresh_data", 9)]
)
def test_one_odd_trial_costs_one_block_not_all(
    tmp_path: Path, allowed: int, status: str, blocks: int
) -> None:
    rows = crossed(10)
    rows[0]["kinds"] = list(KNOWN["B"])
    extra = f"[audit]\nmin_complete_blocks = 9\nmax_known_errors = {allowed}"
    audit = make_study(tmp_path / "s.hb", rows, views=("path_v1",), extra=extra).audit()
    assert audit["recommendation"]["status"] == status
    assert audit["request"]["max_known_errors"] == allowed
    curve = audit["views"]["path_v1@800"]["frontier"]["curve"]
    assert max(p["target"] for p in curve if p["minimum"] is not None) == blocks


def test_audit_solves_more_blocks_than_enumeration_can(tmp_path: Path) -> None:
    kinds = ("read", "open", "point", "scroll", "wait")

    def path(first: str, i: int) -> tuple[str, ...]:
        return (first, *(kinds[i // 5**d % 5] for d in range(3)))

    rows = []
    for i in range(50):
        rows += [trial(f"b{i}", a, "X", path(f, i)) for a, f in (("A", "read"), ("B", "open"))]
    rows += [
        trial(f"b{i}", "C", "X", path("read", i), split="outsider_dev", outsider=True)
        for i in range(30)
    ]
    audit = make_study(tmp_path / "s.hb", rows).audit(target=25, budget=5)
    view = audit["views"]["order_v1@800"]["frontier"]
    assert view["status"] == "exact"
    assert [p["minimum"] for p in view["curve"]] == [max(0, k - 20) for k in range(51)]
    assert audit["recommendation"]["minimum"] == 5
    assert len(view["curve"][25]["outside_rows_named"]) == 5
