"""The numbers on the pages about the methods are those that were measured, in studies/."""

from __future__ import annotations

import json
import re
from collections.abc import Iterator
from pathlib import Path
from typing import Any, get_args

import pytest

from halbrand import reports

ROOT = Path(__file__).parent.parent

Row = dict[str, str]


def page(name: str) -> str:
    return (ROOT / "docs" / f"{name}.md").read_text(encoding="utf-8")


def measured(name: str) -> Any:
    return json.loads((ROOT / "studies" / f"{name}.json").read_text(encoding="utf-8"))


def table(name: str, after: str) -> list[Row]:
    """The first table after a text. An empty first cell stands for the one above it."""
    text = page(name)
    assert text.count(after) == 1, after
    lines = iter(text.split(after)[1].splitlines())
    cells = [
        [cell.strip() for cell in line.strip("|").split("|")] for line in from_table(lines) if line
    ]
    head, _, *body = cells
    for above, row in zip(body, body[1:], strict=False):
        row[0] = row[0] or above[0]
    return [dict(zip(head, row, strict=True)) for row in body]


def from_table(lines: Iterator[str]) -> Iterator[str]:
    for line in lines:
        if line.startswith("|"):
            yield line
            break
    for line in lines:
        if not line.startswith("|"):
            return
        yield line


def same(shown: str, percent: float) -> bool:
    """Whether a number on a page is this one, rounded as the page rounds."""
    digits = len(shown.rstrip("%").partition(".")[2])
    return shown.endswith("%") and abs(float(shown[:-1]) - percent) <= 0.5 / 10**digits + 1e-9


def only(rows: list[dict[str, Any]], **wanted: Any) -> dict[str, Any]:
    [found] = [row for row in rows if all(row[key] == value for key, value in wanted.items())]
    return found


# --- The harness check ---------------------------------------------------------------------------

UNRELATED = "made up: "
SAME_EVERYWHERE = [
    "alike",
    "alike, harness shifts both",
    "same difference",
    "same difference, from step 20",
    "same difference, harness shifts both",
]
ONE_HARNESS = ["difference in one harness"]
TURNED = ["reversed difference", "reversed difference, from step 20"]


def verdicts(kinds: list[str], tasks: str) -> tuple[dict[str, int], int]:
    """How often each verdict came up in studies of these kinds, and how many studies there were."""
    data = measured("harness_check/calibration")
    counts: dict[str, int] = {}
    for kind in kinds:
        for verdict, count in data[kind][tasks]["verdicts"].items():
            counts[verdict] = counts.get(verdict, 0) + count
    return counts, sum(counts.values())


def yes(counts: dict[str, int]) -> int:
    return counts.get("depends_on_harness", 0)


def no(counts: dict[str, int]) -> int:
    return counts.get("no_difference", 0) + counts.get("holds", 0)


def test_the_error_rates_of_the_check() -> None:
    rows = table("method-check", "## How often it is wrong")
    assert [row["Tasks"] for row in rows] == ["10", "20", "30", "50", "100", "300"]
    for row in rows:
        tasks, false_yes, right_no, one_harness, turned = row.values()
        for shown, kinds, of in [
            (false_yes, SAME_EVERYWHERE, yes),
            (right_no, SAME_EVERYWHERE, no),
            (one_harness, ONE_HARNESS, yes),
            (turned, TURNED, yes),
        ]:
            counts, studies = verdicts([UNRELATED + kind for kind in kinds], tasks)
            assert same(shown, 100 * of(counts) / studies), (tasks, shown)


def test_the_error_rates_of_the_check_with_related_tasks() -> None:
    rows = table("method-check", "### With related tasks")
    assert len(rows) == 4
    for row in rows:
        groups, tasks, named, unnamed, one_harness = row.values()
        many, _, uneven = groups.partition(", ")
        kind = f"related, {many} {'uneven ' if uneven else ''}groups"
        for shown, how, kinds in [
            (named, "named", ["alike", "same difference"]),
            (unnamed, "not named", ["alike", "same difference"]),
            (one_harness, "named", ONE_HARNESS),
        ]:
            counts, studies = verdicts([f"{kind} {how}: {what}" for what in kinds], tasks)
            assert shown == f"{yes(counts)} of {studies}", (groups, how)


def test_the_answers_of_the_check_if_a_harness_is_updated() -> None:
    text = page("method-check")
    data = measured("harness_check/calibration")
    stays, lost, turns, one = (
        "the difference stays",
        "the difference is lost",
        "the difference turns around",
        "difference in one harness",
    )
    rows = table("method-check", "### With a harness that is updated")
    assert len(rows) == 10
    wrong_no = set()
    for row in rows:
        tasks, versions, last, *shown = row.values()
        updates = {"2": f"updated for {last}", "15": f"updated 14 times, changed for {last}"}
        found = [(stays, "no"), (lost, "yes"), (lost, "no"), (turns, "yes"), (one, "yes")]
        for cell, (kind, answer) in zip(shown, found, strict=True):
            counts = data[f"{updates[versions]} of the tasks: {kind}"][tasks]["verdicts"]
            assert sum(counts.values()) == {"100": 200, "300": 80}[tasks]
            assert same(cell, 100 * counts.get(answer, 0) / sum(counts.values())), (row, kind)
            if kind != stays and counts.get("no"):
                wrong_no.add((kind, last))
    assert wrong_no == {(lost, "10%")}
    updated = {name: kind for name, kind in data.items() if name.startswith("updated")}
    assert len(updated) == 4 * len(rows) / 2
    same_everywhere = [
        size["verdicts"]
        for name, kind in updated.items()
        for size in kind.values()
        if name.endswith(stays)
    ]
    studies = sum(sum(counts.values()) for counts in same_everywhere)
    false_yes = sum(counts.get("yes", 0) for counts in same_everywhere)
    assert f"for {false_yes} false YES in the {studies:,} studies" in text

    [version] = [kind for name, kind in data.items() if name.startswith("only the version")]
    assert "differs for 91% of the tasks" in next(n for n in data if n.startswith("only the"))
    counts = [size["verdicts"] for size in version.values()]
    assert f"In {sum(sum(c.values()) for c in counts)} more studies" in text
    assert "91% of the tasks" in text
    assert f"said NO in {sum(c.get('no', 0) for c in counts)} of them." in text


def test_the_answers_of_the_check_with_long_runs() -> None:
    data = measured("harness_check/calibration")
    rows = table("method-check", "### With long runs")
    kinds = {
        "Both are equally long": "equally long",
        "One agent's are longer in both harnesses": "one agent longer",
        "One agent's are longer in one harness": "one agent longer in one harness",
        "In each harness, another agent's are longer": "in each harness another agent longer",
    }
    habits = {"Alike": "alike", "Different, but the same in both harnesses": "same difference"}
    seen = set()
    for row in rows:
        what, lengths, tasks, *shown = row.values()
        case = f"long runs, {kinds[lengths]}: {habits[what]}"
        counts = data[case][tasks]["verdicts"]
        studies = sum(counts.values())
        taken = counts.get("runs_go_on", 0)
        assert shown == [f"{n} of {studies}" for n in (no(counts), taken, yes(counts))], row
        seen.add((case, tasks))
    assert len(rows) == len(seen) == 16


def test_the_error_rates_of_the_check_about_scores() -> None:
    chance = "scores by chance: "
    shares = {
        (name.removeprefix(chance), int(tasks)): 100 * size["verdicts"].get("yes", 0) / 20_000
        for name, kind in measured("harness_check/calibration").items()
        for tasks, size in kind.items()
        if name.startswith(chance) and sum(size["verdicts"].values()) == 20_000
    }
    text = page("method-check")
    assert f"20,000 studies of each of {len(shares)} kinds, with 2 to 10 agents in 2 to 4" in text
    rows = table("method-check", "This is the highest share that we found:")
    ends = [re.findall(r"\d+", row["Tasks"]) for row in rows]
    assert [int(ends[0][0]), int(ends[-1][-1])] == [10, 50] and "and 10 to 50 tasks" in text
    seen = 0
    for row, tasks in zip(rows, ends, strict=True):
        _, *shown = row.values()
        found: list[list[float]] = [[], []]
        for (kind, size), share in shares.items():
            if int(tasks[0]) <= size <= int(tasks[-1]):
                found[kind != "2 agents in 2 harnesses"].append(share)
        assert all(same(cell, max(kind)) for cell, kind in zip(shown, found, strict=True)), row
        seen += sum(map(len, found))
    assert seen == len(shares)
    assert max(shares.values()) <= 100 / 25


def test_the_answers_of_the_check_if_runs_fail() -> None:
    data = measured("harness_check/calibration")
    rows = table("method-check", "### With failed runs")
    assert len(rows) == 12
    for row in rows:
        tasks, fail, *shown = row.values()
        share = fail.replace("none", "0%")
        stays, changes = (
            data[f"scores, {share} of the unsolved runs in one cell fail: the gap {what}"][tasks]
            for what in ("stays", "changes")
        )
        found = [
            size["verdicts"].get(verdict, 0)
            for size in (stays, changes)
            for verdict in ("changes_with_harness", "holds")
        ]
        assert found[3] == 0
        for cell, count in zip(shown, found, strict=True):
            assert same(cell, count / 200), row
    text = page("method-check")
    assert f"took back {changes['verdicts']['missing_scores']:,} wrong NOs" in text
    complete = data["scores, 0% of the unsolved runs in one cell fail: the gap stays"]
    assert same("82%", complete["1000"]["verdicts"]["holds"] / 200)
    assert "82% of the studies with 1,000 tasks said NO" in text
    assert complete["300"]["verdicts"]["holds"] < 20


def test_what_else_the_page_on_the_check_says() -> None:
    text = page("method-check")
    data = measured("harness_check/calibration")
    matters = [data[UNRELATED + kind] for kind in ONE_HARNESS + TURNED]
    counts = [size["verdicts"] for kind in matters for size in kind.values()]
    assert sum(sum(count.values()) for count in counts) == 3240
    assert not any(no(count) for count in counts)
    assert text.count("3,240") == 2
    related = [
        size["verdicts"]
        for name, kind in data.items()
        for size in kind.values()
        if name.startswith("related") and name.endswith((*ONE_HARNESS, *TURNED))
    ]
    assert related and not any(no(count) for count in related)

    half, studies = verdicts([UNRELATED + "half the difference"], "300")
    assert f"{no(half)} of {studies} studies with 300 tasks said NO" in text
    open_, studies = verdicts([UNRELATED + kind for kind in SAME_EVERYWHERE], "100")
    assert same("80%", 100 * open_["unclear"] / studies)
    assert "80% of the studies with 100 tasks" in text
    worst = max(
        (100 * yes(size["verdicts"]) / sum(size["verdicts"].values()), name)
        for name in (UNRELATED + kind for kind in SAME_EVERYWHERE)
        for size in data[name].values()
    )
    assert worst[0] == 100 * 7 / 200 and "had 7 in 200" in text
    many = data[f"{UNRELATED}8 agents alike in 3 harnesses, 84 comparisons"]["30"]["verdicts"]
    assert many == {"any_alarm": 1, "none": 79}
    assert "80 studies with 84 comparisons each. One of them" in text

    coverage = {
        name: min(size["coverage"] for size in kind.values())
        for name, kind in data.items()
        if name.startswith(UNRELATED) and "84 comparisons" not in name
    }
    assert coverage.pop(UNRELATED + ONE_HARNESS[0]) == 0.825 and "82.5% of the time" in text
    assert min(coverage.values()) == 0.94 and "at least 94% of the time" in text

    real = data["real traces: real"]
    shares = [100 * yes(real[n]["verdicts"]) / 240 for n in ("10", "50", "300")]
    assert [round(share) for share in shares] == [60, 91, 100]
    assert "60% of the samples with 10 tasks, for 91% with 50 and for all with 300" in text
    assert not any(no(size["verdicts"]) for size in real.values())
    shuffled = [data[f"real traces: {what} shuffled"] for what in ("agents", "harness")]
    counts = [size["verdicts"] for kind in shuffled for size in kind.values()]
    assert sum(map(yes, counts)) == 9 and sum(sum(c.values()) for c in counts) == 2880
    assert "9 of 2,880 samples" in text


def test_the_number_of_tasks_that_the_check_asks_for() -> None:
    needed = measured("harness_check/needed")
    assert {(n["tasks"], n["studies"]) for n in needed} == {(50, 80)}
    rows = table("method-check", "### The number of tasks that a report asks for")
    # From the smallest drop to the largest.
    needed.sort(key=lambda n: round(n["drop"], 2))
    for row, found in zip(rows, needed, strict=True):
        what, asked, settled = row.values()
        points = re.search(r"the drop is (\d+) points", what)
        assert abs(int(points[1]) - 100 * found["drop"]) <= 0.5 if points else found["drop"] < 0.01
        assert int(asked) == found["asked"][1]
        answered = sum(found["verdicts"].values()) - found["verdicts"].get("unclear", 0)
        assert settled == f"{answered} of {found['unclear']}", row


def test_the_intervals_of_the_check_with_related_tasks() -> None:
    data = measured("harness_check/calibration")
    named, unnamed = (
        {
            name: size["coverage"]
            for name, kind in data.items()
            for size in kind.values()
            if name.startswith("related") and f"groups {how}: difference in one" in name
        }
        for how in ("named", "not named")
    )
    many = [found for name, found in named.items() if re.search("30|60", name)]
    assert sorted(many) == [0.805, 0.82] and len(named) == 4
    assert (min(unnamed.values()), max(unnamed.values())) == (0.57, 0.78)
    text = page("method-check")
    assert "With 30 or 60 named groups, they contained the true drop in about 8 of 10" in text
    assert "Without the names, they did so in only 57% to 78%." in text
    alike = measured("harness_check/calibration")["related, 12 uneven groups not named: alike"]
    assert [round(100 * size["coverage"]) for size in alike.values()] == [78]
    assert "in 78% of the studies" in text


def test_a_false_yes_if_nobody_named_the_groups() -> None:
    data = measured("harness_check/calibration")
    worst = max(
        yes(size["verdicts"])
        for name, kind in data.items()
        for size in kind.values()
        if "not named" in name and name.endswith((": alike", ": same difference"))
    )
    assert f"up to {worst} of 200 made-up studies got a false YES" in page("harness-check")


def test_the_guide_names_every_answer_of_the_check() -> None:
    answers = {"YES": "yes", "CAN'T TELL": "cannot_tell", "NO": "no"}
    listed = {}
    for after, words in [
        ("## What to do after each answer", reports.Verdict),
        ("A ranking from one of the two harnesses", reports.ScoreVerdict),
    ]:
        rows = table("harness-check", after)
        found = [re.fullmatch(r"(.*) \(`(\w+)`\)", row["Answer"]) for row in rows]
        listed = {match[2]: answers[match[1]] for match in found if match}
        assert list(listed) == list(get_args(words))
        # In the code and on the page, the answers go from YES to NO.
        assert list(listed.values()) == sorted(listed.values(), key=list(answers.values()).index)


# --- The comparison of versions ------------------------------------------------------------------


@pytest.mark.parametrize("runs", ["One run", "Three runs"])
def test_how_often_losses_are_found(runs: str) -> None:
    results = measured("diff_check/results")
    rows = table("method-diff", f"{runs} of each version on each task:")
    assert [row["Tasks"] for row in rows] == ["5", "10", "20", "50", "100", "300", "1000"]
    for row in rows:
        tasks, false_worse, right_no_worse, *found = row.values()
        kind = {"runs": runs.lower(), "solved": "85 in 100", "margin": 5.0, "tasks": int(tasks)}
        nothing = only(results, change=0.0, **kind)
        assert same(false_worse, nothing["worse"]) and same(right_no_worse, nothing["no_worse"])
        for shown, change in zip(found, [-5.0, -10.0, -20.0], strict=True):
            assert same(shown, only(results, change=change, **kind)["worse"]), (tasks, change)


def test_the_guide_shows_the_same_chances_of_finding_a_loss() -> None:
    results = measured("diff_check/results")
    rows = table("compare-versions", "## How many tasks it takes")
    assert len(rows) == 5
    for row in rows:
        tasks, *found = row.values()
        for shown, change in zip(found, [-5.0, -10.0, -20.0], strict=True):
            kind = {"runs": "one run", "solved": "85 in 100", "margin": 5.0, "tasks": int(tasks)}
            assert same(shown, only(results, change=change, **kind)["worse"]), (tasks, change)


def test_most_comparisons_of_100_tasks_stay_open_if_nothing_changed() -> None:
    assert "A `diff` of 100 tasks or fewer [often ends with 4]" in page("pipelines")
    kind = {"runs": "one run", "solved": "85 in 100", "change": 0.0, "margin": 5.0}
    for tasks in (5, 10, 20, 50, 100):
        found = only(measured("diff_check/results"), tasks=tasks, **kind)
        assert found["worse"] + found["better"] + found["no_worse"] < 50


def test_large_groups_of_related_tasks() -> None:
    results = measured("diff_check/results")
    rows = table("method-diff", "### A few large groups of related tasks")
    assert len(rows) == 8
    for row in rows:
        tasks, repeats, false_worse, false_better, wrong_no_worse, found = row.values()
        groups, size, single = re.findall(r"\d+", tasks)
        runs = {"1": "one run", "3": "three runs"}[repeats]
        kind = {
            "runs": f"{runs}, {groups} x {size} related tasks and {single} single ones",
            "solved": "6 in 10, and each group 20 points more or less",
        }
        nothing = only(results, change=0.0, **kind)
        assert same(false_worse, nothing["worse"]) and same(false_better, nothing["better"])
        assert same(wrong_no_worse, only(results, change=-5.0, **kind)["no_worse"])
        assert same(found, only(results, change=-20.0, **kind)["worse"])


def test_groups_that_nobody_named() -> None:
    related = measured("diff_check/related")
    sizes = {
        "60 groups of 5": [5] * 60,
        "12 groups of 5": [5] * 12,
        "12 uneven groups, 101": [46, 15, 9, 7, 6, 4, 4, 4, 2, 2, 1, 1],
        "12 uneven groups, 500": [231, 75, 44, 34, 32, 22, 22, 19, 10, 8, 2, 1],
    }
    rows = table("method-diff", "### Related tasks without named groups")
    assert len(rows) == len(sizes)
    for row in rows:
        what, tasks, *shown = row.values()
        groups = sizes.get(what) or sizes[f"{what}, {tasks}"]
        assert sum(groups) == int(tasks)
        for cell, apart in zip(shown, [5.0, 10.0, 20.0], strict=True):
            found = only(related, groups=groups, apart=apart, named=False)
            assert same(cell, found["worse"]), row
            assert abs(found["worse"] - found["better"]) < 2.5
    named = [r for r in related if r["named"]]
    assert max(max(r["worse"], r["better"]) for r in named) == 2.4
    uneven = [r for r in named if len(set(r["groups"])) > 1]
    assert len(uneven) == 6
    assert not any(r[verdict] for r in uneven for verdict in ("worse", "better", "no_worse"))


def test_scores() -> None:
    scores = measured("diff_check/scores")
    kinds = {
        "Little noise": "little noise",
        "Much noise": "much noise",
        "Rare large losses": "nothing on 5 in 100 tasks, better on the others",
        "Rare large gains": "everything on 5 in 100 tasks, worse on the others",
    }
    rows = table("method-diff", "### Scores between 0 and 1")
    assert len(rows) == 11
    for row in rows:
        what, tasks, false_worse, false_better, right_no_worse, small, large = row.values()
        kind = {"scores": kinds[what], "tasks": int(tasks)}
        nothing = only(scores, change=0.0, **kind)
        assert same(false_worse, nothing["worse"]) and same(false_better, nothing["better"])
        assert same(right_no_worse, nothing["no_worse"])
        assert same(small, only(scores, change=-0.05, **kind)["worse"])
        found = [s for s in scores if {**s, "change": -0.1, **kind} == s]
        assert len(found) == bool(large) and all(same(large, s["worse"]) for s in found)

    related = [s for s in scores if "related tasks" in s["scores"]]
    nothing = [s for s in scores if s["change"] == 0.0]
    lost = [s for s in scores if s["change"] == -0.05]
    assert (len(scores), len(related)) == (150, 24)
    assert max(s["worse"] for s in nothing) == 2.7
    assert max(s["better"] for s in nothing) == max(s["no_worse"] for s in lost) == 3.7
    text = page("method-diff")
    assert "Over 150 kinds of such studies, 24 of them with a few large groups" in text
    assert (
        "a false WORSE came up in at most 2.7%, a false BETTER in at most 3.7%, and a NO WORSE "
        "despite a loss of 0.05 in at most 3.7%."
    ) in text


def test_whether_versions_act_differently() -> None:
    behaviour = measured("diff_check/behaviour")
    rows = table("method-diff", "### Whether it acts differently")
    assert len(rows) == 13
    for row in rows:
        repeats, tasks, *shown = row.values()
        kind = {
            "runs": "independent runs",
            "repeats": [int(n) for n in repeats.split(" and ")],
            "tasks": int(tasks),
        }
        for cell, habits in zip(shown, ["alike", "small change", "change"], strict=True):
            assert same(cell, only(behaviour, habits=habits, **kind)["different"]), row

    rows = table("method-diff", "but look as if they did:")
    chosen = [
        ("repeats are copies", None, None),
        ("each task differs its own way", [1, 1], None),
        ("each task differs its own way", [5, 5], None),
        ("each group differs its own way", None, (80, 120, 200)),
        ("each group differs its own way", None, (20, 40)),
    ]
    for row, (runs, repeats, tasks) in zip(rows, chosen, strict=True):
        found = [
            b
            for b in behaviour
            if b["runs"] == runs
            and (repeats is None or b["repeats"] == repeats)
            and (tasks is None or b["tasks"] in tasks)
        ]
        *_, false_yes, false_cost = row.values()
        assert same(false_yes, max(b["different"] for b in found)), row
        assert same(false_cost, max(b["cost"] for b in found)), row

    alike = {s["tasks"]: s for s in measured("diff_check/strength") if s["habits"] == "alike"}
    assert (alike[100]["alike"], alike[300]["alike"]) == (6.0, 40.0)
    assert "6 of 100 studies with 100 tasks and 40 of 100 with 300" in page("method-diff")


def test_what_else_the_page_on_versions_says() -> None:
    text = page("method-diff")
    results = measured("diff_check/results")
    nothing = [r for r in results if r["change"] == 0.0]
    assert len(results) == 944 and "944 kinds of study" in text
    worst = max(r["worse"] for r in nothing), max(r["better"] for r in nothing)
    assert f"{worst[0]}% false WORSE or {worst[1]}% false BETTER" in text
    at_margin = max(r["no_worse"] for r in results if r["change"] == -r["margin"])
    assert f"at most {at_margin}% of the studies of each kind said NO WORSE" in text
    in_tables = [
        r
        for r in results
        if r["runs"] in ("one run", "three runs") and (r["solved"], r["margin"]) == ("85 in 100", 5)
    ]
    wrong = max(r["no_worse"] for r in in_tables if r["change"] < 0)
    assert f"At most {wrong}% were a wrong NO WORSE." in text
    assert f"in at least {min(r['coverage'] for r in results)}% of each kind" in text
    kind = {"solved": "85 in 100", "change": -10.0, "margin": 5.0, "tasks": 100}
    lost, all_there = (
        only(results, runs=runs, **kind)["worse"] for runs in ("one run, 2% lost", "one run")
    )
    assert same("30%", lost) and same("44%", all_there)
    assert "100 tasks find a loss of 10 points in 30% of the studies instead of 44%" in text

    harness = measured("diff_check/harness")
    mixed = [h for h in harness if h["upgraded"] in ([0.1, 0.9], [0.3, 0.7], [0.3, 0.9])]
    assert sum(h["studies"] for h in mixed) == 18_000 and "none of 18,000 studies" in text
    assert not any(h[verdict] for h in mixed for verdict in ("worse", "better", "no_worse"))
    late = max(h["worse"] for h in harness if h["upgraded"] == [0.0, 0.05])
    assert f"a false WORSE came up in at most {late}%." in text

    real = measured("diff_check/real")
    assert len({tuple(r["agents"]) for r in real}) == 6
    assert {r["studies"] for r in real} == {1000}
    assert (min(r["tasks"] for r in real), max(r["tasks"] for r in real)) == (20, 300)
    for what, field in [
        ("WORSE came up", "worse"),
        ("BETTER", "better"),
        ("YES", "different"),
        ("change of the cost", "cost"),
    ]:
        shares = [r[field] for r in real]
        assert f"a false {what} in {min(shares)}% to {max(shares)}%" in text


def test_the_number_of_tasks_that_a_report_asks_for() -> None:
    needed = measured("diff_check/needed")
    solved = "one run, solved 85 in 100"
    above = "**The number for the change that you see is only as good as that change.**"
    rows = table("method-diff", above)
    assert len(rows) == 7
    for row in rows:
        tasks, loss, gave_it, asked, showed = row.values()
        change = 0.0 if loss == "none" else -int(loss.removesuffix(" points")) / 100
        found = only(needed, study=solved, tasks=int(tasks), change=change)["this_change"]
        assert same(gave_it, found["asked"]) and int(asked) == found["tasks"][1], row
        assert same(showed, found["settled"]), row

    text = page("method-diff")
    assert len(needed) == 133 and "1,000 for each of 133 kinds" in text
    holds = [n for n in needed if n["change"] in (0.0, -0.05)]
    rare = [n["margin"]["settled"] for n in holds if "nothing on 5" in n["study"]]
    rare_in_small = [
        n["margin"]["settled"] for n in holds if "nothing on 5" in n["study"] and n["tasks"] <= 20
    ]
    others = [n["margin"]["settled"] for n in holds if "nothing on 5" not in n["study"]]
    assert len(rare) + len(others) == len(holds)
    assert (round(min(others)), round(max(others))) == (74, 89)
    assert (round(min(rare_in_small)), round(max(rare_in_small))) == (55, 83)
    assert "an answer other than CAN'T TELL 74% to 89% of the time" in text
    assert "an answer only 55% to 83% of the time" in text
    tenth, half, most = only(needed, study=solved, tasks=20, change=0.0)["margin"]["tasks"]
    assert (tenth, half, most) == (390, 710, 1200)
    assert "asked for more than 710, one in ten for 390 or fewer, and one in ten for 1,200" in text
