"""Every exact solver must agree with brute force, at any size and with allowed mistakes."""

from __future__ import annotations

import itertools
import random
import signal
import subprocess
import sys
import textwrap
from collections.abc import Iterable
from pathlib import Path
from typing import Any

import numpy as np
import pytest
from scipy import optimize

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
def test_solver_matches_brute_force(errors: int) -> None:
    rng = random.Random(111 + errors)
    for _ in range(40):
        groups, outsiders, incomplete = random_table(rng)
        got = hb.compute_frontier(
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
    got = hb.compute_frontier(groups, outsiders)
    assert got["status"] == "exact"
    assert [p["minimum"] for p in got["curve"]] == [max(0, k - 80) for k in range(201)]
    assert len(got["curve"][90]["outside_rows_named"]) == 10


def tangled(rng: random.Random, blocks: int, keys: int, outsiders: int) -> tuple[Groups, Any]:
    """Every block needs four keys out of a few, so that the blocks compete for outsiders."""

    def key() -> str:
        return f"k{rng.randrange(keys)}"

    groups = {f"b{i:03d}": [(key(), "A") for _ in range(4)] for i in range(blocks)}
    return groups, {f"o{i:03d}": key() for i in range(outsiders)}


def test_unfinished_solve_keeps_what_it_proved() -> None:
    groups, outsiders = tangled(random.Random(111), 60, 40, 60)
    full = hb.compute_frontier(groups, outsiders)
    got = hb.compute_frontier(groups, outsiders, work_limit=2_000_000)
    assert full["status"] == "exact"
    assert (got["status"], got["reason"]) == ("unresolved", "work_limit")
    assert {p["status"] for p in got["curve"]} == {"exact", "unresolved"}
    for point, truth in zip(got["curve"], full["curve"], strict=True):
        if point["status"] == "exact":
            assert point["minimum"] == truth["minimum"]
        else:
            assert point["minimum"] is None
            assert point["at_least"] <= truth["minimum"] <= point["at_most"]
    assert got == hb.compute_frontier(groups, outsiders, work_limit=2_000_000)


def test_time_limit_leaves_bounds_not_guesses() -> None:
    groups, outsiders = planted(60, 60)
    got = hb.compute_frontier(groups, outsiders, time_limit_s=0.0, first_target=30)
    assert (got["status"], got["reason"]) == ("unresolved", "time_limit")
    for point in got["curve"]:
        if point["status"] == "unresolved":
            assert point["at_least"] <= point["target"]
            assert point["at_most"] is None or point["at_most"] >= point["target"]


@pytest.mark.parametrize("width", [21, 64, 100, 2**40])
def test_width_limit_that_could_run_for_ever_is_refused(width: int) -> None:
    groups, outsiders = planted(70, 5)
    with pytest.raises(ValueError, match="can be at most 20"):
        hb.compute_frontier(groups, outsiders, enum_width_limit=width)


@pytest.mark.parametrize(
    ("setting", "message"),
    [
        ({"max_known_errors": -1}, "max_known_errors is a whole number from 0 to"),
        ({"max_known_errors": 2**70}, "max_known_errors is a whole number from 0 to"),
        ({"work_limit": -1}, "work_limit is a whole number from 0 to"),
        ({"work_limit": 2**64}, "work_limit is a whole number from 0 to"),
        ({"enum_width_limit": 2**70}, "enum_width_limit is a whole number from 0 to"),
        ({"first_target": 2**70}, "first_target is a whole number from 0 to"),
        ({"time_limit_s": -1.0}, "time_limit_s must be 0 or more"),
        ({"time_limit_s": float("nan")}, "time_limit_s must be 0 or more"),
        ({"first_target": 4}, "the target is 4 groups, but the table has only 3"),
    ],
)
def test_settings_without_a_meaning_are_refused(setting: dict[str, Any], message: str) -> None:
    groups, outsiders = planted(3, 1)
    with pytest.raises(ValueError, match=message):
        hb.compute_frontier(groups, outsiders, **setting)


@pytest.mark.parametrize("errors", [0, 1])
def test_tables_are_checked_with_and_without_allowed_mistakes(errors: int) -> None:
    def solve(groups: Groups, **setting: Any) -> dict[str, Any]:
        return hb.compute_frontier(groups, {"o": "k"}, max_known_errors=errors, **setting)

    with pytest.raises(ValueError, match="group 'g' has no rows"):
        solve({"g": []})
    with pytest.raises(ValueError, match="at least one group"):
        solve({})
    with pytest.raises(ValueError, match="'x' is not in the table"):
        solve({"g": [("k", "A")]}, incomplete_groups=["x"])


@pytest.mark.skipif(sys.platform == "win32", reason="needs SIGINT")
def test_a_long_solve_can_be_interrupted() -> None:
    script = """
        import random, signal
        import halbrand as hb
        signal.signal(signal.SIGINT, signal.default_int_handler)
        rng = random.Random(1)
        groups = {f"g{i}": [(f"k{rng.randrange(400)}", "A") for _ in range(6)] for i in range(400)}
        outsiders = {f"o{i}": f"k{i}" for i in range(400)}
        try:
            print("solving", flush=True)
            hb.compute_frontier(groups, outsiders, work_limit=10**15, time_limit_s=None)
        except KeyboardInterrupt:
            print("stopped")
    """
    with subprocess.Popen(
        [sys.executable, "-c", textwrap.dedent(script)], stdout=subprocess.PIPE, text=True
    ) as solver:
        try:
            assert solver.stdout is not None
            assert solver.stdout.readline() == "solving\n"
            with pytest.raises(subprocess.TimeoutExpired):
                solver.wait(timeout=1)
            solver.send_signal(signal.SIGINT)
            output, _ = solver.communicate(timeout=60)
        finally:
            solver.kill()
        assert output == "stopped\n"


def integer_program(
    groups: Groups,
    outsiders: dict[str, str | None],
    incomplete: list[str],
    errors: int,
    targets: Iterable[int],
) -> list[int | None]:
    """The same question as an integer program, solved by someone else's code."""
    names = sorted({row for rows in groups.values() for row in rows})
    done = sorted(g for g in groups if g not in incomplete)
    known = [row for rows in groups.values() for row in rows]
    cost = [sum(o == k for o in outsiders.values()) for k, _ in names] + [0] * len(done)
    wrong = [sum(k == key and other != label for k, other in known) for key, label in names]
    rows: list[list[int]] = [wrong + [0] * len(done)]
    limits: list[float] = [errors]
    for key in sorted({k for k, _ in names}):
        rows.append([int(k == key) for k, _ in names] + [0] * len(done))
        limits.append(1)
    for i, g in enumerate(done):
        for name in set(groups[g]):
            rows.append([-int(n == name) for n in names] + [int(j == i) for j in range(len(done))])
            limits.append(0)
    best: list[int | None] = []
    for target in targets:
        needed = [0] * len(names) + [-1] * len(done)
        solved = optimize.milp(
            cost,
            integrality=np.ones(len(cost)),
            bounds=optimize.Bounds(0, 1),
            constraints=optimize.LinearConstraint([*rows, needed], ub=[*limits, -target]),
        )
        assert solved.status in (0, 2)
        best.append(round(solved.fun) if solved.status == 0 else None)
    return best


@pytest.mark.parametrize("errors", [0, 3])
def test_solver_matches_an_integer_program_on_larger_tables(errors: int) -> None:
    rng = random.Random(errors)
    for _ in range(4):
        groups, outsiders = tangled(rng, 24, 20, 30)
        for rows in groups.values():
            if rng.random() < 0.3:
                rows[0] = (rows[0][0], "B")
        incomplete = [g for g in groups if rng.random() < 0.1]
        got = hb.compute_frontier(
            groups, outsiders, incomplete_groups=incomplete, max_known_errors=errors
        )
        expected = integer_program(groups, outsiders, incomplete, errors, range(25))
        assert [p["minimum"] for p in got["curve"]] == expected


def dense(
    seed: int, blocks: int, keys: int, agents: int, runs: int, odd: float = 0.0
) -> tuple[Groups, Any]:
    """Every block has `runs` trials of each agent, and all blocks share a few keys.

    Each agent has keys of its own, but a trial shows any key with chance `odd`.
    """
    rng = random.Random(seed)

    def key(agent: int) -> str:
        if rng.random() < odd:
            return f"k{rng.randrange(keys)}"
        return f"k{rng.randrange(keys // agents) * agents + agent}"

    groups = {
        f"b{i:03d}": [(key(a), f"L{a}") for a in range(agents) for _ in range(runs)]
        for i in range(blocks)
    }
    return groups, {f"o{i:03d}": f"k{rng.randrange(keys)}" for i in range(blocks)}


@pytest.mark.parametrize("errors", [0, 4])
def test_solver_matches_an_integer_program_on_dense_tables(errors: int) -> None:
    for seed in range(3):
        groups, outsiders = dense(seed, 40, 24, 2, 2, odd=errors / 200)
        got = hb.compute_frontier(groups, outsiders, max_known_errors=errors)
        targets = (5, 10, 15, 20)
        expected = integer_program(groups, outsiders, [], errors, targets)
        assert [got["curve"][t]["minimum"] for t in targets] == expected


def mixed(seed: int, blocks: int, keys: int, rows: int) -> tuple[Groups, Any]:
    """Every row shows any key, with one of three labels. Three in 100 labels are drawn again."""
    rng = random.Random(seed)
    usual = [rng.randrange(3) for _ in range(keys)]

    def row() -> tuple[str, str]:
        key = rng.randrange(keys)
        label = usual[key] if rng.random() >= 0.03 else rng.randrange(3)
        return f"k{key}", f"L{label}"

    groups = {f"b{i:03d}": [row() for _ in range(rows)] for i in range(blocks)}
    return groups, {f"o{i:03d}": f"k{rng.randrange(keys)}" for i in range(blocks)}


@pytest.mark.parametrize(
    ("table", "errors", "target", "minimum"),
    [
        (dense(1, 120, 48, 2, 2), 0, 30, 52),
        (dense(1, 120, 120, 3, 2), 0, 30, 43),
        (dense(1, 200, 200, 2, 3, 0.02), 10, 50, 59),
        (dense(1, 100, 48, 3, 2, 0.02), 10, 33, 57),
        (dense(2, 200, 48, 3, 2, 0.04), 10, 66, None),
        (mixed(24, 100, 50, 6), 10, 33, 61),
        (mixed(34, 200, 50, 3), 10, 66, 89),
        (mixed(36, 200, 50, 6), 10, 66, None),
        (mixed(44, 200, 200, 6), 10, 66, 83),
    ],
)
def test_large_dense_tables_are_solved(
    table: tuple[Groups, Any], errors: int, target: int, minimum: int | None
) -> None:
    """SciPy finds the same minima, but needs several seconds for most of them."""
    groups, outsiders = table
    got = hb.compute_frontier(
        groups, outsiders, max_known_errors=errors, first_target=target, work_limit=1_000_000_000
    )
    point = got["curve"][target]
    assert point["status"] == ("impossible" if minimum is None else "exact")
    assert point["minimum"] == minimum


def long_tailed(seed: int, agents: int, tail: float, shared: float) -> tuple[Groups, Any]:
    """334 blocks with two trials of each agent, as in a large public study.

    A few keys are common and most occur once. A trial shows a key that all agents use with chance
    `shared`, and otherwise one of its agent.
    """
    rng = random.Random(seed)

    def key(agent: int) -> str:
        rank = int(rng.paretovariate(tail) * 20 * rng.random())
        return f"x{rank}" if rng.random() < shared else f"{agent}-{rank}"

    groups = {
        f"b{i:03d}": [(key(a), f"L{a}") for a in range(agents) for _ in range(2)]
        for i in range(334)
    }
    return groups, {f"o{i:03d}": key(rng.randrange(agents + 1)) for i in range(668)}


@pytest.mark.parametrize(
    ("table", "errors", "possible", "targets"),
    [
        (long_tailed(1, 2, 0.5, 0.3), 133, 259, (233, 256)),
        (long_tailed(7, 3, 0.5, 0.3), 200, 192, (115, 172)),
        (long_tailed(8, 3, 0.8, 0.1), 100, 274, (246,)),
    ],
)
def test_large_tables_with_many_allowed_mistakes_are_solved(
    table: tuple[Groups, Any], errors: int, possible: int, targets: tuple[int, ...]
) -> None:
    """5 to 10 in 100 known trials may get a wrong name, and agents compete for the keys."""
    groups, outsiders = table
    targets = (*targets, possible, possible + 1)
    expected = integer_program(groups, outsiders, [], errors, targets)
    assert expected[-2] is not None and expected[-1] is None
    for target, minimum in zip(targets, expected, strict=True):
        got = hb.compute_frontier(
            groups, outsiders, max_known_errors=errors, first_target=target, work_limit=500_000_000
        )
        point = got["curve"][target]
        assert point["status"] == ("impossible" if minimum is None else "exact")
        assert point["minimum"] == minimum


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


def test_audit_of_a_dense_study_is_decided(tmp_path: Path) -> None:
    kinds = ("read", "open", "point", "scroll", "wait")

    def path(number: int) -> tuple[str, ...]:
        """A path of its own for every number, without the same action twice in a row."""
        steps = [number % 5]
        number //= 5
        for _ in range(4):
            steps.append((steps[-1] + 1 + number % 4) % 5)
            number //= 4
        return tuple(kinds[step] for step in steps)

    rng = random.Random(7)
    rows = [
        trial(f"b{b:03d}", agent, runner, path(rng.randrange(24) * 2 + a))
        for b in range(120)
        for a, agent in enumerate("AB")
        for runner in "XY"
    ]
    rows += [
        trial(f"b{i:03d}", "O", "X", path(rng.randrange(48)), split="outsider_dev", outsider=True)
        for i in range(120)
    ]
    extra = "[audit]\nsolver_work_limit = 1000000000"
    path_to = tmp_path / "s.hb"
    study = make_study(path_to, rows, views=("order_v1",), cutoffs=(2000,), extra=extra)
    audit = study.audit(target=30, budget=45)
    assert audit["recommendation"]["status"] == "no_listed_view_passes"
    assert audit["views"]["order_v1@2000"]["frontier"]["curve"][30]["minimum"] == 51
