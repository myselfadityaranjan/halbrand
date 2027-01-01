"""One evaluation with Inspect. Started by run_lib.py: python inspect_runs.py <scenario> <folder for the logs>"""

import json
import os
import sys
import time

from inspect_ai import Task, eval, eval_set, task
from inspect_ai.agent import agent, as_tool, handoff, react, run
from inspect_ai.dataset import Sample
from inspect_ai.model import ModelOutput, get_model
from inspect_ai.scorer import includes
from inspect_ai.solver import generate
from inspect_ai.tool import ToolError, bash, mcp_server_stdio, python, tool

NAME, FOLDER = sys.argv[1], sys.argv[2]
MODEL = "openai-api/fake/scripted-model"
REPO = os.getcwd()


def note(name, **arguments):
    with open(os.environ["TOOL_LOG"], "a") as log:
        log.write(
            json.dumps({"time": time.time(), "by": "tool", "tool": name, "arguments": arguments})
            + "\n"
        )


@tool
def read_file():
    async def execute(path: str) -> str:
        """Read a file.

        Args:
            path: Path of the file.
        """
        note("read_file", path=path)
        if not os.path.exists(f"{REPO}/{path}"):
            raise ToolError(f"There is no file {path}")
        return open(f"{REPO}/{path}").read()

    return execute


@tool
def search():
    async def execute(pattern: str, limit: int = 10) -> str:
        """Search all files for a text.

        Args:
            pattern: The text.
            limit: The most lines to return.
        """
        note("search", pattern=pattern, limit=limit)
        lines = [
            f"{f}: {line.strip()}"
            for f in sorted(os.listdir(REPO))
            if f.endswith(".py")
            for line in open(f"{REPO}/{f}")
            if pattern in line
        ]
        return "\n".join(lines[:limit])

    return execute


@tool
def edit_file():
    async def execute(path: str, old: str, new: str) -> str:
        """Replace a text in a file.

        Args:
            path: Path of the file.
            old: The text to replace.
            new: The new text.
        """
        note("edit_file", path=path, old=old, new=new)
        text = open(f"{REPO}/{path}").read()
        open(f"{REPO}/{path}", "w").write(text.replace(old, new))
        return "changed"

    return execute


@tool
def run_tests():
    async def execute(verbose: bool = False) -> str:
        """Run the tests.

        Args:
            verbose: Say more.
        """
        note("run_tests", verbose=verbose)
        return "1 failed" if "/ 10\n" in open(f"{REPO}/calc.py").read() else "2 passed"

    return execute


@tool
def broken():
    async def execute(text: str) -> str:
        """Always breaks with an error of Python, which ends the sample.

        Args:
            text: Any text.
        """
        note("broken", text=text)
        raise ValueError("this tool is broken")

    return execute


def tools():
    return [read_file(), search(), edit_file(), run_tests()]


def samples(*names):
    return [
        Sample(
            id=f"calc-{n.lower()}", input=f"Repair the function discount. TASK-{n}", target="done"
        )
        for n in names
    ]


def helper():
    return react(
        name="helper",
        description="Knows the rules of the shop",
        prompt="You are the helper SYSTEM-HELPER.",
        tools=[read_file(), search()],
    )


@agent
def two_stages():
    async def execute(state):
        state = await run(
            react(
                name="planner",
                prompt="You are the planner SYSTEM-PLANNER.",
                tools=[read_file(), search()],
            ),
            state,
        )
        return await run(
            react(
                name="coder",
                prompt="You are the coder SYSTEM-CODER.",
                tools=[edit_file(), run_tests()],
            ),
            state,
        )

    return execute


@task
def calc(solver=None, names=("MAIN",), **more):
    return Task(
        dataset=samples(*names),
        solver=solver or react(prompt="You are a careful programmer.", tools=tools()),
        scorer=includes(),
        **more,
    )


def go(made, model=MODEL, **more):
    options = {
        "log_dir": FOLDER,
        "display": "none",
        "max_retries": 1,
        "max_samples": 1,
        "log_format": "eval",
        "score": True,
        **more,
    }
    print([log.status for log in eval(made, model=model, **options)])


if NAME in ("single", "parallel", "model_error", "compact_text"):
    go(calc())
elif NAME == "single_json":
    go(calc(), log_format="json")
elif NAME == "no_call":
    go(calc(react(prompt="You are a careful programmer.", tools=tools(), submit=False)))
elif NAME == "generate":
    go(calc(generate()))
elif NAME == "builtin_tools":
    go(
        calc(
            react(prompt="You are a careful programmer.", tools=[bash(), python()]), sandbox="local"
        )
    )
elif NAME == "samples":
    go(calc(names=("A", "B", "C", "D")), max_samples=4)
elif NAME == "samples_json":
    go(calc(names=("A", "B", "C", "D")), max_samples=4, log_format="json")
elif NAME in ("stopped", "killed"):
    go(calc(names=("A", "B", "C")), log_buffer=1)
elif NAME == "sample_error":
    go(
        calc(
            react(prompt="You are a careful programmer.", tools=[*tools(), broken()]),
            names=("A", "B", "C"),
        ),
        fail_on_error=False,
    )
elif NAME == "task_error":
    go(
        calc(
            react(prompt="You are a careful programmer.", tools=[*tools(), broken()]),
            names=("A", "B", "C"),
        )
    )
elif NAME == "epochs":
    go(calc(), epochs=2)
elif NAME == "message_limit":
    go(calc(), message_limit=6)
elif NAME == "handoff":
    go(calc(react(prompt="You are a careful programmer.", tools=[*tools(), handoff(helper())])))
elif NAME == "subagent":
    go(calc(react(prompt="You are a careful programmer.", tools=[*tools(), as_tool(helper())])))
elif NAME == "workflow":
    go(calc(two_stages()))
elif NAME == "mcp":
    shop = mcp_server_stdio(
        name="shop",
        command=sys.executable,
        args=[os.environ["SHOP"]],
        env={"TOOL_LOG": os.environ["TOOL_LOG"]},
    )
    go(calc(react(prompt="You are a careful programmer.", tools=[read_file(), shop])))
elif NAME == "mock_model":
    answers = [
        ModelOutput.for_tool_call("mockllm/model", "read_file", {"path": "calc.py"}),
        ModelOutput.for_tool_call("mockllm/model", "run_tests", {"verbose": True}),
        ModelOutput.for_tool_call("mockllm/model", "submit", {"answer": "done"}),
    ]
    go(calc(), model=get_model("mockllm/model", custom_outputs=answers))
elif NAME == "eval_set":
    print(
        eval_set(
            [
                calc(names=("A",)),
                Task(
                    name="calc_two",
                    dataset=samples("B"),
                    solver=react(tools=tools()),
                    scorer=includes(),
                ),
            ],
            log_dir=FOLDER,
            model=MODEL,
            display="none",
            max_retries=1,
        )[0]
    )
else:
    sys.exit(f"unknown scenario {NAME}")
