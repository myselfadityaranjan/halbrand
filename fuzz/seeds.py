"""Writes the inputs that fuzzing starts from: the files that the other tests use."""

import json
import re
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
TRACES = ROOT / "crates/halbrand-traces/tests"
STUDIES = ROOT / "tests/fixtures/bundles"
# In the order of FILES in targets/study.rs.
FILES = [
    "assignments.parquet",
    "observations.parquet",
    "context.parquet",
    "labels.parquet",
    "splits.parquet",
    "withdrawal_ledger.json",
    "study.toml",
    "manifest.json",
]


def write(target: str, seeds: list[bytes]) -> None:
    folder = HERE / "corpus" / target
    folder.mkdir(parents=True, exist_ok=True)
    for number, seed in enumerate(seeds):
        (folder / f"seed-{number}").write_bytes(seed)
    print(f"{target}: {len(seeds)} seeds")


def events() -> bytes:
    recording = json.loads((ROOT / "tests/fixtures/west_gate/events_parity.json").read_bytes())
    request = {"views": recording["views"], "cutoffs_ms": recording["cutoffs_ms"]}
    trials = [{key: recording[key] for key in ("trial_id", "observations")}]
    return f"{json.dumps(request)}\n{json.dumps(trials)}".encode()


def commands() -> list[bytes]:
    """The commands in the tests of the shell reader, one per string."""
    tests = "".join(path.read_text("utf-8") for path in TRACES.glob("*.rs"))
    found = {text for text in re.findall(r'"((?:[^"\\]|\\.)*)"', tests) if " " in text}
    return [text.replace('\\"', '"').replace("\\n", "\n").encode() for text in sorted(found)]


write(
    "trace",
    [p.read_bytes() for p in sorted((TRACES / "fixtures").glob("*.*")) if p.suffix != ".md"],
)
write("command", commands())
write("events", [events()])
write("settings", [p.read_bytes() for p in sorted(STUDIES.glob("*/study.toml"))])
write("model", [p.read_bytes() for p in sorted(STUDIES.glob("*/model/*.json"))])
write(
    "study",
    [
        bytes([number]) + (study / name).read_bytes()
        for study in sorted(p for p in STUDIES.iterdir() if p.is_dir())
        for number, name in enumerate(FILES)
        if (study / name).exists()
    ],
)
