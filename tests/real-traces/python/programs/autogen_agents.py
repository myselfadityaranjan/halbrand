"""AutoGen (AgentChat) with its own spans."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from common import *  # noqa: F403

tracer_provider("autogen-demo")

import async_tools
from autogen_agentchat.agents import AssistantAgent
from autogen_agentchat.conditions import MaxMessageTermination, TextMentionTermination
from autogen_agentchat.teams import RoundRobinGroupChat, Swarm
from autogen_ext.models.openai import OpenAIChatCompletionClient

TOOLS = list(async_tools.ALL)
INFO = {
    "vision": False,
    "function_calling": True,
    "json_output": False,
    "family": "unknown",
    "structured_output": False,
}


def coder(**more):
    client = OpenAIChatCompletionClient(
        model=MODEL, base_url=BASE_URL, api_key=KEY, model_info=INFO
    )
    options = {
        "name": "coder",
        "system_message": "You look after a small project.",
        "tools": TOOLS,
        "max_tool_iterations": 20,
        **more,
    }
    return AssistantAgent(model_client=client, **options)


async def one(play, agent=None):
    print((await (agent or coder()).run(task=task(play))).messages[-1].content)


async def two_runs():
    await one("first")
    await one("second")


async def two_runs_same_time():
    await asyncio.gather(one("first"), one("second"))


async def subagent():
    from autogen_agentchat.tools import AgentTool

    helper = coder(
        name="ask_helper",
        description="Finds things.",
        system_message=role("sub_helper", "You find things."),
    )
    main = coder(
        tools=[*TOOLS, AgentTool(agent=helper)],
        system_message=role("sub_main", "You look after a small project."),
    )
    print((await main.run(task="Please correct the price.")).messages[-1].content)


async def crew():
    researcher = coder(
        name="researcher", system_message=role("team_researcher", "You find things.")
    )
    writer = coder(name="writer", system_message=role("team_writer", "You write things."))
    team = RoundRobinGroupChat(
        [researcher, writer], termination_condition=MaxMessageTermination(3), max_turns=2
    )
    print((await team.run(task="Please renew the report.")).stop_reason)


async def handoff():
    first = coder(
        name="triage",
        system_message=role("hand_first", "You find out who can help."),
        handoffs=["fixer"],
    )
    fixer = coder(name="fixer", system_message=role("hand_second", "You repair things."))
    team = Swarm([first, fixer], termination_condition=TextMentionTermination("All done."))
    print((await team.run(task="Please do what is left to do.")).stop_reason)


async def mcp():
    from autogen_ext.tools.mcp import StdioServerParams, mcp_server_tools

    shop = await mcp_server_tools(
        StdioServerParams(command=MCP_COMMAND, args=MCP_ARGUMENTS, env=MCP_ENV)
    )
    await one("mcp", coder(tools=[*TOOLS, *shop]))


async def step_limit():
    await one("single", coder(max_tool_iterations=3))


async def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            await one(play)


SPECIAL = {
    f.__name__: f
    for f in (two_runs, two_runs_same_time, subagent, crew, handoff, mcp, step_limit, job)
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
