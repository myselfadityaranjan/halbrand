"""Microsoft Agent Framework with its own spans."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import async_tools
from agent_framework import Agent, tool
from agent_framework.observability import configure_otel_providers
from agent_framework.openai import OpenAIChatClient
from common import *  # noqa: F403

configure_otel_providers()

TOOLS = [tool(f, approval_mode="never_require") for f in async_tools.ALL]


def coder(**more):
    client = OpenAIChatClient(model=MODEL, base_url=BASE_URL, api_key=KEY)
    options = {
        "name": "coder",
        "instructions": "You look after a small project.",
        "tools": TOOLS,
        **more,
    }
    return Agent(client=client, **options)


async def one(play, agent=None):
    print((await (agent or coder()).run(task(play))).text)


async def two_runs():
    await one("first")
    await one("second")


async def two_runs_same_time():
    await asyncio.gather(one("first"), one("second"))


async def subagent():
    helper = coder(name="helper", instructions=role("sub_helper", "You find things."))
    asking = helper.as_tool(name="ask_helper", description="Ask the helper to find something.")
    main = coder(
        tools=[*TOOLS, asking], instructions=role("sub_main", "You look after a small project.")
    )
    print((await main.run("Please correct the price.")).text)


async def graph():
    from agent_framework.orchestrations import SequentialBuilder

    researcher = coder(name="researcher", instructions=role("team_researcher", "You find things."))
    writer = coder(name="writer", instructions=role("team_writer", "You write things."))
    workflow = SequentialBuilder(participants=[researcher, writer]).build()
    print(await workflow.run("Please renew the report."))


async def handoff():
    from agent_framework.orchestrations import HandoffBuilder

    first = coder(
        name="triage",
        instructions=role("hand_first", "You find out who can help."),
        require_per_service_call_history_persistence=True,
    )
    fixer = coder(
        name="fixer",
        description="Repairs things.",
        instructions=role("hand_second", "You repair things."),
        require_per_service_call_history_persistence=True,
    )
    workflow = (
        HandoffBuilder(name="team", participants=[first, fixer]).with_start_agent(first).build()
    )
    print(await workflow.run("Please do what is left to do."))


async def mcp():
    from agent_framework import MCPStdioTool

    async with MCPStdioTool(
        name="shop",
        command=MCP_COMMAND,
        args=MCP_ARGUMENTS,
        env=MCP_ENV,
        approval_mode="never_require",
    ) as shop:
        await one("mcp", coder(tools=[*TOOLS, shop]))


async def step_limit():
    agent = coder()
    agent.client.function_invocation_configuration["max_iterations"] = 3
    await one("single", agent)


async def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            await one(play)


SPECIAL = {
    f.__name__: f
    for f in (two_runs, two_runs_same_time, subagent, graph, handoff, mcp, step_limit, job)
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
