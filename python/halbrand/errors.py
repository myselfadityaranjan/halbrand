"""What can go wrong, as exceptions that a program can tell apart.

All of them are `HalbrandError`, and also `ValueError`. A file that cannot be opened or written
gives the usual exceptions of Python, such as `PermissionError`.
"""


class HalbrandError(ValueError):
    """Something in the records, the settings or the arguments has to change.

    The message says what is wrong and what to do.

    >>> import halbrand as hb
    >>> try:
    ...     hb.Study("no-such-folder.hb").check()
    ... except hb.HalbrandError as error:
    ...     print(error)
    no-such-folder.hb is not a Halbrand study: it has no manifest.json
    """


class StudyNotFoundError(HalbrandError, FileNotFoundError):
    """The folder is not a study. It may not exist, or hold something else."""


class UnreadableStudyError(HalbrandError):
    """A file of the study is missing, was changed by hand, or is of another version."""


class NotReadyError(HalbrandError):
    """Another step has to run first, or again. The message names it."""


class WithdrawnError(HalbrandError):
    """The record was withdrawn, or the model or report was made from one that was."""


class TracesError(HalbrandError):
    """No study can be made from these traces."""


class UnknownToolsError(TracesError):
    """The traces use tools that Halbrand does not know. The message shows how to describe them."""


class InternalError(HalbrandError):
    """Halbrand has a bug. The message says where to report it."""
