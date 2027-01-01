"""Pydantic AI with its own instrumentation, alone or set up by Logfire without an account."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import async_tools
from common import *  # noqa: F403
from pydantic_ai import Agent, ModelRetry
from pydantic_ai.models.openai import OpenAIChatModel
from pydantic_ai.providers.openai import OpenAIProvider

if INSTRUMENTATION == "logfire":
    import logfire

    logfire.configure(send_to_logfire=False, service_name="pydantic-demo", console=False)
    logfire.instrument_pydantic_ai()
else:
    tracer_provider("pydantic-demo")
    Agent.instrument_all()

model = OpenAIChatModel(MODEL, provider=OpenAIProvider(base_url=BASE_URL, api_key=KEY))


async def run_command(command: str, timeout: int) -> str:
    """Run a command in a shell."""
    try:
        return await async_tools.run_command(command, timeout)
    except RuntimeError as error:  # any other error would end the run
        raise ModelRetry(str(error)) from error


TOOLS = [async_tools.read_file, async_tools.search_text, async_tools.edit_file, run_command]


def coder(**more):
    options = {
        "name": "coder",
        "instructions": "You look after a small project.",
        "tools": TOOLS,
        **more,
    }
    return Agent(model, **options)


async def one(play, agent=None):
    print((await (agent or coder()).run(task(play))).output)


async def two_runs():
    await one("first")
    await one("second")


async def two_runs_same_time():
    await asyncio.gather(one("first"), one("second"))


async def single_stream():
    async with coder().run_stream(task("single")) as result:
        print(await result.get_output())


async def structured():
    """The answer is an object, which Pydantic AI asks for as the call of a tool."""
    from pydantic import BaseModel

    class Report(BaseModel):
        summary: str

    await one("first", coder(output_type=Report))


async def subagent():
    helper = coder(name="helper", instructions=role("sub_helper", "You find things."))

    async def ask_helper(question: str) -> str:
        """Ask the helper to find something."""
        return (await helper.run(question)).output

    main = coder(
        instructions=role("sub_main", "You look after a small project."), tools=[*TOOLS, ask_helper]
    )
    print((await main.run("Please correct the price.")).output)


async def mcp():
    from fastmcp.client import Client
    from fastmcp.client.transports import StdioTransport
    from pydantic_ai.mcp import MCPToolset

    shop = MCPToolset(Client(StdioTransport(MCP_COMMAND, MCP_ARGUMENTS, env=MCP_ENV)))
    await one("mcp", coder(toolsets=[shop]))


async def step_limit():
    from pydantic_ai.usage import UsageLimits

    await coder().run(task("single"), usage_limits=UsageLimits(request_limit=3))


async def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            await one(play)


SPECIAL = {
    f.__name__: f
    for f in (
        two_runs,
        two_runs_same_time,
        single_stream,
        structured,
        subagent,
        mcp,
        step_limit,
        job,
    )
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
