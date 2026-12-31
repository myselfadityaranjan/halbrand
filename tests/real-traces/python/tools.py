"""The tools of the agents. Each one writes down that it ran, with its arguments.

They touch no real file and start no real command: the answers are made up.
"""

import asyncio
import json
import os
import threading
import time

_lock = threading.Lock()

SECONDS = {"read_file": 0.05, "search_text": 0.12, "edit_file": 0.04, "run_command": 0.08}


def write_down(event, tool, arguments, **more):
    line = json.dumps(
        {
            "time_ns": time.time_ns(),
            "event": event,
            "tool": tool,
            "arguments": arguments,
            "pid": os.getpid(),
            **more,
        },
        ensure_ascii=False,
    )
    with _lock, open(os.environ["TOOL_LOG"], "a", encoding="utf-8") as out:
        out.write(line + "\n")


def answer(tool, arguments):
    if tool == "run_command" and arguments["command"] == "make test":
        raise RuntimeError("exit code 1: 1 failed, 3 passed")
    return {
        "read_file": "def total(a, b):\n    return a - b\n",
        "search_text": "app.py:1: found once",
        "edit_file": "changed 1 line",
        "run_command": "exit code 0: 4 passed",
    }[tool]


def ran(tool, **arguments):
    write_down("start", tool, arguments)
    time.sleep(SECONDS[tool])
    return _end(tool, arguments)


async def aran(tool, **arguments):
    write_down("start", tool, arguments)
    await asyncio.sleep(SECONDS[tool])
    return _end(tool, arguments)


def _end(tool, arguments):
    try:
        result = answer(tool, arguments)
    except RuntimeError as error:
        write_down("end", tool, arguments, error=str(error))
        raise
    write_down("end", tool, arguments)
    return result


def read_file(path: str) -> str:
    """Read a file of the project.

    Args:
        path: Path of the file.
    """
    return ran("read_file", path=path)


def search_text(query: str, path: str) -> str:
    """Search the files of a folder for a text.

    Args:
        query: Text to look for.
        path: Folder to look in.
    """
    return ran("search_text", query=query, path=path)


def edit_file(path: str, old: str, new: str) -> str:
    """Replace a text in a file.

    Args:
        path: Path of the file.
        old: Text to replace.
        new: Text to put there.
    """
    return ran("edit_file", path=path, old=old, new=new)


def run_command(command: str, timeout: int) -> str:
    """Run a command in a shell.

    Args:
        command: Command to run.
        timeout: Seconds after which it is stopped.
    """
    return ran("run_command", command=command, timeout=timeout)


ALL = [read_file, search_text, edit_file, run_command]
