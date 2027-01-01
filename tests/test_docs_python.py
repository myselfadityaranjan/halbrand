"""The Python code on the pages of the documentation works, and prints what the page shows.

The line above a block of code says `<!-- run -->`, and it is run here, one after the other in one
folder and with the same variables for each page. The line above a later block of text says
`<!-- printed -->`, and it is compared with what the code printed. There, a line `...` stands for
any number of lines. If that is not possible, the page says `<!-- not run: why -->` or
`<!-- not printed: why -->`.

`crates/halbrand/tests/pages.rs` does the same with commands and with Rust.
"""

from __future__ import annotations

import inspect
import re
import shutil
import subprocess
import sys
from collections.abc import Iterator
from dataclasses import dataclass
from itertools import takewhile
from pathlib import Path
from typing import Any, is_typeddict

import pytest

import halbrand as hb
from halbrand import cli, reports

ROOT = Path(__file__).parent.parent


@dataclass
class Block:
    """A block of code on a page. `kind` is its language, and sometimes a title."""

    above: str
    kind: str
    text: str

    def asks_to_be(self, what: str) -> bool:
        """Whether the line above asks for something. Fails if it says neither this nor why not."""
        if self.above == f"<!-- {what} -->":
            return True
        assert re.fullmatch(rf"<!-- not {what}: .*\S.* -->", self.above), (
            f"write <!-- {what} --> or <!-- not {what}: why --> above this:\n{self.text}"
        )
        return False


def blocks(page: str) -> Iterator[Block]:
    above = ""
    lines = iter(page.splitlines())
    for line in lines:
        if line.startswith("```"):
            text = takewhile(lambda inside: inside != "```", lines)
            yield Block(above, line[3:], "".join(f"{inside}\n" for inside in text))
        above = line


def shows(page: str, printed: str) -> bool:
    """Whether a page shows this, apart from the lines that it leaves out."""
    parts = [part.strip("\n") for part in re.split(r"^\.\.\.$", page.strip(), flags=re.M)]
    rest = f"\n{printed.strip()}\n"
    for number, part in enumerate(parts):
        if not part:
            continue
        at = rest.find(f"\n{part}\n")
        if at < 0 or (at > 0 and number == 0):
            return False
        rest = rest[at + len(part) + 1 :]
    left_out_the_end = len(parts) > 1 and not parts[-1]
    return left_out_the_end or not rest.strip()


def pages() -> list[str]:
    """Every page with Python code."""
    found = [ROOT / "README.md", *sorted((ROOT / "docs").glob("*.md"))]
    return [
        page.relative_to(ROOT).as_posix()
        for page in found
        if any(block.kind == "python" for block in blocks(page.read_text("utf-8")))
    ]


@pytest.fixture(scope="module")
def made_up(tmp_path_factory: pytest.TempPathFactory) -> Path:
    """The traces and the study that pages take for granted."""
    folder = tmp_path_factory.mktemp("made-up")
    traces = folder / "traces"
    assert cli.main(["demo", "--traces", str(traces)]) == 0
    assert cli.main(["import", str(traces), "--out", str(folder / "study.hb")]) == 0
    # Two versions of an agent.
    for name, agent in (("traces-old", "careful"), ("traces-new", "quick")):
        for harness in ("editor", "terminal"):
            shutil.copytree(traces / harness / agent, folder / name / harness / agent)
    return folder


def run_command(line: str, capfd: pytest.CaptureFixture[str]) -> None:
    line, _, file = line.partition(" > ")
    words = line.split()
    # A page may show how to make what is there already.
    for option in {"--out", "--traces"} & set(words):
        shutil.rmtree(words[words.index(option) + 1], ignore_errors=True)
    capfd.readouterr()
    assert cli.main(words[1:]) in (0, 3, 4), line
    if file:
        Path(file).write_text(capfd.readouterr().out, "utf-8")


def run_python(code: str, names: dict[str, Any], capfd: pytest.CaptureFixture[str]) -> str:
    # A page may show several ways to make the same study.
    for study in re.findall(r"(?:_traces|synthetic|init)\(.*?\"([^\"]+\.hb)\"", code):
        shutil.rmtree(study, ignore_errors=True)
    capfd.readouterr()
    exec(compile(code, "<page>", "exec"), names)
    return capfd.readouterr().out


@pytest.mark.parametrize("name", pages())
def test_the_python_code_on_every_page_prints_what_it_shows(
    name: str,
    made_up: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture[str],
) -> None:
    folder = shutil.copytree(made_up, tmp_path / "page")
    monkeypatch.chdir(folder)
    names: dict[str, Any] = {"__name__": "__main__"}
    code, printed = "", ""
    for block in blocks((ROOT / name).read_text("utf-8")):
        if match := re.fullmatch(r"(?:json|toml) title=\"(.+)\"", block.kind):
            (folder / match[1]).write_text(block.text, "utf-8")
        elif block.kind == "python":
            code = block.text
            if block.asks_to_be("run"):
                printed = run_python(code, names, capfd)
        elif block.kind in ("sh", "bash"):
            # Another test looks at commands, and at what they print.
            code = ""
            if block.above == "<!-- run -->":
                for line in block.text.splitlines():
                    run_command(line, capfd)
        elif block.kind == "rust":
            code = ""
        elif block.kind.startswith("text") and code and block.asks_to_be("printed"):
            assert shows(block.text, printed), f"{code}prints this now:\n{printed}"


def test_a_type_checker_finds_nothing_in_the_code_of_a_page(tmp_path: Path) -> None:
    """It notices a page that forgets a result which can be missing."""
    for name in pages():
        found = blocks((ROOT / name).read_text("utf-8"))
        code = [one.text for one in found if (one.kind, one.above) == ("python", "<!-- run -->")]
        (tmp_path / f"{re.sub(r'[^a-zA-Z]', '_', name)}.py").write_text("".join(code), "utf-8")
    command = [sys.executable, "-m", "mypy", "--config-file=", "."]
    done = subprocess.run(command, cwd=tmp_path, capture_output=True, text=True, check=False)
    assert done.returncode == 0, done.stdout + done.stderr


def test_python_md_lists_every_step_and_error(capfd: pytest.CaptureFixture[str]) -> None:
    page = (ROOT / "docs/python.md").read_text("utf-8")
    call, report = r"`(hb|study)\.(\w+)\((.*?)\)`", r"\[`(\w+)`\]\(reports.md#(\w+)\)"
    steps = re.findall(rf"^\| {call} \| `halbrand (.+?)` \| {report} \|$", page, re.M)
    calls = {name for name, value in vars(hb.Study).items() if inspect.isfunction(value)}
    plugin_methods = {"train_plugin", "evaluate_plugin"}
    listed = {name for owner, name, *_ in steps if owner == "study"}
    assert listed == {name for name in calls if not name.startswith("_")} - plugin_methods
    for method in plugin_methods:
        assert f"`study.{method}(" in page, method
    assert {name for owner, name, *_ in steps if owner == "hb"} == {"import_traces", "compare_runs"}
    for owner, name, arguments, command, wanted, place in steps:
        step = getattr(hb if owner == "hb" else hb.Study, name)
        assert str(step.__annotations__["return"]).split(" |")[0] == wanted
        assert is_typeddict(getattr(reports, wanted)) and place == wanted.lower()
        needed = [
            one
            for one in inspect.signature(step).parameters.values()
            if one.default is one.empty and one.name != "self"
        ]
        assert len(needed) == len([one for one in arguments.split(", ") if one]), name
        capfd.readouterr()
        assert cli.main([command.split()[0], "--help"]) == 0
        assert command.split()[-1] in capfd.readouterr().out
    errors = set(re.findall(r"^\| `(\w+Error)` \|", page, re.M))
    assert errors == {name for name in hb.__all__ if name.endswith("Error")} - {"HalbrandError"}
    also = re.findall(r"^\| `(\w+)` \| .* It is also an? `(\w+)`\. \|$", page, re.M)
    bases = {(name, base) for name in errors for base in getattr(hb, name).__bases__}
    assert set(also) == {(n, base.__name__) for n, base in bases if base.__module__ == "builtins"}


def test_the_text_below_an_example_repeats_its_numbers() -> None:
    page = (ROOT / "docs/python.md").read_text("utf-8")
    [(right, wrong)] = re.findall(r"On runner = terminal, .*: (\d+) right, (\d+) wrong", page)
    assert f"named the agent of {right} runs correctly" in page
    assert f"and gave {wrong} wrong names" in page

    page = (ROOT / "docs/start.md").read_text("utf-8")
    twins = re.search(r"^  twin-a vs twin-b .* within +(\d+)%.*\n +across +(\d+)%", page, re.M)
    assert twins
    within, across = map(int, twins.groups())
    assert f"easy to tell apart: {within}% after 5 steps." in page
    assert f"right only {across}% of the time" in page
    assert f"If both rows were {within}%" in page
    assert f"From {within}% to {across}% is a drop of {within - across} points." in page

    page = (ROOT / "docs/feasibility.md").read_text("utf-8")
    [shuffles] = re.findall(r"^  None of (\d+) tables with shuffled names passes\.", page, re.M)
    assert f"each of {shuffles} tries with shuffled names" in page
    assert f"It does this {shuffles} times" in page
    assert f"the {shuffles} shuffled tables share" in page


def test_every_call_of_help_in_the_text_works() -> None:
    text = "".join(page.read_text("utf-8") for page in (ROOT / "docs").glob("*.md"))
    calls = re.findall(r"`(help\(.+?\))`", text)
    assert calls
    # A new Python has loaded only what `import halbrand` loads.
    code = "\n".join(["import halbrand as hb", *calls])
    done = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, check=False)
    assert done.returncode == 0, done.stderr
    assert "No Python documentation found" not in done.stdout


def test_a_page_has_to_say_what_becomes_of_each_block() -> None:
    page = "text\n<!-- run -->\n```python\nx\n```\n\n```text\ny\n```\n"
    run, text = blocks(page)
    assert (run.kind, run.text, run.asks_to_be("run")) == ("python", "x\n", True)
    assert not Block("<!-- not run: an example -->", "python", "x\n").asks_to_be("run")
    for above in (text.above, "<!-- not printed:  -->"):
        with pytest.raises(AssertionError, match="write <!-- printed -->"):
            Block(above, "text", "y\n").asks_to_be("printed")


def test_a_page_may_only_leave_lines_out() -> None:
    printed = "a\nb\n\nc\n  d\n"
    for page in ("a\nb\n\nc\n  d", "a\n...\n  d", "...\nc\n  d", "a\nb\n...", "...\nb\n...\n  d\n"):
        assert shows(page, printed), page
    for page in (
        "",
        "a",
        "b\n\nc\n  d",
        "a\nc\n  d",
        "d\n...\na",
        "a\n...\nx\n...\n  d",
        "...\nc",
        "a\n...\nd",
    ):
        assert not shows(page, printed), page
