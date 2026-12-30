"""Sorts a shell command into one shared action, without keeping any of its text."""

from __future__ import annotations

import re
import shlex

# A step that does several things counts as the first of these that it does.
_STRONGEST_FIRST = ("test", "edit", "run", "search", "read")

_COMMANDS = {
    name: action
    for action, names in {
        "read": "awk bat cat diff du file head less ls more nl od pwd sort stat tail tree uniq wc "
        "which",
        "search": "ack ag egrep fd fgrep find grep locate rg ripgrep",
        "edit": "apply_patch applypatch chmod cp dd ed ln mkdir mv patch rm rmdir tee touch "
        "truncate unzip",
        "run": "bash black cargo conda curl django-admin flake8 gcc ipython make mypy node npm "
        "npx perl pip pip3 pylint python python3 ruff sh source sphinx-build tar uv wget",
        "test": "nosetests py.test pytest tox",
    }.items()
    for name in names.split()
}
_GIT_READS = "blame branch describe diff log ls-files ls-tree remote rev-parse show status tag"
_GIT = dict.fromkeys(_GIT_READS.split(), "read") | {"grep": "search"}
_TEST_SCRIPTS = ("runtests.py", "bin/test", "bin/doctest")
_TEST_MODULES = ("pytest", "unittest", "nose", "tox")
_WRAPPERS = ("command", "env", "exec", "nohup", "stdbuf", "sudo", "time", "timeout", "xargs")
_KEYWORDS = ("!", "(", "{", "do", "elif", "else", "if", "then", "until", "while")
_IGNORED = ("", "cd", "done", "echo", "esac", "exit", "export", "fi", "for", "printf", "set")
_IGNORED += ("sleep", "true", "unset", "}", ")", "[", "popd", "pushd")

_HEREDOC = re.compile(r"(<<-?\s*(['\"]?)(\w+)\2[^\n]*)\n.*?(?:\n\s*\3[ \t]*(?=\n|$)|\Z)", re.DOTALL)
# A comment starts at a word that begins with an unquoted #. Quoted text is matched first and kept.
_COMMENT = re.compile(
    r"""('[^']*'|"(?:\\.|[^"\\])*"|\\.#*)|(?:^|(?<=[\s;&|()]))#[^\n]*""", re.DOTALL
)
_OPERATORS = ";&|<>\n"


def shell_action(command: str) -> str:
    """Returns `read`, `search`, `edit`, `run`, `test` or `other`."""
    text = _COMMENT.sub(lambda m: m[1] or "", _HEREDOC.sub(r"\1", command))
    found = {_simple_action(words, writes) for words, writes in _simple_commands(text)}
    return next((action for action in _STRONGEST_FIRST if action in found), "other")


def _simple_commands(text: str) -> list[tuple[list[str], bool]]:
    """Splits a script into (words, writes to a file) for each simple command."""
    lexer = shlex.shlex(text, posix=True, punctuation_chars=_OPERATORS)
    lexer.whitespace = " \t\r"
    lexer.whitespace_split = True
    lexer.commenters = ""
    try:
        tokens = list(lexer)
    except ValueError:  # unbalanced quotes
        tokens = re.findall(rf"[{_OPERATORS}]+|[^\s{_OPERATORS}]+", text)
    commands: list[tuple[list[str], bool]] = []
    words: list[str] = []
    writes = False
    skip_next = False
    for i, token in enumerate(tokens):
        if skip_next:
            skip_next = False
        elif token.strip(_OPERATORS):
            words.append(token)
        elif set(token) & set("<>"):
            target = tokens[i + 1] if i + 1 < len(tokens) else ""
            skip_next = True
            writes |= token in (">", ">>") and not target.startswith("/dev/")
        else:
            commands.append((words, writes))
            words, writes = [], False
    return [*commands, (words, writes)]


def _simple_action(words: list[str], writes: bool) -> str | None:
    while words and (words[0] in _KEYWORDS or words[0] in _WRAPPERS or re.match(r"\w+=", words[0])):
        wrapped = words[0] in _WRAPPERS
        words = words[1:]
        while wrapped and words and re.match(r"-|\d+[smh]?$|\w+=", words[0]):
            words = words[1:]
    if not words:
        return None
    path, arguments = words[0], words[1:]
    name = path.rsplit("/", 1)[-1]
    if writes and name in ("cat", "echo", "printf"):
        return "edit"
    if name in _IGNORED:
        return None
    if path.endswith(_TEST_SCRIPTS):
        return "test"
    if name == "sed" or name == "perl":
        in_place = any(re.match(r"-\w*i|--in-place", a) for a in arguments)
        return "edit" if in_place else "read" if name == "sed" else "run"
    if name == "git":
        verb = next((a for a in arguments if not a.startswith("-")), "")
        return _GIT.get(verb, "edit")
    if re.fullmatch(r"python[\d.]*", name) or name in ("manage.py", "coverage"):
        return "test" if _runs_tests(arguments) else "run"
    return _COMMANDS.get(name) or ("run" if "/" in path or name.endswith((".py", ".sh")) else None)


def _runs_tests(arguments: list[str]) -> bool:
    if "-m" in arguments[:-1]:
        module, *rest = arguments[arguments.index("-m") + 1 :]
        return module.split(".")[0] in _TEST_MODULES or (module == "django" and "test" in rest[:1])
    script = next((i for i, a in enumerate(arguments) if not a.startswith("-")), None)
    if script is None or "-c" in arguments[:script]:
        return "test" in arguments[:1]
    takes_verb = arguments[script].endswith(("manage.py", "setup.py"))
    return (
        arguments[script].endswith(_TEST_SCRIPTS)
        or arguments[script] == "test"
        or (takes_verb and "test" in arguments[script + 1 : script + 2])
    )
