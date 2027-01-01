"""Google ADK with its own spans. The model is the scripted service, through LiteLLM."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from common import *  # noqa: F403

tracer_provider("adk-demo")

import async_tools
from google.adk.agents import LlmAgent, SequentialAgent
from google.adk.models.lite_llm import LiteLlm
from google.adk.runners import InMemoryRunner
from google.genai import types

TOOLS = list(async_tools.ALL)


def tell_the_model(tool, args, tool_context, error):
    return {"error": str(error)}


def coder(**more):
    model = LiteLlm(model="openai/" + MODEL, api_base=BASE_URL, api_key=KEY)
    options = {
        "name": "coder",
        "instruction": "You look after a small project.",
        "tools": TOOLS,
        "on_tool_error_callback": tell_the_model,
        **more,
    }
    return LlmAgent(model=model, **options)


async def ask(agent, question, **more):
    runner = InMemoryRunner(agent=agent, app_name="demo")
    session = await runner.session_service.create_session(app_name="demo", user_id="someone")
    message = types.Content(role="user", parts=[types.Part(text=question)])
    async for event in runner.run_async(
        user_id="someone", session_id=session.id, new_message=message, **more
    ):
        if event.is_final_response() and event.content:
            print(event.author, event.content.parts[0].text)


async def one(play, agent=None):
    await ask(agent or coder(), task(play))


async def two_runs():
    await one("first")
    await one("second")


async def two_runs_same_time():
    await asyncio.gather(one("first"), one("second"))


async def subagent():
    from google.adk.tools.agent_tool import AgentTool

    helper = coder(
        name="ask_helper",
        description="Finds things.",
        instruction=role("sub_helper", "You find things."),
    )
    await ask(
        coder(
            tools=[*TOOLS, AgentTool(agent=helper)],
            instruction=role("sub_main", "You look after a small project."),
        ),
        "Please correct the price.",
    )


async def handoff():
    fixer = coder(
        name="fixer",
        description="Repairs things.",
        instruction=role("hand_second", "You repair things."),
    )
    await ask(
        coder(
            name="triage",
            instruction=role("hand_first", "You find out who can help."),
            sub_agents=[fixer],
        ),
        "Please do what is left to do.",
    )


async def crew():
    researcher = coder(name="researcher", instruction=role("team_researcher", "You find things."))
    writer = coder(name="writer", instruction=role("team_writer", "You write things."))
    await ask(
        SequentialAgent(name="team", sub_agents=[researcher, writer]), "Please renew the report."
    )


async def mcp():
    from google.adk.tools.mcp_tool import McpToolset, StdioConnectionParams
    from mcp import StdioServerParameters

    shop = McpToolset(
        connection_params=StdioConnectionParams(
            server_params=StdioServerParameters(
                command=MCP_COMMAND, args=MCP_ARGUMENTS, env=MCP_ENV
            ),
            timeout=20,
        )
    )
    await one("mcp", coder(tools=[*TOOLS, shop]))
    await shop.close()


async def step_limit():
    from google.adk.agents.run_config import RunConfig

    await ask(coder(), task("single"), run_config=RunConfig(max_llm_calls=3))


async def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            await one(play)


SPECIAL = {
    f.__name__: f
    for f in (two_runs, two_runs_same_time, subagent, handoff, crew, mcp, step_limit, job)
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
