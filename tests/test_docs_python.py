"""The Python code on the pages of the documentation works, and prints what the page shows.

The line above a block of code says `<!-- run -->`, and it is run here, one after the other in one
folder and with the same variables for each page. The line above a later block of text says
`<!-- printed -->`, and it is compared with what the code printed. There, a line `...` stands for
any number of lines. If that is not possible, the page says `<!-- not run: why -->` or
`<!-- not printed: why -->`.

`crates/halbrand/tests/pages.rs` does the same with commands and with Rust.
"""

from __future__ import annotations

import re
import shutil
from collections.abc import Iterator
from dataclasses import dataclass
from itertools import takewhile
from pathlib import Path
from typing import Any

import pytest

from halbrand import cli

ROOT = Path(__file__).parent.parent
# These say nothing about their Python code yet.
WITHOUT_MARKS = {"README.md", "docs/index.md", "docs/protocols.md"}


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
    parts = [part.strip() for part in re.split(r"^\.\.\.$", page.strip(), flags=re.M)]
    rest = f"\n{printed.strip()}\n"
    for number, part in enumerate(parts):
        if not part:
            continue
        at = rest.find(f"\n{part}\n")
        if at < 0 or (at > 0 and number == 0):
            return False
        rest = rest[at + len(part) + 1 :]
    return not parts[-1] or rest == "\n"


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
    if "--out" in words:
        shutil.rmtree(words[words.index("--out") + 1], ignore_errors=True)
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
            if name in WITHOUT_MARKS and not block.above:
                continue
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


def test_a_page_has_to_say_what_becomes_of_each_block() -> None:
    page = "text\n<!-- run -->\n```python\nx\n```\n\n```text\ny\n```\n"
    run, text = blocks(page)
    assert (run.kind, run.text, run.asks_to_be("run")) == ("python", "x\n", True)
    assert not Block("<!-- not run: an example -->", "python", "x\n").asks_to_be("run")
    for above in (text.above, "<!-- not printed:  -->"):
        with pytest.raises(AssertionError, match="write <!-- printed -->"):
            Block(above, "text", "y\n").asks_to_be("printed")


def test_a_page_may_only_leave_lines_out() -> None:
    printed = "a\nb\n\nc\nd\n"
    for page in ("a\nb\n\nc\nd", "a\n...\nd", "...\nc\nd", "a\nb\n...", "...\nb\n...\nd\n"):
        assert shows(page, printed), page
    for page in ("a", "b\n\nc\nd", "a\nc\nd", "d\n...\na", "a\n...\nx\n...\nd", "...\nc"):
        assert not shows(page, printed), page
