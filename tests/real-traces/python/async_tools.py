"""The same tools as in tools.py, for programs that want coroutines."""

from tools import aran


async def read_file(path: str) -> str:
    """Read a file of the project.

    Args:
        path: Path of the file.
    """
    return await aran("read_file", path=path)


async def search_text(query: str, path: str) -> str:
    """Search the files of a folder for a text.

    Args:
        query: Text to look for.
        path: Folder to look in.
    """
    return await aran("search_text", query=query, path=path)


async def edit_file(path: str, old: str, new: str) -> str:
    """Replace a text in a file.

    Args:
        path: Path of the file.
        old: Text to replace.
        new: Text to put there.
    """
    return await aran("edit_file", path=path, old=old, new=new)


async def run_command(command: str, timeout: int) -> str:
    """Run a command in a shell.

    Args:
        command: Command to run.
        timeout: Seconds after which it is stopped.
    """
    return await aran("run_command", command=command, timeout=timeout)


ALL = [read_file, search_text, edit_file, run_command]
