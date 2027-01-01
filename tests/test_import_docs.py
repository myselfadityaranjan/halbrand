"""The examples in docs/import.md and docs/opentelemetry.md work as they are printed there."""

from __future__ import annotations

import ast
import json
import re
from fnmatch import fnmatchcase
from pathlib import Path

import pytest

import halbrand as hb
from halbrand.adapters import import_traces, list_tools, read_trace
from halbrand.cli import main

DOCS = Path(__file__).parent.parent / "docs/import.md"
SPANS = DOCS.with_name("opentelemetry.md")
FIXTURES = DOCS.parent.parent / "crates/halbrand-traces/tests/fixtures"
ACTIONS = ("read", "search", "edit", "run", "test", "other")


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
    example: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    command = "import runs.jsonl --tools tools.toml --out own.hb"
    text = DOCS.read_text(encoding="utf-8")
    assert f"halbrand {command}\n" in text
    [failed] = re.findall(r"^\| Your own format \| `status` is `(\w+)` \|$", text, re.M)
    assert f'"status": "{failed}", "reason": "the machine stopped"' in text
    assert main(command.split()) == 0
    assert "the machine stopped" in capfd.readouterr().out
    bundle = hb.Study(example / "own.hb").bundle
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


def layouts() -> list[tuple[str, str]]:
    """The paths on the page, and the layout for each."""
    text = DOCS.read_text(encoding="utf-8")
    table = text.split("| A path in your folder | Layout |\n|---|---|\n")[1].split("\n\n")[0]
    rows = [re.findall(r"`([^`]+)`", row) for row in table.splitlines()]
    # The files that the collector of OpenTelemetry writes: one for each task, or a folder.
    text = SPANS.read_text(encoding="utf-8")
    collected = re.findall(r"\bpath: traces/([^\s`]+).*?--layout \"([^\"]+)\"", text, re.S)
    assert len(collected) == 2
    rows += [(path.replace("my-model", "gpt-5"), layout) for path, layout in collected]
    return [(path, layout) for path, layout in rows]


@pytest.mark.parametrize("path, layout", layouts())
def test_every_layout_reads_the_path_beside_it(path: str, layout: str, tmp_path: Path) -> None:
    command = {"name": "execute_bash", "arguments": json.dumps({"command": "ls"})}
    calls = [{"id": "1", "type": "function", "function": command}]
    trace = json.dumps([{"role": "assistant", "content": "", "tool_calls": calls}])
    assert "gpt-5" in path
    for agent in ("gpt-5", "sonnet-4"):
        file = tmp_path / "traces" / path.replace("gpt-5", agent)
        file.parent.mkdir(parents=True)
        file.write_text(trace, encoding="utf-8")
    import_traces(tmp_path / "traces", tmp_path / "study.hb", layout=layout)
    bundle = hb.Study(tmp_path / "study.hb").bundle
    context = {row["trial_id"]: row for row in bundle.read_context()}
    assert len(context) == 2
    [trial] = [row["trial_id"] for row in bundle.read_labels() if row["target"] == "gpt-5"]
    row = context[trial]
    group = row.get("group", "")
    names = {
        "harness": row["runner"],
        "agent": "gpt-5",
        "task": row["task_lineage"].removeprefix(f"{group}/"),
        "group": group,
        "version": row.get("harness_version", ""),
        "run": trial.rsplit("/", 1)[-1],
    }
    # With the names that were read, the layout is the path again.
    for name, value in names.items():
        layout = layout.replace(f"{{{name}}}", value)
    assert fnmatchcase(path, layout)


def python_that_reads_spans() -> list[str]:
    """The code in the last section on how to record spans. The code before it writes them."""
    text = SPANS.read_text(encoding="utf-8").split("\n### Try one file first\n")[1]
    return re.findall(r"^```python\n(.*?)^```$", text, re.M | re.S)


def test_one_file_of_spans_can_be_tried(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture[str]
) -> None:
    text = SPANS.read_text(encoding="utf-8")
    code, _ = python_that_reads_spans()
    [path] = re.findall(r"^    path: (\S+)$", text, re.M)
    assert f'Path("{path}")' in code
    file = tmp_path / path
    file.parent.mkdir(parents=True)
    monkeypatch.chdir(tmp_path)
    spans = (FIXTURES / "otel_claude_code.jsonl").read_text(encoding="utf-8")
    file.write_text(spans, encoding="utf-8")
    exec(compile(code, "<page>", "exec"), {})
    assert capfd.readouterr().out.startswith("[(1, 'Read'), (2, 'Agent'), (3, 'Bash')")
    # Without the span of the agent, the code stops with the words that the page explains.
    lines = [line for line in spans.splitlines() if "claude_code.interaction" not in line]
    assert len(lines) < len(spans.splitlines())
    file.write_text("\n".join(lines), encoding="utf-8")
    with pytest.raises(hb.TracesError) as refused:
        exec(compile(code, "<page>", "exec"), {})
    start, _, reason = str(refused.value).partition(": ")
    assert f'"{start}"' in text and f"| {reason.split(', so')[0]} |" in text


def test_a_file_of_tools_can_be_tried_on_one_file_of_spans(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture[str]
) -> None:
    text = SPANS.read_text(encoding="utf-8")
    code, with_tools = python_that_reads_spans()
    [path] = re.findall(r"^    path: (\S+)$", text, re.M)
    target = tmp_path / path
    target.parent.mkdir(parents=True)
    # Build a self-contained OTLP JSON trace with three `shell` tool calls.
    spans = [
        {
            "traceId": f"{1:032x}",
            "spanId": f"{1:016x}",
            "parentSpanId": "",
            "name": "agent",
            "startTimeUnixNano": "1000000",
            "endTimeUnixNano": "9000000",
            "attributes": [
                {"key": "gen_ai.operation.name", "value": {"stringValue": "invoke_agent"}}
            ],
        },
        *[
            {
                "traceId": f"{1:032x}",
                "spanId": f"{i + 1:016x}",
                "parentSpanId": f"{1:016x}",
                "name": "shell",
                "startTimeUnixNano": str((i + 1) * 1_000_000),
                "endTimeUnixNano": str((i + 1) * 1_000_000 + 500_000),
                "attributes": [
                    {"key": "gen_ai.operation.name", "value": {"stringValue": "execute_tool"}},
                    {"key": "gen_ai.tool.name", "value": {"stringValue": "shell"}},
                    {
                        "key": "gen_ai.tool.call.arguments",
                        "value": {"stringValue": json.dumps({"command": cmd})},
                    },
                ],
            }
            for i, cmd in enumerate(("ls", "cat a.py", "pytest"), start=1)
        ],
    ]
    target.write_text(
        json.dumps({"resourceSpans": [{"scopeSpans": [{"spans": spans}]}]}),
        encoding="utf-8",
    )
    monkeypatch.chdir(tmp_path)
    names: dict[str, object] = {}
    with pytest.raises(hb.UnknownToolsError) as asked:
        exec(compile(code, "<page>", "exec"), names)

    # The page says which line stands above the list, and an empty line ends it.
    [line] = re.findall(r"a list of tools below the line `(.+?)`", text)
    _, _, tools = str(asked.value).partition(f"\n{line}\n")
    rules = tools.partition("\n\n")[0].replace('"?"', '{ shell = "command" }')
    [name] = re.findall(r'tools="(.+)"', with_tools)
    [sections] = re.findall(r"section `(.+?)` counts for every harness, and `(.+?)` for", text)
    for section in (line, *sections):
        Path(name).write_text(f"{section}\n{rules}\n", encoding="utf-8")
        exec(compile(with_tools, "<page>", "exec"), names)
        assert capfd.readouterr().out == "[(1, 'shell'), (2, 'shell'), (3, 'shell')]\n"
    # The name of the harness is in the path, which this code does not see.
    Path(name).write_text(f"[my-harness]\n{rules}\n", encoding="utf-8")
    with pytest.raises(hb.UnknownToolsError):
        exec(compile(with_tools, "<page>", "exec"), names)


def test_a_span_of_your_own_counts_by_its_attribute_and_not_by_its_name(tmp_path: Path) -> None:
    text = SPANS.read_text(encoding="utf-8")
    [attributes] = re.findall(r"attributes=({.+?})\)", text)
    [(kind, of_a_run)] = ast.literal_eval(attributes).items()
    head = f"| `{kind}` | Write the span around |\n|---|---|\n"
    table = text.split(head)[1].split("\n\n")[0]
    run, team, call, tool = re.findall(r"`([\w.]+)`", table)
    assert run == of_a_run

    def span(
        number: int,
        above: int,
        says: dict[str, str],
        name: str = "x",
        *,
        start: int | None = None,
        end: int | None = None,
        **more: int,
    ) -> object:
        return {
            "traceId": f"{1:032x}",
            "spanId": f"{number:016x}",
            "parentSpanId": f"{above:016x}" if above else "",
            "name": name,
            "startTimeUnixNano": str(number if start is None else start),
            "endTimeUnixNano": str(100 - number if end is None else end),
            "attributes": [{"key": key, "value": {"stringValue": says[key]}} for key in says],
            **more,
        }

    rules = tmp_path / "tools.toml"
    rules.write_text('["*"]\n"*" = "other"\n', encoding="utf-8")

    def tools(*spans: object) -> list[str]:
        file = {"resourceSpans": [{"scopeSpans": [{"spans": spans}]}]}
        actions = read_trace(json.dumps(file), tools=rules)
        assert actions
        return [name for _, name in actions.tools]

    agent, shell = {kind: run}, {kind: call, tool: "shell"}
    pair = [
        span(3, 2, agent, start=3, end=40),
        span(4, 3, shell, start=4, end=30),
        span(5, 2, agent, start=50, end=90),
        span(6, 5, shell, start=55, end=80),
    ]
    # An agent asks a server, which makes a call.
    request = [span(1, 0, agent), span(3, 2, {}, kind=2), span(4, 3, shell)]
    # What the new span is, the span above it, the other spans, and the calls that count then.
    for value, above, others, expected in [
        (run, 0, [span(3, 2, shell)], ["shell"]),
        (team, 0, pair, ["shell", "shell"]),
        (call, 1, request, ["ask"]),
    ]:
        assert tools(span(2, above, {kind: value, tool: "ask"}), *others) == expected
        if value == call:
            # Without the attribute, span 2 is not treated as the tool call "ask".
            assert tools(span(2, above, {}, name=value), *others) == ["shell"]
        else:
            with pytest.raises(hb.TracesError):
                tools(span(2, above, {}, name=value), *others)
