"""OpenAI Agents SDK, traced by OpenInference, OpenLLMetry or the official instrumentation."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import async_tools
from agents import Agent, Runner, function_tool, set_trace_processors
from common import *  # noqa: F403

# The SDK sends its own traces to OpenAI. Take that out before anything else starts.
set_trace_processors([])

if INSTRUMENTATION == "openinference":
    from openinference.instrumentation.openai_agents import OpenAIAgentsInstrumentor

    OpenAIAgentsInstrumentor().instrument(tracer_provider=tracer_provider("agents-demo"))
elif INSTRUMENTATION == "openllmetry":
    from traceloop.sdk import Traceloop

    Traceloop.init(
        app_name="agents-demo",
        api_endpoint=os.environ["OTEL_EXPORTER_OTLP_ENDPOINT"],
        telemetry_enabled=False,
    )
else:
    from opentelemetry.instrumentation.genai.openai_agents import OpenAIAgentsInstrumentor

    OpenAIAgentsInstrumentor().instrument(tracer_provider=tracer_provider("agents-demo"))

TOOLS = [function_tool(tool) for tool in async_tools.ALL]


def coder(**more):
    options = {
        "name": "coder",
        "instructions": "You look after a small project.",
        "tools": TOOLS,
        **more,
    }
    return Agent(model=MODEL, **options)


async def one(play, agent=None):
    result = await Runner.run(agent or coder(), task(play), max_turns=20)
    print(result.final_output)


async def two_runs():
    await one("first")
    await one("second")


async def two_runs_same_time():
    await asyncio.gather(one("first"), one("second"))


async def single_stream():
    result = Runner.run_streamed(coder(), task("single"), max_turns=20)
    async for _ in result.stream_events():
        pass


async def subagent():
    helper = Agent(
        name="helper", instructions=role("sub_helper", "You find things."), model=MODEL, tools=TOOLS
    )
    main = coder(
        instructions=role("sub_main", "You look after a small project."),
        tools=[*TOOLS, helper.as_tool("ask_helper", "Ask the helper to find something.")],
    )
    print((await Runner.run(main, "Please correct the price.")).final_output)


async def handoff():
    fixer = Agent(
        name="fixer",
        instructions=role("hand_second", "You repair things."),
        model=MODEL,
        tools=TOOLS,
    )
    first = coder(
        name="triage",
        instructions=role("hand_first", "You find out who can help."),
        handoffs=[fixer],
    )
    print((await Runner.run(first, "Please do what is left to do.")).final_output)


async def mcp():
    from agents.mcp import MCPServerStdio

    params = {"command": MCP_COMMAND, "args": MCP_ARGUMENTS, "env": MCP_ENV}
    async with MCPServerStdio(params=params, name="shop") as shop:
        await one("mcp", coder(mcp_servers=[shop]))


async def step_limit():
    await Runner.run(coder(), task("single"), max_turns=3)


async def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            await one(play)


SPECIAL = {
    f.__name__: f
    for f in (two_runs, two_runs_same_time, single_stream, subagent, handoff, mcp, step_limit, job)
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
