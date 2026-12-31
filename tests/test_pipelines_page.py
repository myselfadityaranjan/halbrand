"""The workflows and the commands for a shell in docs/pipelines.md do what the page says."""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

import halbrand as hb
from halbrand import cli

ROOT = Path(__file__).parent.parent
PAGE = (ROOT / "docs" / "pipelines.md").read_text(encoding="utf-8")

needs_a_shell = pytest.mark.skipif(sys.platform == "win32", reason="the workflows run on Linux")


def block(language: str, title: str) -> str:
    start = re.escape(f'```{language} title="{title}"')
    [text] = re.findall(rf"^{start}\n(.*?)^```$", PAGE, re.M | re.S)
    return text


def workflow(file: str) -> str:
    return block("yaml", file)


def steps(file: str) -> dict[str, str]:
    """What each step with a name runs, or an empty text if it uses an action."""
    found = {}
    for step in f"\n{workflow(file)}".split("\n      - ")[1:]:
        name = re.match(r"name: (.*)\n", step)
        one = re.search(r"^        run: ([^|\n].*)$", step, re.M)
        many = re.search(r"^        run: \|\n((?:          .*\n?)+)", step, re.M)
        if name:
            found[name[1]] = one[1] if one else re.sub("(?m)^ {10}", "", many[1]) if many else ""
    return found


class Runner:
    """Runs steps as GitHub does on Linux, with other programs in place of those we do not have."""

    def __init__(self, folder: Path) -> None:
        self.folder = folder
        self.programs = folder / "programs"
        self.programs.mkdir()
        script = shutil.which("halbrand", path=str(Path(sys.executable).parent))
        assert script, "pip did not install the command"
        (self.programs / "halbrand").symlink_to(script)
        self.summary = folder / "summary.md"

    def program(self, name: str, code: str, folder: Path | None = None) -> None:
        file = (folder or self.programs) / name
        file.write_text(f"#!/bin/sh\n{code}\n", encoding="utf-8")
        file.chmod(0o755)

    def run(self, script: str, **env: str) -> int:
        path = f"{self.programs}{os.pathsep}{os.environ['PATH']}"
        env = {**os.environ, "PATH": path, "GITHUB_STEP_SUMMARY": str(self.summary), **env}
        command = ["bash", "-e", "-c", script]
        return subprocess.run(command, cwd=self.folder, env=env, capture_output=True).returncode

    def said(self, name: str) -> str:
        file = self.folder / name
        return file.read_text(encoding="utf-8") if file.exists() else ""


@pytest.fixture
def runner(tmp_path: Path) -> Runner:
    return Runner(tmp_path)


def agent_that_becomes(new: str, runner: Runner) -> None:
    """Makes `run-agent` write the traces of an agent, and `gh` have those of `careful`."""
    made = runner.folder / "made"
    assert runner.run("halbrand demo --traces made") == 0
    runner.program(
        "run-agent",
        "for harness in editor terminal; do\n"
        '  mkdir -p "$1/$harness"\n'
        f'  cp -R "{made}/$harness/{new}" "$1/$harness/"\n'
        "done",
        runner.folder,
    )
    runner.program(
        "gh",
        'echo "$*" >> gh.txt\n'
        'case "$1 $2" in\n'
        '  "run list") echo "$LAST" ;;\n'
        '  "run download") for harness in editor terminal; do\n'
        '    mkdir -p "traces-old/$harness"\n'
        f'    cp -R "{made}/$harness/careful" "traces-old/$harness/"\n'
        "  done ;;\n"
        "esac",
    )


# The agent `quick` is made to solve fewer tasks than `careful`.
@needs_a_shell
@pytest.mark.parametrize(
    "new, passes, answer", [("quick", False, "**WORSE.**"), ("careful", True, "**CAN'T TELL.**")]
)
def test_the_workflow_for_versions(new: str, passes: bool, answer: str, runner: Runner) -> None:
    agent_that_becomes(new, runner)
    run = steps("agent.yml")
    assert runner.run(run["Run the agent on the tasks"]) == 0
    assert runner.run(run["Get the traces of main"], LAST="17") == 0
    assert "run download 17 --name agent-traces --dir traces-old" in runner.said("gh.txt")
    assert (runner.run(run["Compare with main"]) == 0) == passes
    assert runner.run(run["Show the report"], PULL_REQUEST="5") == 0
    assert answer in runner.said("report.md")
    assert runner.said("summary.md") == runner.said("report.md")
    comment = "pr comment 5 --edit-last --create-if-none --body-file report.md\n"
    assert runner.said("gh.txt").endswith(comment)


@needs_a_shell
def test_the_workflow_for_versions_stops_without_traces_or_with_an_error(runner: Runner) -> None:
    agent_that_becomes("careful", runner)
    run = steps("agent.yml")
    assert runner.run(run["Get the traces of main"], LAST="") == 1
    assert "download" not in runner.said("gh.txt")
    # There are no traces at all.
    assert runner.run(run["Compare with main"]) == 1
    assert runner.run(run["Show the report"], PULL_REQUEST="5") == 0
    assert "comment" not in runner.said("gh.txt") and not runner.said("summary.md")


def write_versions(folder: Path, files: list[str], solved: dict[str, list[str]]) -> None:
    """Writes the same traces for both versions, and a `solved.txt` for each."""
    for version, names in solved.items():
        for number, file in enumerate(files):
            trace = folder / f"traces-{version}" / file
            trace.parent.mkdir(parents=True, exist_ok=True)
            look = {"role": "assistant", "content": "I look.\n```bash\nls\n```"}
            content = {
                "trajectory_format": "mini-swe-agent-1",
                "info": {"exit_status": "Submitted"},
                "messages": [look] * (1 + number % 7),
            }
            trace.write_text(json.dumps(content), "utf-8")
        lines = "".join(f"{name}\n" for name in names)
        (folder / f"traces-{version}" / "solved.txt").write_text(lines, "utf-8")


@needs_a_shell
@pytest.mark.parametrize("solved, passes, answer", [(10, False, "WORSE"), (40, True, "CAN'T TELL")])
def test_the_workflow_for_traces_without_results(
    solved: int, passes: bool, answer: str, runner: Runner
) -> None:
    run = steps("Two steps of agent.yml")
    files = [f"my-harness/my-agent/task-{task}.json" for task in range(40)]
    write_versions(runner.folder, files, {"old": files, "new": files[:solved]})
    # Without the program, the report knows no results.
    assert runner.run("halbrand diff traces-old traces-new > before.md") == 4
    (runner.folder / "add_results.py").write_text(block("python", "add_results.py"), "utf-8")
    runner.program("python", f'exec "{sys.executable}" "$@"')
    assert (runner.run(run["Compare with main"]) == 0) == passes
    assert f"**{answer}.**" in runner.said("report.md")

    # A name that fits no trace is a mistake in `run-agent`.
    assert runner.run("mv versions/old traces-old; mv versions/new traces-new") == 0
    wrong = "my-harness/my-agent/task-99.json"
    assert runner.run(f"rm -r versions versions.hb; echo {wrong} >> traces-new/solved.txt") == 0
    assert runner.run(run["Compare with main"]) == 1


def layouts_of_the_program() -> list[tuple[str, str]]:
    """A trace and the layout for it, from the table below the program."""
    table = PAGE.split("| A line of `solved.txt` | `layout` |\n")[1].split("\n\n")[0]
    rows = [re.findall(r"`([^`]+)`", row) for row in table.splitlines()[1:]]
    return [(cells[0], cells[-1].strip('"')) for cells in rows]


@pytest.mark.parametrize("path, layout", layouts_of_the_program())
def test_the_program_adds_a_result_to_the_right_run(
    path: str, layout: str, tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    """Also if a version ran a task several times or in two harnesses, or if tasks are related."""
    program = block("python", "add_results.py")
    [used] = re.findall(r"^layout = .*$", program, re.M)
    program = program.replace(used, f'layout = "{layout}"')
    # Forty tasks. If the path has the number of a run, each task was run twice.
    files = [
        f"{harness}/{path.partition('/')[2]}".replace("run-2", f"run-{run}").replace(
            "task-1" if "task-1" in path else "django-11099", f"task-{task}"
        )
        for harness in ("harness-a", "harness-b")
        for run in ((1, 2) if "run-2" in path else (1,))
        for task in range(20)
    ]
    assert len(set(files)) == (80 if "run-2" in path else 40)
    solved = {"old": files, "new": files[: len(files) // 2]}
    write_versions(tmp_path, files, solved)
    (tmp_path / "versions").mkdir()
    for version in solved:
        (tmp_path / f"traces-{version}").rename(tmp_path / "versions" / version)
    done = subprocess.run([sys.executable, "-c", program], cwd=tmp_path)
    assert done.returncode == 0, capfd.readouterr().err

    study = hb.Study(tmp_path / "versions.hb").bundle
    agent = {run["trial_id"]: run["target"] for run in study.read_labels()}
    harness = {run["trial_id"]: run["runner"] for run in study.read_context()}
    results = [(agent[r["trial_id"]], harness[r["trial_id"]], r) for r in study.read_outcomes()]
    assert len(results) == 2 * len(files)
    for version, where, result in results:
        assert result["solved"] == (version == "old" or where == "harness-a"), result


@needs_a_shell
def test_the_workflow_for_comparisons(runner: Runner) -> None:
    run = steps("comparison.yml")
    assert runner.run(run["Check the comparison"]) == 1
    assert runner.run(run["Show the report"]) == 0
    assert not runner.said("summary.md")

    # In the made-up traces, the harness decides what sets two agents apart.
    assert runner.run("halbrand demo --traces traces") == 0
    assert runner.run(run["Check the comparison"]) == 1
    assert runner.run(run["Show the report"]) == 0
    assert "\nYES. " in runner.said("report.txt")
    assert runner.said("summary.md") == f"```\n{runner.said('report.txt')}```\n"

    # These tasks do not settle whether it does for these two.
    assert runner.run("rm -r traces/*/quick traces/*/twin-a") == 0
    assert runner.run(run["Check the comparison"]) == 0
    assert "\nCAN'T TELL. " in runner.said("report.txt")


@needs_a_shell
def test_both_workflows_build_the_chosen_commit(runner: Runner) -> None:
    for name in ("rustup", "cargo"):
        runner.program(name, f'echo "{name} $*" >> built.txt')
    build = steps("agent.yml")["Build Halbrand"]
    assert build == steps("comparison.yml")["Build Halbrand"]
    assert runner.run(build, HALBRAND_COMMIT="abc123") == 0
    assert runner.said("built.txt") == (
        "rustup toolchain install stable --profile minimal\n"
        "cargo +stable install --locked --git https://github.com/myselfadityaranjan/halbrand "
        "--rev abc123 halbrand\n"
    )


@needs_a_shell
def test_the_step_with_python_installs_the_chosen_commit(runner: Runner) -> None:
    runner.program("rustup", 'echo "rustup $*" >> built.txt')
    runner.program("pip", 'echo "$RUSTUP_TOOLCHAIN pip $*" >> built.txt')
    runner.program("python3", 'mkdir -p "$3/bin"; cp programs/pip "$3/bin/"')
    build = steps("Two steps of agent.yml")["Build Halbrand with Python"]
    env = {"HOME": str(runner.folder), "GITHUB_PATH": str(runner.folder / "path.txt")}
    assert runner.run(build, HALBRAND_COMMIT="abc123", **env) == 0
    assert runner.said("path.txt") == f"{runner.folder}/halbrand/bin\n"
    assert runner.said("built.txt") == (
        "rustup toolchain install stable --profile minimal\n"
        "stable pip install git+https://github.com/myselfadityaranjan/halbrand@abc123\n"
    )


@needs_a_shell
def test_only_a_worse_version_stops_the_short_command(runner: Runner) -> None:
    [command] = re.findall(r"^halbrand diff .*\|\|.*$", PAGE, re.M)
    for code, stops in [(0, False), (2, True), (3, True), (4, False), (130, True)]:
        (runner.programs / "halbrand").unlink(missing_ok=True)
        runner.program("halbrand", f"exit {code}")
        assert (runner.run(command) != 0) == stops, code


def test_the_workflows_are_valid_and_use_actions_at_a_commit() -> None:
    # It comes with the packages that build these pages.
    yaml = pytest.importorskip("yaml")
    for file in ("agent.yml", "comparison.yml"):
        [job] = yaml.safe_load(workflow(file))["jobs"].values()
        named = {step["name"]: step.get("run", "") for step in job["steps"] if "name" in step}
        assert named == steps(file)
        for step in job["steps"]:
            assert ("run" in step) != ("uses" in step)
            uses = step.get("uses")
            assert uses is None or re.fullmatch(r"actions/[a-z-]+@[0-9a-f]{40}", uses)


def test_every_report_has_the_fields_in_the_table(
    tmp_path: Path, capfd: pytest.CaptureFixture[str]
) -> None:
    table = PAGE.split("| Field | Meaning |\n| --- | --- |\n")[1].split("\n\n")[0]
    fields = re.findall(r"^\| `(\w+)` \| (.*) \|$", table, re.M)
    assert len(fields) == len(table.splitlines())
    traces = str(tmp_path / "traces")
    assert cli.main(["demo", "--traces", traces]) == 0
    capfd.readouterr()
    commands = {
        "diff": ["diff", traces, traces, "--agents", "careful,quick"],
        "check": ["check", traces],
    }
    for command, words in commands.items():
        assert cli.main([*words, "--json"]) == 3
        report = json.loads(capfd.readouterr().out)
        assert [name for name, _ in fields if name not in report] == []
        meaning = dict(fields)
        assert command == report["command"] and f"`{command}`" in meaning["command"]
        [answers] = re.findall(rf"For `{command}`: ([^.]*)", meaning["answer"])
        assert report["answer"] in re.findall(r"`(\w+)`", answers)


def test_the_table_of_exit_codes_is_that_of_the_program() -> None:
    script = [sys.executable, "-m", "halbrand", "--help"]
    said = subprocess.run(script, capture_output=True, text=True, check=True).stdout
    listed = re.findall(r"^  (\d+) ", said.split("Exit codes:")[1], re.M)
    table = PAGE.split("## Exit codes")[1].split("\n\n")[2]
    assert re.findall(r"^\| (\d+) \|", table, re.M) == listed == ["0", "2", "3", "4", "130"]
