"""smolagents, traced by OpenInference as its documentation shows it."""

import os
import sys
import threading

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from common import *  # noqa: F403
from openinference.instrumentation.smolagents import SmolagentsInstrumentor

SmolagentsInstrumentor().instrument(tracer_provider=tracer_provider("smol-demo"))

import tools as plain_tools
from smolagents import OpenAIModel, ToolCallingAgent, tool

TOOLS = [tool(f) for f in plain_tools.ALL]


def coder(**more):
    options = {
        "tools": TOOLS,
        "max_steps": 12,
        "name": "coder",
        "description": "Looks after a project.",
        **more,
    }
    return ToolCallingAgent(
        model=OpenAIModel(model_id=MODEL, api_base=BASE_URL, api_key=KEY), **options
    )


def one(play, agent=None):
    print((agent or coder()).run(task(play)))


def two_runs():
    one("first")
    one("second")


def two_runs_same_time():
    threads = [threading.Thread(target=one, args=(play,)) for play in ("first", "second")]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()


def subagent():
    helper = coder(
        name="ask_helper",
        description="Finds things.",
        instructions=role("sub_helper", "You find things."),
    )
    print(
        coder(
            managed_agents=[helper],
            instructions=role("sub_main", "You look after a small project."),
        ).run("Please correct the price.")
    )


def mcp():
    from mcp import StdioServerParameters
    from smolagents import MCPClient

    with MCPClient(
        StdioServerParameters(command=MCP_COMMAND, args=MCP_ARGUMENTS, env=MCP_ENV),
        structured_output=False,
    ) as shop:
        one("mcp", coder(tools=[*TOOLS, *shop]))


def step_limit():
    one("single", coder(max_steps=3))


def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            one(play)


SPECIAL = {f.__name__: f for f in (two_runs, two_runs_same_time, subagent, mcp, step_limit, job)}

try:
    if SCENARIO in SPECIAL:
        SPECIAL[SCENARIO]()
    else:
        one(SCENARIO.removesuffix("_default"))
finally:
    flush()
