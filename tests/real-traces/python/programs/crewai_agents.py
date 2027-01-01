"""CrewAI, traced by OpenInference, OpenLLMetry or by itself."""

import asyncio
import contextlib
import os
import sys
import uuid

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from common import *  # noqa: F403

if INSTRUMENTATION == "openinference":
    from openinference.instrumentation.crewai import CrewAIInstrumentor

    provider = tracer_provider("crew-demo")
    CrewAIInstrumentor().instrument(skip_dep_check=True, tracer_provider=provider)
    if os.environ.get("TRACE_MODEL") == "1":
        from openinference.instrumentation.openai import OpenAIInstrumentor

        OpenAIInstrumentor().instrument(tracer_provider=provider)
elif INSTRUMENTATION == "openllmetry":
    from traceloop.sdk import Traceloop

    Traceloop.init(
        app_name="crew-demo",
        api_endpoint=os.environ["OTEL_EXPORTER_OTLP_ENDPOINT"],
        telemetry_enabled=False,
    )
else:
    tracer_provider("crew-demo")

import tools as plain_tools
from crewai import LLM, Agent, Crew, Process, Task
from crewai.tools import tool


def traced():
    """CrewAI's own spans of a run. They go to its platform by default, which needs an account.
    A program can give its own exporter instead, and that is what happens here."""
    if INSTRUMENTATION != "own":
        return contextlib.nullcontext()
    from crewai.telemetry.tracing import telemetry_session
    from opentelemetry.exporter.otlp.proto.http.trace_exporter import OTLPSpanExporter

    return telemetry_session(str(uuid.uuid4()), "demo", exporters=[OTLPSpanExporter()])


def kickoff(crew):
    with traced():
        print(crew.kickoff().raw)


async def kickoff_async(crew):
    with traced():
        print((await crew.kickoff_async()).raw)


llm = LLM(model="openai/" + MODEL, base_url=BASE_URL, api_key=KEY)
TOOLS = [tool(f.__name__)(f) for f in plain_tools.ALL]


def worker(name, backstory="You look after a small project.", **more):
    options = {"tools": TOOLS, "allow_delegation": False, "verbose": False, **more}
    return Agent(role=name, goal="Keep the project tidy.", backstory=backstory, llm=llm, **options)


def work(agent, text):
    return Task(description=text, expected_output="A short report.", agent=agent)


def crew_for(play, agent=None):
    agent = agent or worker("coder")
    return Crew(
        agents=[agent], tasks=[work(agent, task(play))], process=Process.sequential, verbose=False
    )


def one(play, agent=None):
    kickoff(crew_for(play, agent))


def two_runs():
    one("first")
    one("second")


def two_runs_same_time():
    async def both():
        await asyncio.gather(*(kickoff_async(crew_for(p)) for p in ("first", "second")))

    asyncio.run(both())


def subagent():
    helper = worker("helper", role("sub_helper", "You find things."))
    main = worker(
        "coder", role("sub_main", "You look after a small project."), allow_delegation=True
    )
    crew = Crew(
        agents=[main, helper],
        tasks=[work(main, "Please correct the price.")],
        process=Process.sequential,
    )
    kickoff(crew)


def crew():
    researcher = worker("researcher", role("team_researcher", "You find things."))
    writer = worker("writer", role("team_writer", "You write things."))
    team = Crew(
        agents=[researcher, writer],
        process=Process.sequential,
        tasks=[work(researcher, "Find the report."), work(writer, "Renew the report.")],
    )
    kickoff(team)


def mcp():
    from crewai_tools import MCPServerAdapter
    from mcp import StdioServerParameters

    with MCPServerAdapter(
        StdioServerParameters(command=MCP_COMMAND, args=MCP_ARGUMENTS, env=MCP_ENV)
    ) as shop:
        one("mcp", worker("coder", tools=[*TOOLS, *shop]))


def step_limit():
    one("single", worker("coder", max_iter=3))


def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            one(play)


SPECIAL = {
    f.__name__: f for f in (two_runs, two_runs_same_time, subagent, crew, mcp, step_limit, job)
}

try:
    if SCENARIO in SPECIAL:
        SPECIAL[SCENARIO]()
    else:
        one(SCENARIO.removesuffix("_default"))
finally:
    flush()
