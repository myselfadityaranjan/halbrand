"""The README and the first pages say what is true. `pages.rs` runs their commands."""

from __future__ import annotations

import json
import re
from pathlib import Path

import pytest

import halbrand as hb
from halbrand.cli import main
from halbrand.niniel import write_harness_traces

ROOT = Path(__file__).parent.parent
README = (ROOT / "README.md").read_text("utf-8")
START = (ROOT / "docs/start.md").read_text("utf-8")

COMMAND = {"role": "assistant", "content": "I look.\n```bash\nls\n```"}
TRACE = {"info": {"exit_status": "Submitted"}, "messages": [COMMAND]}
CALL = {"id": "1", "type": "function", "function": {"name": "frobnicate", "arguments": "{}"}}
UNKNOWN_TOOL = [{"role": "assistant", "content": "", "tool_calls": [CALL]}]
NO_ACTION = [{"role": "assistant", "content": "I look."}]


def write_trace(file: str | Path, trace: object = TRACE) -> None:
    Path(file).parent.mkdir(parents=True, exist_ok=True)
    Path(file).write_text(json.dumps(trace), "utf-8")


def code(page: str, language: str) -> list[str]:
    return re.findall(rf"^```{language}\n(.*?)^```$", page, re.M | re.S)


def rows(page: str, heading: str) -> list[list[str]]:
    """The cells of the table under a line, without its head."""
    table = page.split(f"{heading}\n")[1].split("\n\n")[0]
    return [line.strip("| ").split(" | ") for line in table.splitlines()[1:]]


def test_the_code_in_the_readme_works(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.chdir(tmp_path)
    write_harness_traces("traces")
    [example] = code(README, "python")
    exec(compile(example, "README.md", "exec"), {})
    assert capfd.readouterr().out.startswith("Could the harness explain")
    # A doc test of the crate compiles this one.
    [example] = code(README, "rust")
    assert example in code((ROOT / "crates/halbrand/README.md").read_text("utf-8"), "rust,no_run")


def test_the_error_rates_in_the_readme_are_those_of_the_studies() -> None:
    kinds = json.loads((ROOT / "studies/harness_check/calibration.json").read_text("utf-8"))

    def share(verdict: str, kind: str, size: dict) -> tuple[float, int, int, str]:
        found, studies = size["verdicts"].get(verdict, 0), sum(size["verdicts"].values())
        return found / studies, found, studies, kind

    alike = {kind: sizes for kind, sizes in kinds.items() if re.search("alike(,|$)|same", kind)}
    alarms = [
        share("depends_on_harness", kind, size)
        for kind, sizes in alike.items()
        for size in sizes.values()
    ]
    _, found, studies, _ = max(alarm for alarm in alarms if alarm[3].startswith("made up"))
    assert f"in at most {found} of {studies} studies of one kind and size" in README
    _, found, studies, _ = max(alarm for alarm in alarms if "not named" in alarm[3])
    assert f"in {found} of {studies} studies in the worst case that we tried" in README
    open_ = [
        share("unclear", kind, sizes["100"])
        for kind, sizes in alike.items()
        if kind.startswith("made up")
    ]
    assert len(open_) == 5 and round(5 * sum(share for share, *_ in open_) / 5) == 4
    assert "4 of 5 studies ended that way" in README

    versions = json.loads((ROOT / "studies/diff_check/results.json").read_text("utf-8"))
    worst = max(row["worse"] for row in versions if row["change"] == 0)
    assert f"in at most {worst}% of the studies of any kind" in README


def test_the_layouts_on_the_first_page_fit_the_files_beside_them(tmp_path: Path) -> None:
    seen = 0
    for number, (files, option) in enumerate(rows(START, "| Your files | What to add |")):
        layout = re.fullmatch(r'`--layout "(.*)"`', option)
        if layout is None:
            assert option == "`--layout harbor`"
            continue
        [path] = re.findall(r"`([^`]+\.json)`", files)
        folder = tmp_path / str(number)
        for agent in ("gpt-5", "other"):
            write_trace(folder / path.replace("gpt-5", agent))
        study = hb.Study.from_traces(folder, folder / "s.hb", layout=layout[1]).bundle
        assert {row["target"] for row in study.read_labels()} == {"gpt-5", "other"}
        assert {row["block_id"] for row in study.read_assignments()} <= {"task-1", "django/task-1"}
        [harness] = {row["runner"] for row in study.read_context()}
        assert harness == "openhands" or "openhands" not in path
        seen += 1
    assert seen == 4


def test_the_errors_on_the_first_page_are_real(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.chdir(tmp_path)
    write_harness_traces("traces")
    hb.Study.from_traces("traces", "study.hb")
    for agent in ("a", "b"):
        write_trace(f"flat/{agent}/t1.json")
        write_trace(f"unknown/h/{agent}/t1.json", UNKNOWN_TOOL)
        write_trace(f"silent/h/{agent}/t1.json", NO_ACTION)
    write_trace("single/h/a/t1.json")
    write_trace("renamed/h/a/t2.json", {**TRACE, "instance_id": "t1"})

    commands = [
        "check nothing",
        "check flat",
        "check single",
        "check unknown",
        "check silent",
        "check renamed",
        "diff traces traces",
        "import traces --out study.hb",
    ]
    table = rows(START, "| The message says | What to do |")
    assert len(table) == len(commands)
    for command, (message, _) in zip(commands, table, strict=True):
        assert main(command.split()) == 2
        said = capfd.readouterr().err
        parts = [re.escape(part.strip()) for part in message.strip("`").split("...")]
        assert re.search(".*".join(parts), said, re.S), f"{command}: {message} is not in {said}"


def test_the_first_page_quotes_the_answers_of_the_check() -> None:
    source = (ROOT / "crates/halbrand-check/src/report.rs").read_text("utf-8")
    texts = re.sub(r"\\\n\s*", "", source)
    advice = START.split("## 4. Act on the answer")[1].split("## 5.")[0]
    quotes = re.findall(r'\*\*"(.+?)"\*\*', advice)
    assert len(quotes) == 9
    for quote in quotes:
        assert f'"{quote}' in texts, quote
