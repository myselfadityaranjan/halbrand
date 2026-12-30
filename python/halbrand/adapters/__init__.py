"""Turns public agent traces into Halbrand events.

Importers keep the type and order of actions. They never keep text, code, paths or commands.
"""

from halbrand._core import shell_action
from halbrand.adapters.folder import import_traces, list_tools
from halbrand.adapters.traces import SHARED_ACTIONS, Actions, read_trace, to_observations

__all__ = [
    "SHARED_ACTIONS",
    "Actions",
    "import_traces",
    "list_tools",
    "read_trace",
    "shell_action",
    "to_observations",
]
