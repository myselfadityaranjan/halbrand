"""The command that pip installs prints the same as the Rust program, byte for byte.

Both are checked against the files in crates/halbrand/tests/commands. The script rewrite.sh there
writes them anew.
"""

from __future__ import annotations

import contextlib
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import time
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


def installed() -> str:
    script = shutil.which("halbrand", path=str(Path(sys.executable).parent))
    assert script, "pip did not install the command"
    return script


@pytest.mark.parametrize("path", TRANSCRIPTS, ids=lambda path: path.stem)
def test_the_installed_command_prints_the_same(path: Path, tmp_path: Path) -> None:
    expected = path.read_text(encoding="utf-8")
    assert replay(expected, [installed()], tmp_path) == expected


def test_the_module_is_the_same_command(tmp_path: Path) -> None:
    expected = (COMMANDS / "mistakes.txt").read_text(encoding="utf-8")
    assert replay(expected, [sys.executable, "-m", "halbrand"], tmp_path) == expected


def test_a_command_prints_after_what_was_printed_before() -> None:
    code = "from halbrand import cli; print('before'); cli.main(['--version']); print('after')"
    done = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, check=True)
    version = rf"before\nhalbrand {re.escape(hb.__version__)}[^\n]*\nafter\n"
    assert re.fullmatch(version, done.stdout), done.stdout


@pytest.mark.skipif(sys.platform == "win32", reason="Windows has other signals")
@pytest.mark.parametrize(
    ("first", "second"),
    [
        (signal.SIGINT, signal.SIGINT),
        (signal.SIGTERM, signal.SIGTERM),
        (signal.SIGINT, signal.SIGTERM),
    ],
)
def test_a_second_signal_ends_the_command_at_once(
    first: signal.Signals, second: signal.Signals, tmp_path: Path
) -> None:
    (tmp_path / "traces").mkdir()
    os.mkfifo(tmp_path / "tools.toml")
    command = [installed(), "check", "traces", "--tools", "tools.toml"]
    pipe = subprocess.PIPE
    run = subprocess.Popen(command, cwd=tmp_path, stdout=pipe, stderr=pipe)
    # Nobody can write before the command reads the file. It then waits for the end of it, which
    # never comes.
    deadline = time.monotonic() + 60
    pipe_end = None
    while pipe_end is None:
        assert run.poll() is None and time.monotonic() < deadline, "it did not read the file"
        try:
            pipe_end = os.open(tmp_path / "tools.toml", os.O_WRONLY | os.O_NONBLOCK)
        except OSError:
            time.sleep(0.01)
    with os.fdopen(pipe_end, "w"):
        run.send_signal(first)
        time.sleep(0.3)
        assert run.poll() is None
        run.send_signal(second)
        deadline = time.monotonic() + 60
        while run.poll() is None:
            assert time.monotonic() < deadline, "the second signal did not end it"
            time.sleep(0.02)
            # Two equal ones can arrive as one.
            if first == second:
                run.send_signal(second)
        assert run.communicate() == (b"", b"")
    assert run.returncode == 130


# Withdraws the trial that is named, as a program that runs a command inside Python does.
WITHDRAW = """
import signal, sys
from halbrand import cli

# Python has another handler if a shell script started the tests with `&`.
signal.signal(signal.SIGINT, signal.default_int_handler)
code = cli.main(["withdraw", "s.hb", sys.argv[1], "--reason", "asked to"])
assert signal.getsignal(signal.SIGINT) is signal.default_int_handler
print("returned", code)
"""


@pytest.mark.skipif(sys.platform == "win32", reason="Windows has other signals")
def test_a_signal_that_comes_after_the_work_does_not_change_the_answer(tmp_path: Path) -> None:
    study = hb.Study.synthetic(tmp_path / "s.hb")
    trial = study.bundle.read_labels()[0]["trial_id"]
    ours, theirs = os.pipe()
    # The command cannot print what it did before somebody reads this.
    os.set_blocking(theirs, False)
    for size in (4096, 1):
        with contextlib.suppress(BlockingIOError):
            while os.write(theirs, b"." * size):
                pass
    os.set_blocking(theirs, True)
    command = [sys.executable, "-c", WITHDRAW, trial]
    run = subprocess.Popen(command, cwd=tmp_path, stdout=theirs, stderr=subprocess.PIPE)
    os.close(theirs)
    deadline = time.monotonic() + 60
    while not study.bundle.withdrawn_trials():
        assert run.poll() is None and time.monotonic() < deadline
        time.sleep(0.05)
    run.send_signal(signal.SIGINT)
    time.sleep(0.3)
    with open(ours, encoding="utf-8") as printed:
        text = printed.read().lstrip(".")
    assert run.communicate(timeout=60) == (None, b"")
    assert run.returncode == 0
    assert text.startswith(f"Withdrew {trial}")
    assert text.endswith("\nreturned 0\n")
