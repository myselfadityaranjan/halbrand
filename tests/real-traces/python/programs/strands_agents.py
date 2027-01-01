"""Strands Agents with its own spans."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import async_tools
from common import *  # noqa: F403
from strands import Agent, tool
from strands.models.openai import OpenAIModel
from strands.telemetry import StrandsTelemetry

StrandsTelemetry().setup_otlp_exporter()

TOOLS = [tool(f) for f in async_tools.ALL]


def coder(**more):
    model = OpenAIModel(client_args={"api_key": KEY, "base_url": BASE_URL}, model_id=MODEL)
    options = {
        "name": "coder",
        "system_prompt": "You look after a small project.",
        "tools": TOOLS,
        "callback_handler": None,
        **more,
    }
    return Agent(model=model, **options)


def one(play, agent=None):
    print((agent or coder())(task(play)))


def two_runs():
    one("first")
    one("second")


def two_runs_same_time():
    async def both():
        await asyncio.gather(*(coder().invoke_async(task(p)) for p in ("first", "second")))

    asyncio.run(both())


def subagent():
    helper = coder(name="helper", system_prompt=role("sub_helper", "You find things."))

    @tool
    async def ask_helper(question: str) -> str:
        """Ask the helper to find something."""
        return str(await helper.invoke_async(question))

    main = coder(
        tools=[*TOOLS, ask_helper],
        system_prompt=role("sub_main", "You look after a small project."),
    )
    print(main("Please correct the price."))


def graph():
    from strands.multiagent import GraphBuilder

    builder = GraphBuilder()
    builder.add_node(
        coder(name="researcher", system_prompt=role("team_researcher", "You find things.")),
        "researcher",
    )
    builder.add_node(
        coder(name="writer", system_prompt=role("team_writer", "You write things.")), "writer"
    )
    builder.add_edge("researcher", "writer")
    builder.set_entry_point("researcher")
    print(builder.build()("Please renew the report.").status)


def handoff():
    from strands.multiagent import Swarm

    first = coder(name="triage", system_prompt=role("hand_first", "You find out who can help."))
    fixer = coder(name="fixer", system_prompt=role("hand_second", "You repair things."))
    print(Swarm([first, fixer], entry_point=first)("Please do what is left to do.").status)


def mcp():
    from mcp import StdioServerParameters, stdio_client
    from strands.tools.mcp import MCPClient

    client = MCPClient(
        lambda: stdio_client(
            StdioServerParameters(command=MCP_COMMAND, args=MCP_ARGUMENTS, env=MCP_ENV)
        )
    )
    with client:
        one("mcp", coder(tools=[*TOOLS, *client.list_tools_sync()]))


def step_limit():
    print(coder()(task("single"), limits={"turns": 3}).stop_reason)


def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            one(play)


SPECIAL = {
    f.__name__: f
    for f in (two_runs, two_runs_same_time, subagent, graph, handoff, mcp, step_limit, job)
}

try:
    if SCENARIO in SPECIAL:
        SPECIAL[SCENARIO]()
    else:
        one(SCENARIO.removesuffix("_default"))
finally:
    flush()
