"""The command that pip installs prints the same as the Rust program, byte for byte.

Both are checked against the files in crates/halbrand/tests/commands. The script rewrite.sh there
writes them anew.
"""

from __future__ import annotations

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
@pytest.mark.parametrize("which", [signal.SIGINT, signal.SIGTERM])
def test_a_second_signal_ends_the_command_at_once(which: signal.Signals, tmp_path: Path) -> None:
    (tmp_path / "traces").mkdir()
    os.mkfifo(tmp_path / "tools.toml")
    command = [installed(), "check", "traces", "--tools", "tools.toml"]
    pipe = subprocess.PIPE
    run = subprocess.Popen(command, cwd=tmp_path, stdout=pipe, stderr=pipe)
    # This waits until the command reads the file. It then waits for the end of it, which never
    # comes.
    with (tmp_path / "tools.toml").open("w"):
        run.send_signal(which)
        time.sleep(0.3)
        assert run.poll() is None
        run.send_signal(which)
        assert run.communicate(timeout=20) == (b"", b"")
    assert run.returncode == 130


# Withdraws a trial while someone else changes the study. Signals come while it waits for them.
WITHDRAW = """
import fcntl, os, signal, sys, threading, time
from halbrand import cli

def interrupt():
    while signal.getsignal(signal.SIGINT) is signal.default_int_handler:
        time.sleep(0.001)
    for _ in range(int(sys.argv[1])):
        time.sleep(0.3)
        os.kill(os.getpid(), signal.SIGINT)
    time.sleep(0.3)
    lock.close()

# Python has another handler if a shell script started the tests with `&`.
signal.signal(signal.SIGINT, signal.default_int_handler)
lock = open("s.hb/.lock", "w")
fcntl.flock(lock, fcntl.LOCK_EX)
threading.Thread(target=interrupt, daemon=True).start()
code = cli.main(["withdraw", "s.hb", sys.argv[2], "--reason", "asked to"])
assert signal.getsignal(signal.SIGINT) is signal.default_int_handler
time.sleep(0.1)
print("returned", code)
"""


@pytest.mark.skipif(sys.platform == "win32", reason="Windows has other signals")
def test_a_command_that_finishes_after_a_signal_says_so(tmp_path: Path) -> None:
    study = hb.Study.synthetic(tmp_path / "s.hb")
    trial = study.bundle.read_labels()[0]["trial_id"]

    def withdraw(signals: int) -> subprocess.CompletedProcess[str]:
        command = [sys.executable, "-c", WITHDRAW, str(signals), trial]
        return subprocess.run(command, cwd=tmp_path, capture_output=True, text=True, timeout=60)

    twice = withdraw(signals=2)
    assert (twice.returncode, twice.stdout, twice.stderr) == (130, "", "")
    once = withdraw(signals=1)
    assert (once.returncode, once.stderr) == (0, "")
    assert once.stdout.startswith(f"Withdrew {trial}")
    assert once.stdout.endswith("\nreturned 0\n")
