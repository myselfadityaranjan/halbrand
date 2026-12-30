"""The command that pip installs prints the same as the Rust program, byte for byte.

Both are checked against the files in crates/halbrand/tests/commands. The script rewrite.sh there
writes them anew.
"""

from __future__ import annotations

import re
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

import halbrand as hb

COMMANDS = Path(__file__).parent.parent / "crates" / "halbrand" / "tests" / "commands"
TRANSCRIPTS = sorted(COMMANDS.glob("*.txt"))

NOISE = re.compile(
    r"(?P<time>\d{4}-\d\d-\d\dT[\d:.]+(?:Z|\+00:00))"
    r"|\b[0-9a-f]{64}\b|\b[0-9a-f]{16}\b"
    r"|(?P<number>-?\d+\.\d{7,}(?:e-?\d+)?|-?\d+(?:\.\d+)?e-?\d+\b)"
)


def plain(found: re.Match[str]) -> str:
    if found["time"]:
        return "{time}"
    return f"{float(found['number']):.6f}" if found["number"] else "{sha256}"


def without_noise(printed: bytes) -> str:
    """Without what differs from one version or one computer to the next."""
    text = printed.decode("utf-8").replace(hb.__version__, "{version}")
    return NOISE.sub(plain, text)


def replay(transcript: str, program: list[str], folder: Path) -> str:
    shutil.copytree(COMMANDS / "files", folder, dirs_exist_ok=True)
    found = ""
    for line in transcript.splitlines():
        if not line.startswith("$ "):
            continue
        words = shlex.split(line)[2:]
        done = subprocess.run([*program, *words], cwd=folder, capture_output=True)
        found += line + "\n" + without_noise(done.stdout)
        found += "".join(f"! {said}\n" for said in without_noise(done.stderr).splitlines())
        found += f"[exit {done.returncode}]\n\n" if done.returncode else "\n"
    return found


def test_there_are_transcripts() -> None:
    assert len(TRANSCRIPTS) >= 10


@pytest.mark.parametrize("path", TRANSCRIPTS, ids=lambda path: path.stem)
def test_the_installed_command_prints_the_same(path: Path, tmp_path: Path) -> None:
    script = shutil.which("halbrand", path=str(Path(sys.executable).parent))
    assert script, "pip did not install the command"
    expected = path.read_text(encoding="utf-8")
    assert replay(expected, [script], tmp_path) == expected


def test_the_module_is_the_same_command(tmp_path: Path) -> None:
    expected = (COMMANDS / "mistakes.txt").read_text(encoding="utf-8")
    assert replay(expected, [sys.executable, "-m", "halbrand"], tmp_path) == expected
