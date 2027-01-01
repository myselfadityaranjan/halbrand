"""One conversation, or several, with the OpenHands SDK. Started by run_lib.py: python openhands_runs.py <scenario> <folder>"""

import os
import sys
import threading

from openhands.sdk import LLM, Agent, Conversation, Tool
from openhands.sdk.subagent import register_agent
from openhands.tools.file_editor import FileEditorTool
from openhands.tools.glob import GlobTool
from openhands.tools.grep import GrepTool
from openhands.tools.task import TaskToolSet
from openhands.tools.terminal import TerminalTool

NAME, FOLDER = sys.argv[1], sys.argv[2]
REPO = os.getcwd()


def llm(usage="agent"):
    return LLM(
        model="openai/scripted-model",
        base_url=os.environ["LLM_BASE_URL"],
        api_key="dummy",
        usage_id=usage,
        num_retries=1,
        retry_min_wait=1,
        retry_max_wait=2,
    )


def tools(*more):
    return [Tool(name=t.name) for t in (TerminalTool, FileEditorTool, GrepTool, GlobTool, *more)]


def talk(task, agent=None, **more):
    conversation = Conversation(
        agent=agent or Agent(llm=llm(), tools=tools()),
        workspace=REPO,
        persistence_dir=f"{FOLDER}/conversations",
        visualizer=None,
        **more,
    )
    conversation.send_message(f"The function discount in calc.py is wrong. Repair it. {task}")
    try:
        conversation.run()
    finally:
        conversation.close()


def look_up(llm):
    return Agent(llm=llm, tools=tools())


if NAME in ("single", "no_call", "model_error", "killed", "text_end", "confused"):
    talk("TASK-MAIN")
elif NAME == "parallel":
    talk("TASK-MAIN", Agent(llm=llm(), tools=tools(), tool_concurrency_limit=4))
elif NAME == "parallel_default":
    talk("TASK-MAIN")
elif NAME == "limit":
    talk("TASK-MAIN", max_iteration_per_run=3)
elif NAME == "two_runs":
    talk("TASK-A")
    talk("TASK-B")
elif NAME == "two_runs_same_time":
    threads = [threading.Thread(target=talk, args=(t,)) for t in ("TASK-A", "TASK-B")]
    [t.start() for t in threads]
    [t.join() for t in threads]
elif NAME == "two_turns":
    conversation = Conversation(
        agent=Agent(llm=llm(), tools=tools()),
        workspace=REPO,
        persistence_dir=f"{FOLDER}/conversations",
        visualizer=None,
    )
    for task in ("What is wrong in calc.py? TASK-A", "Repair it. TASK-B"):
        conversation.send_message(task)
        conversation.run()
    conversation.close()
elif NAME == "subagent":
    register_agent(name="rules", factory_func=look_up, description="Knows the rules of the shop")
    talk("TASK-MAIN", Agent(llm=llm(), tools=tools(TaskToolSet)))
elif NAME == "mcp":
    from openhands.sdk.mcp import MCPServer

    shop = MCPServer(
        command=sys.executable, args=[os.environ["SHOP"]], env={"TOOL_LOG": os.environ["TOOL_LOG"]}
    )
    talk("TASK-MAIN", Agent(llm=llm(), tools=tools(), mcp_config={"shop": shop}))
elif NAME == "job":
    from lmnr import Laminar
    from openhands.sdk.observability import maybe_init_laminar

    maybe_init_laminar()
    with Laminar.start_as_current_span("evaluate"):
        for task in ("TASK-A", "TASK-B", "TASK-C"):
            talk(task)
else:
    sys.exit(f"unknown scenario {NAME}")

try:
    from lmnr import Laminar

    Laminar.flush()
except Exception as problem:
    print("no flush:", problem)
print("finished")
