"""LlamaIndex, traced by OpenInference or by its own package for OpenTelemetry."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from common import *  # noqa: F403

if INSTRUMENTATION == "openinference":
    from openinference.instrumentation.llama_index import LlamaIndexInstrumentor

    LlamaIndexInstrumentor().instrument(tracer_provider=tracer_provider("llama-demo"))
elif INSTRUMENTATION == "openllmetry":
    from traceloop.sdk import Traceloop

    Traceloop.init(
        app_name="llama-demo",
        api_endpoint=os.environ["OTEL_EXPORTER_OTLP_ENDPOINT"],
        telemetry_enabled=False,
    )
else:
    from llama_index.observability.otel import LlamaIndexOpenTelemetry
    from opentelemetry.exporter.otlp.proto.http.trace_exporter import OTLPSpanExporter

    LlamaIndexOpenTelemetry(
        span_exporter=OTLPSpanExporter(), service_name_or_resource="llama-demo"
    ).start_registering()

import async_tools
from llama_index.core.agent.workflow import AgentWorkflow, FunctionAgent
from llama_index.llms.openai_like import OpenAILike

TOOLS = list(async_tools.ALL)


def coder(**more):
    llm = OpenAILike(
        model=MODEL,
        api_base=BASE_URL,
        api_key=KEY,
        is_chat_model=True,
        is_function_calling_model=True,
    )
    options = {
        "name": "coder",
        "description": "Looks after a project.",
        "system_prompt": "You look after a small project.",
        "tools": TOOLS,
        **more,
    }
    return FunctionAgent(llm=llm, **options)


async def one(play, agent=None):
    print(await (agent or coder()).run(task(play)))


async def two_runs():
    await one("first")
    await one("second")


async def two_runs_same_time():
    await asyncio.gather(one("first"), one("second"))


async def subagent():
    helper = coder(name="helper", system_prompt=role("sub_helper", "You find things."))

    async def ask_helper(question: str) -> str:
        """Ask the helper to find something."""
        return str(await helper.run(question))

    print(
        await coder(
            tools=[*TOOLS, ask_helper],
            system_prompt=role("sub_main", "You look after a small project."),
        ).run("Please correct the price.")
    )


async def handoff():
    first = coder(
        name="triage",
        system_prompt=role("hand_first", "You find out who can help."),
        can_handoff_to=["fixer"],
    )
    fixer = coder(
        name="fixer",
        description="Repairs things.",
        system_prompt=role("hand_second", "You repair things."),
        can_handoff_to=["triage"],
    )
    print(
        await AgentWorkflow(agents=[first, fixer], root_agent="triage").run(
            user_msg="Please do what is left to do."
        )
    )


async def mcp():
    from llama_index.tools.mcp import BasicMCPClient, McpToolSpec

    shop = await McpToolSpec(
        client=BasicMCPClient(MCP_COMMAND, args=MCP_ARGUMENTS, env=MCP_ENV)
    ).to_tool_list_async()
    await one("mcp", coder(tools=[*TOOLS, *shop]))


async def step_limit():
    print(await coder().run(task("single"), max_iterations=3))


async def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            await one(play)


SPECIAL = {
    f.__name__: f for f in (two_runs, two_runs_same_time, subagent, handoff, mcp, step_limit, job)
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
