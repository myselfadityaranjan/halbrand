"""The page about reports lists every field that a report has, and what it can hold."""

from __future__ import annotations

import json
import re
from collections.abc import Callable, Iterator
from pathlib import Path
from types import UnionType
from typing import (
    Any,
    Literal,
    NotRequired,
    Union,
    get_args,
    get_origin,
    is_typeddict,
)

import pytest

import halbrand as hb
from halbrand import cli, reports

DOCS = Path(__file__).parent.parent / "docs"
PAGE = (DOCS / "reports.md").read_text("utf-8")
# What `halbrand COMMAND --json` prints, besides `format` and `command`.
PRINTED = {
    "check": reports.CheckReport,
    "import": reports.ImportReport,
    "report": reports.StudyReport,
    "demo": reports.StudyReport,
    "plan": reports.PlanReport,
    "audit": reports.AuditReport,
    "fit": reports.FitReport,
    "test": reports.EvaluationReport,
    "compare": reports.ComparisonReport,
}
CHOICES = {name: kind for name, kind in vars(reports).items() if get_origin(kind) is Literal}
SIMPLE = {
    str: ("text", "texts"),
    int: ("whole number", "whole numbers"),
    float: ("number", "numbers"),
    bool: ("true or false", "true or false"),
    Any: ("anything", "anything"),
}


def in_words(kind: Any, many: bool = False) -> str:
    """How the page writes a type."""
    arguments = get_args(kind)
    if kind in SIMPLE:
        return SIMPLE[kind][many]
    if get_origin(kind) is NotRequired:
        return in_words(arguments[0]) + ", not always there"
    if get_origin(kind) in (UnionType, Union):
        kinds = [in_words(one, many) for one in arguments if one is not type(None)]
        if type(None) in arguments:
            kinds.append("nulls" if many else "null")
        words = (" and " if many else " or ").join(kinds)
        return words.replace("true or false or null", "true, false or null")
    if get_origin(kind) is list:
        return ("lists of " if many else "list of ") + in_words(arguments[0], many=True)
    if get_origin(kind) is dict:
        return ("objects of " if many else "object of ") + in_words(arguments[1], many=True)
    if get_origin(kind) is Literal:
        return next((link(name) for name in CHOICES if CHOICES[name] == kind), "text")
    assert is_typeddict(kind), kind
    return link(kind.__name__)


def link(name: str) -> str:
    return f"[`{name}`](#{name.lower()})"


def tables() -> dict[str, list[list[str]]]:
    """The first table below each heading, without its titles."""
    found: dict[str, list[list[str]]] = {}
    for part in re.split(r"^#{2,3} ", PAGE, flags=re.M)[1:]:
        heading, _, text = part.partition("\n")
        rows = re.search(r"^(\| (?:Field|Value) \|.*\n)(\|.*\n)((?:\|.*\n)+)", text, re.M)
        if rows:
            assert heading not in found, f"{heading} is there twice"
            lines = rows[3].splitlines()
            found[heading.strip("`")] = [line.strip("| ").split(" | ", 2) for line in lines]
    return found


TABLES = tables()


def quoted(text: str) -> list[str]:
    return re.findall(r"`([^`]+)`", text)


def inside(kind: Any) -> Iterator[Any]:
    """The types that a type is made of, itself included."""
    yield kind
    fields = kind.__annotations__.values() if is_typeddict(kind) else get_args(kind)
    if get_origin(kind) is not Literal:
        for field in fields:
            yield from inside(field)


def printed_types() -> set[str]:
    every = [*PRINTED.values(), reports.Withdrawal, reports.Deletion]
    return {kind.__name__ for one in every for kind in inside(one) if is_typeddict(kind)}


def test_every_type_has_a_table() -> None:
    types = {name for name in TABLES if is_typeddict(getattr(reports, name, None))}
    assert types == printed_types()


@pytest.mark.parametrize("name", sorted(printed_types()))
def test_every_field_is_listed_with_its_type(name: str) -> None:
    fields = getattr(reports, name).__annotations__
    rows = {quoted(field)[0]: (kind, meaning) for field, kind, meaning in TABLES[name]}
    assert {field: kind for field, (kind, _) in rows.items()} == {
        field: in_words(kind) for field, kind in fields.items()
    }
    assert list(rows) == list(fields)
    for field, kind in fields.items():
        if get_origin(kind) is Literal and in_words(kind) == "text":
            assert set(get_args(kind)) <= set(quoted(rows[field][1])), field


def test_every_value_is_listed() -> None:
    page = {name: [quoted(value)[0] for value, _ in TABLES[name]] for name in CHOICES}
    assert page == {name: list(get_args(kind)) for name, kind in CHOICES.items()}


# --- What the commands print ----------------------------------------------------------------------


class Reader:
    """Reads reports as the page describes them, and notes which fields it saw."""

    def __init__(self) -> None:
        self.seen: set[tuple[str, str]] = set()

    def read(self, value: Any, kind: str, place: str) -> None:
        """Fails if a value is not of the kind that the page says."""
        assert self.fits(value, kind, place), f"{place} is {value!r:.80}, not {kind}"

    def fits(self, value: Any, kind: str, place: str) -> bool:
        kind = kind.removesuffix(", not always there")
        if kind == "true or false":
            return isinstance(value, bool)
        choices = re.split(r", | or ", kind)
        if len(choices) > 1:
            return any(self.fits(value, choice, place) for choice in choices)
        what, _, inner = kind.partition(" of ")
        if what in ("list", "lists"):
            return isinstance(value, list) and all(self.fits(v, inner, place) for v in value)
        if what in ("object", "objects"):
            return isinstance(value, dict) and all(
                self.fits(v, inner, f"{place}.{key}") for key, v in value.items()
            )
        if " and " in kind:
            return any(self.fits(value, one, place) for one in kind.split(" and "))
        if match := re.fullmatch(r"\[(.+)\]\(#(.+)\)", kind):
            name = next(name for name in TABLES if anchor(name) == match[2])
            return self.is_in_table(value, name, place)
        checks: dict[str, Callable[[], bool]] = {
            "text": lambda: isinstance(value, str),
            "whole number": lambda: type(value) is int,
            "number": lambda: type(value) in (int, float),
            "true": lambda: value is True,
            "false": lambda: value is False,
            "null": lambda: value is None,
            "anything": lambda: True,
        }
        return checks[kind.removesuffix("s") if kind != "texts" else "text"]()

    def is_in_table(self, value: Any, name: str, place: str) -> bool:
        rows = TABLES[name]
        if len(rows[0]) == 2:
            return value in [quoted(row[0])[0] for row in rows]
        if not isinstance(value, dict):
            return False
        self.fields(value, name, place)
        return True

    def fields(self, value: dict[str, Any], name: str, place: str) -> None:
        rows = {quoted(field)[0]: (kind, meaning) for field, kind, meaning in TABLES[name]}
        needed = {field for field, (kind, _) in rows.items() if "not always there" not in kind}
        assert needed <= value.keys() <= rows.keys(), place
        for field, inner in value.items():
            kind, meaning = rows[field]
            self.read(inner, kind, f"{place}.{field}")
            if match := re.match(r"Always `([^`]+)`", meaning):
                assert json.dumps(inner).strip('"') == match[1], f"{place}.{field}"
            if inner not in (None, [], {}):
                self.seen.add((name, field))


def anchor(heading: str) -> str:
    return re.sub(r"[^\w -]", "", heading.lower()).replace(" ", "-")


def runs(
    agent: str,
    tasks: range,
    *,
    harness: str = "mini",
    version: str | None = "1",
    actions: tuple[str, ...] = ("read", "edit"),
    score: Callable[[int], float] | None = lambda task: 1.0,
    crashed: tuple[int, ...] = (),
) -> str:
    """Runs of an agent in Halbrand's own format."""
    lines = []
    for task in tasks:
        run: dict[str, Any] = {"harness": harness, "agent": agent, "task": f"task-{task:02}"}
        lines += [{**run, "action": action} for action in actions]
        end = {**run, "status": "failed" if task in crashed else "completed"}
        if version is not None:
            end["harness_version"] = version
        if score is not None and task not in crashed:
            end |= {"score": score(task), "cost_usd": 0.1 * len(actions) + 0.001 * task}
        lines.append(end)
    return "".join(json.dumps(line) + "\n" for line in lines)


def fails_every(nth: int) -> Callable[[int], float]:
    return lambda task: float(task % nth > 0)


# Two versions of an agent, and the options for `halbrand diff`.
VERSIONS = {
    "worse": (runs("a", range(40)), runs("a", range(40), score=fails_every(2)), ""),
    "better": (runs("a", range(40), score=fails_every(2)), runs("a", range(40)), ""),
    "no_worse": (
        runs("a", range(300)),
        runs("a", range(300), actions=("read", "edit", "test")),
        "--scores 0 1",
    ),
    "unclear": (
        runs("a", range(12), score=fails_every(3)),
        runs("a", range(12), score=fails_every(4), version=None),
        "--margin 3",
    ),
    "a small change": (
        runs("a", range(60), score=fails_every(5)),
        runs("a", range(60), score=fails_every(4)),
        "",
    ),
    "points": (
        runs("a", range(20), score=lambda task: 0.1 * (task % 7)),
        runs("a", range(20), score=lambda task: 0.1 * (task % 5)),
        "",
    ),
    "crashed": (
        runs("a", range(40)),
        runs("a", range(40), crashed=tuple(range(9))) + runs("a", range(40, 44), actions=()),
        "--partial",
    ),
    "no scores": (runs("a", range(20)), runs("a", range(20), score=None, actions=("read",)), ""),
    "another harness as well": (
        runs("a", range(20)) + runs("a", range(5), harness="old"),
        runs("a", range(20), score=fails_every(3)) + runs("a", range(5), harness="new"),
        "",
    ),
    "results are missing": (
        runs("a", range(20)),
        runs("a", range(14), actions=("test",)) + runs("a", range(14, 20), score=None),
        "",
    ),
    "a new harness": (
        runs("a", range(20)),
        runs("a", range(20), version="2", score=fails_every(3)),
        "--with-harness",
    ),
    "different_harness": (runs("a", range(20)), runs("a", range(20), harness="other"), ""),
    "harness_changed": (runs("a", range(20)), runs("a", range(20), version="2"), ""),
    "no_shared_tasks": (runs("a", range(20)), runs("a", range(20, 40)), ""),
    "different_tasks": (runs("a", range(20)), runs("a", range(15, 40)), ""),
    "same_runs": (runs("a", range(20)), runs("a", range(20)), ""),
}


def printed(capfd: pytest.CaptureFixture[str], line: str) -> dict[str, Any]:
    capfd.readouterr()
    code = cli.main([*line.split(), "--json"])
    out, err = capfd.readouterr()
    assert code in (0, 3, 4), err
    report: dict[str, Any] = json.loads(out)
    assert f"| `format` | whole number | Always `{report.pop('format')}`." in PAGE
    assert report.pop("command") == line.split()[0]
    return report


def test_diff_prints_what_the_page_lists(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.chdir(tmp_path)
    reader = Reader()
    words: set[tuple[str, str, str]] = set()
    for number, (old, new, options) in enumerate(VERSIONS.values()):
        for name, text in (("old", old), ("new", new)):
            (tmp_path / f"{name}-{number}.jsonl").write_text(text, "utf-8")
        report = printed(capfd, f"diff old-{number}.jsonl new-{number}.jsonl {options}")
        reader.fields(report, "halbrand diff", "")
        found = report["comparison"] or {}
        for name, field, part in (
            ("halbrand diff", "answer", report),
            ("Why there is no comparison", "reason", report["unfair"]),
            ("Results", "outcome", found.get("results")),
            ("Results", "verdict", found.get("results")),
            ("Behaviour", "verdict", found.get("behaviour")),
        ):
            if part:
                words.add((name, field, part[field]))
    section = PAGE.split("\n## `halbrand diff`\n")[1].split("\n## ")[0]
    listed = ["halbrand diff", *re.findall(r"^### (.+)$", section, re.M)]
    every = {(name, quoted(row[0])[0]): row[2] for name in listed for row in TABLES[name]}
    assert reader.seen.issuperset(every), "the versions above should show every field"
    for name, field in {(name, field) for name, field, _ in words}:
        seen = {word for *place, word in words if place == [name, field]}
        assert set(quoted(every[name, field])) == seen, f"{field} of {name}"
    advice = (DOCS / "compare-versions.md").read_text("utf-8").split("\n| `reason` |")[1]
    reasons = {word for _, field, word in words if field == "reason"}
    assert set(re.findall(r"^\| `(\w+)` \|", advice.split("\n\n")[0], re.M)) == reasons


def test_the_other_commands_print_what_the_page_lists(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.chdir(tmp_path)
    assert cli.main(["demo", "--traces", "traces"]) == 0
    (tmp_path / "study.toml").write_text(
        'version = 1\nrecipe = "agent"\nclaim = "model_family"\ncandidates = ["a", "b"]\n'
        'views = ["order_v1"]\ncutoffs_steps = [5]\nprimary = "order_v1@5"\n',
        "utf-8",
    )
    (tmp_path / "cohort.json").write_text(
        json.dumps(
            {
                "features": ["h1", "h2", "dd1"],
                "units": ["milliseconds"] * 3,
                "population": [
                    {"person": "p1", "rows": [[80, 95, 140], [82, 94, 142]]},
                    {"person": "p2", "rows": [[110, 130, 210], [112, 128, 208]]},
                ],
                "enroll": [
                    {"person": "u1", "rows": [[80, 95, 140]] * 3},
                    {"person": "u2", "rows": [[110, 130, 210]] * 3},
                ],
                "calibration_probes": [
                    {"reference_id": "u1", "is_genuine": True, "rows": [[80, 95, 140]] * 3},
                    {"reference_id": "u1", "is_genuine": False, "rows": [[110, 130, 210]] * 3},
                ],
                "eval_probes": [
                    {"reference_id": "u1", "is_genuine": True, "rows": [[80, 95, 140]] * 3},
                    {"reference_id": "u1", "is_genuine": False, "rows": [[110, 130, 210]] * 3},
                ],
            }
        ),
        "utf-8",
    )
    reader = Reader()
    for line in (
        "import traces --outsider quick --out study.hb",
        "demo --preset companion --out companion.hb",
        "new study.toml --out empty.hb",
        "check traces",
        "plan study.hb",
        "audit study.hb --target 20 --budget 2",
        "fit study.hb",
        "test study.hb",
        "report study.hb",
        "compare study.hb companion.hb",
        "withdraw study.hb task-01/editor/careful --reason requested",
        "withdraw study.hb task-01/editor/careful --reason requested --delete",
        "continuity cohort.json --action evaluate --shift-normalize",
        "continuity cohort.json --action gap",
    ):
        report = printed(capfd, line)
        command = line.split()[0]
        if line == "check traces":
            assert "without `bundle`" in PAGE
            made_of = report.pop("import") | {"bundle": "none"}
            reader.read(made_of, link("ImportReport"), line)
        name = PRINTED[command].__name__ if command in PRINTED else f"halbrand {command}"
        reader.fields(report, name, line)
    section = {name for name in TABLES if name.startswith("halbrand ")}
    assert section == {"halbrand continuity", "halbrand diff", "halbrand new", "halbrand withdraw"}
    own = {(name, quoted(row[0])[0]) for name in section for row in TABLES[name]}
    assert {place for place in own if place[0] != "halbrand diff"} <= reader.seen


def test_the_page_says_where_each_report_is(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    rows = re.findall(r"^\| `halbrand (\w+)` \| \[(.+)\]\(#(.+)\) \| (.+) \|$", PAGE, re.M)
    assert cli.main(["--help"]) == 0
    listed = re.findall(r"^  ([a-z]+)  ", capfd.readouterr().out, re.M)
    assert sorted(row[0] for row in rows) == sorted(listed)
    study = hb.Study.synthetic(tmp_path / "companion.hb")
    study.check()
    study.audit()
    study.train()
    study.evaluate()
    stored = {f"`report/{file.name}`" for file in (tmp_path / "companion.hb/report").iterdir()}
    assert {file for *_, file in rows} == stored | {"none", "`report/import.json`"}
    for command, name, place, file in rows:
        if command in PRINTED:
            assert name == f"`{PRINTED[command].__name__}`"
        else:
            assert (name, file) == ("its own fields", "none")
        assert place in {anchor(heading) for heading in TABLES}, command
