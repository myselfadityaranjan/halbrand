"""What can go wrong, as exceptions that a program can tell apart.

All of them are `HalbrandError`, and also `ValueError`. A file that cannot be opened or written
gives the usual exceptions of Python, such as `PermissionError`.
"""


class HalbrandError(ValueError):
    """Something in the records, the settings or the arguments has to change.

    The message says what is wrong and what to do.

    >>> import halbrand as hb
    >>> study = hb.Study.synthetic("demo.hb")
    >>> try:
    ...     study.audit(budget=-1)
    ... except hb.HalbrandError as error:
    ...     print(error)
    budget is a whole number from 0 to 9223372036854775807 (got -1)
    """


class WrongTypeError(HalbrandError, TypeError):
    """An argument is of a type that cannot be used. The message names the argument.

    >>> import halbrand as hb
    >>> study = hb.Study.synthetic("demo.hb")
    >>> try:
    ...     study.audit(target="ten")
    ... except hb.WrongTypeError as error:
    ...     print(error)
    target is a whole number from 1 to 9223372036854775807 (got 'ten')
    """


class StudyNotFoundError(HalbrandError, FileNotFoundError):
    """The folder is not a study. It may not exist, or hold something else.

    >>> import halbrand as hb
    >>> try:
    ...     hb.Study("no-such-folder.hb").check()
    ... except hb.StudyNotFoundError as error:
    ...     print(error)
    no-such-folder.hb is not a Halbrand study: it has no manifest.json
    """


class UnreadableStudyError(HalbrandError):
    """A file of the study is missing, was changed by hand, or is of another version.

    >>> import halbrand as hb
    >>> study = hb.Study.synthetic("demo.hb")
    >>> study.bundle.labels_path.unlink()
    >>> try:
    ...     study.check()
    ... except hb.UnreadableStudyError as error:
    ...     print(error)
    labels.parquet is recorded in manifest.json but the file is missing
    """


class NotReadyError(HalbrandError):
    """Another step has to run first, or again. The message names it.

    >>> import halbrand as hb
    >>> study = hb.Study.synthetic("demo.hb")
    >>> try:
    ...     study.evaluate()
    ... except hb.NotReadyError as error:
    ...     print(error)
    report/fit.json has not been written yet; run fit first
    """


class WithdrawnError(HalbrandError):
    """The record was withdrawn, or the model or report was made from one that was.

    >>> import halbrand as hb
    >>> study = hb.Study.synthetic("demo.hb")
    >>> trained = study.train()
    >>> withdrawal = study.withdraw("fit-00000/A/X", "the owner asked")
    >>> try:
    ...     study.bundle.read_model("logistic")
    ... except hb.WithdrawnError as error:
    ...     print(error)
    model/logistic cannot be used, because a trial that it used was withdrawn; run fit again
    """


class TracesError(HalbrandError):
    """No study can be made from these traces.

    >>> import halbrand as hb
    >>> try:
    ...     hb.import_traces("traces/harness-1/agent-a", "study.hb", layout="{agent}.json")
    ... except hb.TracesError as error:
    ...     print(error)
    the layout must say where {task} is in the path, because 0.json does not say it
    """


class UnknownToolsError(TracesError):
    """The traces use tools that Halbrand does not know. The message shows how to describe them.

    >>> import halbrand as hb
    >>> try:
    ...     hb.import_traces("traces-with-an-own-tool", "study.hb")
    ... except hb.UnknownToolsError as error:
    ...     print(str(error).splitlines()[3])
    ask_the_boss = "?"  # 2 calls in 2 runs, with question
    """


class InternalError(HalbrandError):
    """Halbrand has a bug. The message says where to report it."""
