"""Runs every command of an installed Halbrand that has no other package beside it.

Usage: python try_every_command.py <folder for its files>
"""

import importlib
import importlib.metadata
import pkgutil
import shutil
import subprocess
import sys
from pathlib import Path

import halbrand

HALBRAND = shutil.which("halbrand", path=Path(sys.executable).parent)


def run(*command: str, expect: int = 0) -> None:
    done = subprocess.run([HALBRAND, *command], capture_output=True, text=True)
    if done.returncode != expect:
        raise SystemExit(f"{command} ended with {done.returncode}, not {expect}:\n{done.stderr}")


def main() -> None:
    print(f"Python {sys.version}\n{halbrand.__file__}")
    assert "site-packages" in halbrand.__file__, "this is not an installed Halbrand"
    installed = {package.name for package in importlib.metadata.distributions()}
    assert installed <= {"halbrand", "pip", "setuptools"}, f"other packages: {installed}"
    for module in pkgutil.walk_packages(halbrand.__path__, "halbrand."):
        importlib.import_module(module.name)

    folder = Path(sys.argv[1])
    traces, imported, made = (str(folder / name) for name in ("traces", "traces.hb", "demo.hb"))
    run("--help")
    run("--version")
    run("demo", "--traces", traces)
    run("check", traces, expect=3)
    run("diff", traces, traces, "--agents", "careful,quick", expect=3)
    run("import", traces, "--list-tools")
    run("import", traces, "--out", imported)
    run("plan", imported)
    run("demo", "--out", made)
    for study in (imported, made):
        run("check", study, expect=3)
        run("audit", study)
        run("fit", study)
        run("test", study)
        run("report", study)
    run("compare", imported, made)
    run("withdraw", imported, "task-01/editor/quick", "--reason", "asked to", "--delete")
    for preset in ("companion", "nine-agents"):
        run("demo", "--preset", preset, "--out", str(folder / preset))
    settings = folder / "study.toml"
    shutil.copy(Path(imported, "study.toml"), settings)
    run("new", str(settings), "--out", str(folder / "empty.hb"))


if __name__ == "__main__":
    main()
