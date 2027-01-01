"""Agno, traced by OpenInference as its documentation shows it."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from common import *  # noqa: F403
from openinference.instrumentation.agno import AgnoInstrumentor

AgnoInstrumentor().instrument(tracer_provider=tracer_provider("agno-demo"))

import async_tools
from agno.agent import Agent
from agno.models.openai.like import OpenAILike

TOOLS = list(async_tools.ALL)


def coder(**more):
    options = {
        "name": "coder",
        "instructions": "You look after a small project.",
        "tools": TOOLS,
        "telemetry": False,
        **more,
    }
    return Agent(model=OpenAILike(id=MODEL, base_url=BASE_URL, api_key=KEY), **options)


async def one(play, agent=None):
    print((await (agent or coder()).arun(task(play))).content)


async def two_runs():
    await one("first")
    await one("second")


async def two_runs_same_time():
    await asyncio.gather(one("first"), one("second"))


async def subagent():
    helper = coder(name="helper", instructions=role("sub_helper", "You find things."))

    async def ask_helper(question: str) -> str:
        """Ask the helper to find something."""
        return (await helper.arun(question)).content

    main = coder(
        tools=[*TOOLS, ask_helper], instructions=role("sub_main", "You look after a small project.")
    )
    print((await main.arun("Please correct the price.")).content)


async def team():
    from agno.team import Team

    helper = coder(
        name="helper", role="Finds things.", instructions=role("sub_helper", "You find things.")
    )
    leader = Team(
        name="coder",
        model=OpenAILike(id=MODEL, base_url=BASE_URL, api_key=KEY),
        members=[helper],
        tools=TOOLS,
        instructions=role("sub_main", "You look after a small project."),
        telemetry=False,
    )
    print((await leader.arun("Please correct the price.")).content)


async def graph():
    from agno.workflow import Step, Workflow

    researcher = coder(name="researcher", instructions=role("team_researcher", "You find things."))
    writer = coder(name="writer", instructions=role("team_writer", "You write things."))
    workflow = Workflow(
        name="team",
        steps=[Step(name="find", agent=researcher), Step(name="write", agent=writer)],
        telemetry=False,
    )
    print((await workflow.arun(input="Please renew the report.")).content)


async def mcp():
    from agno.tools.mcp import MCPTools
    from mcp import StdioServerParameters

    async with MCPTools(
        server_params=StdioServerParameters(command=MCP_COMMAND, args=MCP_ARGUMENTS, env=MCP_ENV)
    ) as shop:
        await one("mcp", coder(tools=[*TOOLS, shop]))


async def step_limit():
    await one("single", coder(tool_call_limit=3))


async def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            await one(play)


SPECIAL = {
    f.__name__: f
    for f in (two_runs, two_runs_same_time, subagent, team, graph, mcp, step_limit, job)
}


async def main():
    if SCENARIO in SPECIAL:
        await SPECIAL[SCENARIO]()
    else:
        await one(SCENARIO.removesuffix("_default"))


try:
    asyncio.run(main())
finally:
    flush()
