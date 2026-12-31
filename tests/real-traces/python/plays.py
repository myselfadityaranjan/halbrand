"""What the scripted model asks for. This file is the known answer.

A play is a list of turns, and a turn is the list of calls that the model asks for
in one answer. After the last turn the model answers with a text. A play may end in
ERROR (the service fails from then on) or HANG (the service never answers).

Every call has arguments that no other play uses, so a line in the log of the tools
belongs to exactly one play.
"""

ERROR_429 = "error 429"
ERROR_500 = "error 500"
HANG = "hang"


def call(tool, **arguments):
    return {"tool": tool, "arguments": arguments}


def helper(text):
    """Starts a helper. The server fits the text to the arguments that the tool wants."""
    return {"tool": "ask_helper", "text": text}


def handoff(target):
    """Hands over. The server looks for the tool that the program offers for it."""
    return {"tool": "handoff", "handoff_to": target}


PLAYS = {
    "single": [
        [call("read_file", path="src/app.py")],
        [call("search_text", query="def total", path="src")],
        [call("edit_file", path="src/app.py", old="a - b", new="a + b")],
        [call("run_command", command="make test", timeout=30)],  # this one fails
        [call("run_command", command="make test VERBOSE=1", timeout=60)],
        [call("read_file", path="README.md")],
    ],
    "parallel": [
        [
            call("read_file", path="par/one.py"),
            call("search_text", query="import json", path="par"),
            call("read_file", path="par/two.py"),
        ],
        [call("edit_file", path="par/one.py", old="1", new="2")],
        [call("run_command", command="make par", timeout=30)],
    ],
    "no_call": [],
    "first": [
        [call("read_file", path="first/app.py")],
        [call("edit_file", path="first/app.py", old="x", new="y")],
        [call("run_command", command="make first", timeout=30)],
    ],
    "second": [
        [call("search_text", query="class Cart", path="second")],
        [call("read_file", path="second/cart.py")],
        [call("run_command", command="make second", timeout=30)],
        [call("read_file", path="second/notes.md")],
    ],
    "sub_main": [
        [call("read_file", path="main/app.py")],
        [helper("Find where the price is computed.")],
        [call("edit_file", path="main/price.py", old="0.1", new="0.2")],
    ],
    "sub_helper": [
        [call("search_text", query="def price", path="main")],
        [call("read_file", path="main/price.py")],
    ],
    "hand_first": [
        [call("search_text", query="TODO", path="hand")],
        [handoff("fixer")],
    ],
    "hand_second": [
        [call("read_file", path="hand/todo.py")],
        [call("edit_file", path="hand/todo.py", old="TODO", new="DONE")],
        [call("run_command", command="make hand", timeout=30)],
    ],
    "team_researcher": [
        [call("search_text", query="def report", path="team")],
        [call("read_file", path="team/report.py")],
    ],
    "team_writer": [
        [call("edit_file", path="team/report.py", old="old", new="new")],
        [call("run_command", command="make team", timeout=30)],
    ],
    "mcp": [
        [call("read_file", path="shop/list.txt")],
        [call("lookup_price", item="apple", currency="EUR")],
        [call("add_note", title="prices", text="apple 2 EUR")],
        [call("run_command", command="make shop", timeout=30)],
    ],
    "model_error": [
        [call("read_file", path="err/app.py")],
        [call("search_text", query="def broken", path="err")],
        ERROR_429,
    ],
    "model_error_500": [ERROR_500],
    "killed": [
        [call("read_file", path="kill/app.py")],
        [call("search_text", query="def slow", path="kill")],
        [call("edit_file", path="kill/app.py", old="slow", new="fast")],
        HANG,
    ],
    "job_1": [
        [call("read_file", path="job1/a.py")],
        [call("run_command", command="make job1", timeout=30)],
    ],
    "job_2": [
        [call("search_text", query="def b", path="job2")],
        [call("edit_file", path="job2/b.py", old="b", new="c")],
        [call("run_command", command="make job2", timeout=30)],
    ],
    "job_3": [[call("read_file", path="job3/c.py")]],
    # The model forgets an argument, so the tool cannot run. Then it asks again.
    "bad_arguments": [
        [call("read_file", file_name="bad/app.py")],
        [call("read_file", path="bad/app.py")],
        [call("run_command", command="make bad", timeout=30)],
    ],
}

# Which plays belong to which run of a scenario: the plays of the agent itself (several
# if agents work as a team or hand over), then the plays of its helpers.
RUNS = {
    "single": [(["single"], [])],
    "single_default": [(["single"], [])],
    "single_graph": [(["single"], [])],
    "single_stream": [(["single"], [])],
    "parallel": [(["parallel"], [])],
    "no_call": [(["no_call"], [])],
    "two_runs": [(["first"], []), (["second"], [])],
    "two_runs_same_time": [(["first"], []), (["second"], [])],
    "subagent": [(["sub_main"], ["sub_helper"])],
    "team": [(["sub_main"], ["sub_helper"])],  # a leader that gives work to a member
    "handoff": [(["hand_first", "hand_second"], [])],
    "crew": [(["team_researcher", "team_writer"], [])],
    "graph": [(["team_researcher", "team_writer"], [])],
    "mcp": [(["mcp"], [])],
    "model_error": [(["model_error"], [])],
    "model_error_500": [(["model_error_500"], [])],
    "killed": [(["killed"], [])],
    "job": [(["job_1"], []), (["job_2"], []), (["job_3"], [])],
    "bad_arguments": [(["bad_arguments"], [])],
    "structured": [(["first"], [])],
    "step_limit": [(["single"], [])],  # the program stops the agent after three steps
}


def task(play):
    """The question for the agent. The mark in it tells the server which play to give."""
    return f"Please look after the small project. [play:{play}]"


def role(play, text):
    """The instructions of an agent that always plays the same play."""
    return f"{text} [play:{play}]"
