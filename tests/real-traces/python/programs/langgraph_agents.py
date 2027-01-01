"""LangChain and LangGraph, traced by OpenInference, OpenLLMetry or LangSmith in its OpenTelemetry mode."""

import asyncio
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from common import *  # noqa: F403

if INSTRUMENTATION == "openinference":
    from openinference.instrumentation.langchain import LangChainInstrumentor

    LangChainInstrumentor().instrument(tracer_provider=tracer_provider("langgraph-demo"))
elif INSTRUMENTATION == "openllmetry":
    from traceloop.sdk import Traceloop

    Traceloop.init(
        app_name="langgraph-demo",
        api_endpoint=os.environ["OTEL_EXPORTER_OTLP_ENDPOINT"],
        telemetry_enabled=False,
    )
elif (
    INSTRUMENTATION == "langsmith"
):  # switched on by its environment variables, see programs_table.py
    tracer_provider("langgraph-demo")
else:
    from opentelemetry.instrumentation.genai.langchain import LangChainInstrumentor

    LangChainInstrumentor().instrument(tracer_provider=tracer_provider("langgraph-demo"))

import async_tools
import tools as sync_tools
from langchain.agents import create_agent
from langchain.agents.middleware import wrap_tool_call
from langchain_core.messages import ToolMessage
from langchain_core.tools import tool
from langchain_openai import ChatOpenAI
from langgraph.graph import END, START, MessagesState, StateGraph

model = ChatOpenAI(model=MODEL, base_url=BASE_URL, api_key=KEY)
TOOLS = [tool(f) for f in sync_tools.ALL]


@wrap_tool_call
def tell_the_model(request, handler):
    """An error of a tool goes back to the model, as the documentation of LangChain shows it."""
    try:
        return handler(request)
    except Exception as error:
        return ToolMessage(
            content=f"Error: {error}", tool_call_id=request.tool_call["id"], status="error"
        )


def coder(**more):
    options = {
        "tools": TOOLS,
        "system_prompt": "You look after a small project.",
        "middleware": [tell_the_model],
        "name": "coder",
        **more,
    }
    return create_agent(model, **options)


def ask(question):
    return {"messages": [{"role": "user", "content": question}]}


def one(play, agent=None):
    print((agent or coder()).invoke(ask(task(play)))["messages"][-1].content)


def two_runs():
    one("first")
    one("second")


def two_runs_same_time():
    async def both():
        agent = coder(tools=[tool(f) for f in async_tools.ALL], middleware=[])
        await asyncio.gather(*(agent.ainvoke(ask(task(p))) for p in ("first", "second")))

    asyncio.run(both())


def single_stream():
    for _ in coder().stream(ask(task("single")), stream_mode="messages"):
        pass


def single_graph():
    """The graph from the first page of LangGraph's documentation: a node for the model, one for the tools."""
    from langgraph.prebuilt import ToolNode, tools_condition

    bound = model.bind_tools(TOOLS)
    builder = StateGraph(MessagesState)
    builder.add_node("call_model", lambda state: {"messages": [bound.invoke(state["messages"])]})
    builder.add_node("tools", ToolNode(TOOLS, handle_tool_errors=True))
    builder.add_edge(START, "call_model")
    builder.add_conditional_edges("call_model", tools_condition)
    builder.add_edge("tools", "call_model")
    one("single", builder.compile())


def subagent():
    helper = coder(name="helper", system_prompt=role("sub_helper", "You find things."))

    @tool
    def ask_helper(question: str) -> str:
        """Ask the helper to find something."""
        return helper.invoke(ask(question))["messages"][-1].content

    main = coder(
        tools=[*TOOLS, ask_helper],
        system_prompt=role("sub_main", "You look after a small project."),
    )
    print(main.invoke(ask("Please correct the price."))["messages"][-1].content)


def graph():
    researcher = coder(name="researcher", system_prompt=role("team_researcher", "You find things."))
    writer = coder(name="writer", system_prompt=role("team_writer", "You write things."))
    builder = StateGraph(MessagesState)
    builder.add_node("researcher", researcher)
    builder.add_node("writer", writer)
    builder.add_edge(START, "researcher")
    builder.add_edge("researcher", "writer")
    builder.add_edge("writer", END)
    print(builder.compile().invoke(ask("Please renew the report."))["messages"][-1].content)


def handoff():
    from langgraph_swarm import create_handoff_tool, create_swarm

    fixer = coder(name="fixer", system_prompt=role("hand_second", "You repair things."))
    first = coder(
        name="triage",
        system_prompt=role("hand_first", "You find out who can help."),
        tools=[*TOOLS, create_handoff_tool(agent_name="fixer")],
    )
    swarm = create_swarm([first, fixer], default_active_agent="triage").compile()
    print(swarm.invoke(ask("Please do what is left to do."))["messages"][-1].content)


def mcp():
    from langchain_mcp_adapters.client import MultiServerMCPClient

    async def go():
        client = MultiServerMCPClient(
            {
                "shop": {
                    "transport": "stdio",
                    "command": MCP_COMMAND,
                    "args": MCP_ARGUMENTS,
                    "env": MCP_ENV,
                }
            }
        )
        shop = await client.get_tools()
        agent = coder(tools=[*(tool(f) for f in async_tools.ALL), *shop], middleware=[])
        print((await agent.ainvoke(ask(task("mcp"))))["messages"][-1].content)

    asyncio.run(go())


def step_limit():
    coder().invoke(ask(task("single")), {"recursion_limit": 6})


def job():
    with evaluation_span():
        for play in ("job_1", "job_2", "job_3"):
            one(play)


SPECIAL = {
    f.__name__: f
    for f in (
        two_runs,
        two_runs_same_time,
        single_stream,
        single_graph,
        subagent,
        graph,
        handoff,
        mcp,
        step_limit,
        job,
    )
}

try:
    if SCENARIO in SPECIAL:
        SPECIAL[SCENARIO]()
    else:
        one(SCENARIO.removesuffix("_default"))
finally:
    if INSTRUMENTATION == "langsmith":
        from langchain_core.tracers.langchain import wait_for_all_tracers

        wait_for_all_tracers()
    flush()
