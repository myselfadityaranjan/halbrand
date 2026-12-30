"""The examples in docs/data-contract.md work as they are printed there."""

from __future__ import annotations

import re
from pathlib import Path

import pytest

import halbrand as hb
from halbrand.adapters import list_tools
from halbrand.cli import main

DOCS = Path(__file__).parent.parent / "docs/data-contract.md"


@pytest.fixture
def example(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """A folder with every file that has a title in the docs."""
    blocks = re.findall(
        r'^```\w+ title="([\w.]+)"\n(.*?)^```$', DOCS.read_text(encoding="utf-8"), re.M | re.S
    )
    assert {name for name, _ in blocks} == {"runs.jsonl", "tools.toml"}
    for name, text in blocks:
        (tmp_path / name).write_text(text, encoding="utf-8")
    monkeypatch.chdir(tmp_path)
    return tmp_path


def test_the_format_of_our_own_imports_as_printed(
    example: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    command = "import runs.jsonl --tools tools.toml --out study.hb"
    assert f"halbrand {command}\n" in DOCS.read_text(encoding="utf-8")
    assert main(command.split()) == 0
    assert "the machine stopped" in capsys.readouterr().out
    bundle = hb.Study(example / "study.hb").bundle
    actions: dict[str, list[str]] = {}
    for event in bundle.read_observations():
        actions.setdefault(event["trial_id"], []).append(event["event_kind"])
    assert actions == {
        "fix-login/my-harness/model-a": ["search", "edit", "test"],
        "fix-login/my-harness/model-b/1": ["read"],
    }
    status = {row["trial_id"]: row["terminal_status"] for row in bundle.read_assignments()}
    assert status == {
        "fix-login/my-harness/model-a": "completed",
        "fix-login/my-harness/model-b/1": "completed",
        "fix-login/my-harness/model-b/2": "failed",
    }


def test_the_rules_for_tools_work_as_printed(example: Path) -> None:
    text = DOCS.read_text(encoding="utf-8")
    table = text.split("| Rule | Meaning |\n|---|---|\n")[1].split("\n\n")[0]
    rules = [rule for row in table.splitlines() for rule in re.findall(r"`([^`]+)`", row[:75])]
    rules = [rule for rule in rules if rule[0] in '"{']
    assert len(rules) == 11
    lines = [f"tool_{number} = {rule}" for number, rule in enumerate(rules)]
    alias = 'my-harness = "claude-code"'
    assert f"`{alias}`" in text
    for content in ("[my-harness]\n" + "\n".join(lines), alias):
        (example / "all.toml").write_text(content, encoding="utf-8")
        found = list_tools("runs.jsonl", tools="all.toml")
        assert found.startswith("[my-harness]\n") and 'shell = "?"  # 1 call' in found
