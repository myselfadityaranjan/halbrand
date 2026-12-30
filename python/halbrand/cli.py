"""Command-line interface for Halbrand."""

from __future__ import annotations

import argparse
import errno
import json
import os
import shlex
import sys
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import NamedTuple

from halbrand._core import printable_lines
from halbrand.adapters.folder import LAYOUT, import_traces, list_tools
from halbrand.hollin.models import ESTIMATORS
from halbrand.study import Study, compare_runs, report_text


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="halbrand",
        description="Behavioral agent fingerprinting and biometric continuity framework.",
    )
    sub = p.add_subparsers(dest="command", required=True)

    p_import = sub.add_parser("import", help="Create a study from a folder of agent traces.")
    p_import.add_argument("folder", type=Path, help="Folder of agent traces, or one file.")
    result = p_import.add_mutually_exclusive_group(required=True)
    result.add_argument("--out", type=Path, help="Path of the new .hb study.")
    result.add_argument(
        "--list-tools",
        action="store_true",
        help="Only print the tools in the traces and what each counts as, as a file for --tools.",
    )
    p_import.add_argument(
        "--tools",
        type=Path,
        metavar="FILE",
        help="A TOML file that says what tools do, for tools that Halbrand does not know.",
    )
    p_import.add_argument(
        "--layout",
        default=LAYOUT,
        help="Where a file's path names the harness, agent and task, or `harbor` for the jobs "
        "folder of Harbor. {run}, {version} and * can be used too. Default: %(default)s",
    )
    p_import.add_argument(
        "--outsider",
        action="append",
        default=[],
        metavar="AGENT",
        help="An agent to use only for testing unknown agents. Can be repeated.",
    )
    p_import.add_argument("--json", action="store_true")

    p_check = sub.add_parser(
        "check",
        help="Ask whether the harness could explain the differences between agents.",
        description="Exits with 0 if every answer is NO, 3 if any is YES, and 4 otherwise.",
    )
    p_check.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_check.add_argument("--json", action="store_true")

    p_plan = sub.add_parser(
        "plan",
        help="Say which runs are missing, and split the tasks into parts.",
        description="Exits with 0 if the plan is complete, and with 3 if anything is missing.",
    )
    p_plan.add_argument("target", type=Path, help="Path to study.toml or existing .hb directory.")
    p_plan.add_argument("--out", type=Path, default=None, help="Output .hb directory for TOML.")
    p_plan.add_argument("--json", action="store_true")

    p_audit = sub.add_parser(
        "audit", help="Say whether any model could name the agents, before training one."
    )
    p_audit.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_audit.add_argument(
        "--target", type=int, metavar="N", help="Blocks to name without a mistake (at least 1)."
    )
    p_audit.add_argument(
        "--budget", type=int, metavar="N", help="Outsiders that may be given a name."
    )
    p_audit.add_argument(
        "--max-known-errors",
        type=int,
        metavar="N",
        help="Known trials that may be given a wrong name.",
    )
    p_audit.add_argument("--json", action="store_true", help="Print the full report.")

    p_fit = sub.add_parser("fit", help="Train models and choose one, without the test trials.")
    p_fit.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_fit.add_argument("--model", default="logistic", choices=ESTIMATORS)
    p_fit.add_argument("--challenger", default="white_tree", choices=(*ESTIMATORS, "none"))
    p_fit.add_argument("--allow-negative-control", action="store_true")
    p_fit.add_argument("--json", action="store_true")

    p_test = sub.add_parser("test", help="Score the trained models on the sealed test trials.")
    p_test.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_test.add_argument(
        "--model", choices=ESTIMATORS, help="Score this model alone, not all that were trained."
    )
    p_test.add_argument("--json", action="store_true")

    p_cmp = sub.add_parser("compare", help="Compare two tested .hb runs on the trials they share.")
    p_cmp.add_argument("run_a", type=Path)
    p_cmp.add_argument("run_b", type=Path)
    p_cmp.add_argument("--json", action="store_true")

    p_out = sub.add_parser("withdraw", help="Stop using a trial or participant's records.")
    p_out.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_out.add_argument("record", help="Trial ID or participant ID.")
    p_out.add_argument("--reason", required=True)
    p_out.add_argument(
        "--delete",
        action="store_true",
        help="Also delete the data, and the models and reports made from it, permanently.",
    )
    p_out.add_argument("--json", action="store_true")

    p_demo = sub.add_parser("demo", help="Make a study whose answers are known, and run it.")
    p_demo.add_argument(
        "--preset",
        choices=("harness", "companion", "nine_agents"),
        default="companion",
        help='"harness" shows halbrand check, and the others the way to a sealed test',
    )
    p_demo.add_argument("--seed", type=int, help="another seed makes another study")
    p_demo.add_argument("--out", type=Path, default=Path("demo.hb"))
    p_demo.add_argument("--json", action="store_true")

    return p


class Done(NamedTuple):
    """What a command has to say: its report, the same for a reader, and the exit code."""

    report: Mapping[str, object]
    text: str
    code: int = 0


def _import(ns: argparse.Namespace) -> Done:
    report = import_traces(
        ns.folder, ns.out, layout=ns.layout, outsiders=ns.outsider, tools=ns.tools
    )
    text = (
        f"Imported {report['tasks']} tasks into {ns.out}\n"
        f"{report_text('import', report)}\n\n"
        f"Next: halbrand check {shlex.quote(str(ns.out))}"
    )
    return Done(report, text)


def _check(ns: argparse.Namespace) -> Done:
    report = Study(ns.bundle).check()
    code = {"no": 0, "yes": 3, "cannot_tell": 4}[report["answer"]]
    return Done(report, report_text("check", report), code)


def _create(ns: argparse.Namespace) -> Done:
    out_dir = ns.out or ns.target.with_suffix(".hb")
    Study.from_toml(ns.target, out_dir)
    records = "its records with halbrand.RunBundle, as docs/data-contract.md shows, then run"
    report = {
        "status": "initialized",
        "bundle": str(out_dir),
        "next": f"write {records} halbrand check",
    }
    text = (
        f"Created an empty study in {out_dir}. Write {records}\n"
        f"  halbrand check {shlex.quote(str(out_dir))}"
    )
    return Done(report, text)


def _plan(ns: argparse.Namespace) -> Done:
    if ns.target.is_file():
        return _create(ns)
    report = Study(ns.target).plan()
    return Done(report, report_text("plan", report), 0 if report["complete"] else 3)


def _audit(ns: argparse.Namespace) -> Done:
    study = Study(ns.bundle)
    report = study.audit(target=ns.target, budget=ns.budget, max_known_errors=ns.max_known_errors)
    text = report_text("audit", report)
    # A study that is read-only cannot hold the report, and a warning says so.
    if not any(warning.startswith("This report was not stored") for warning in report["warnings"]):
        text += f"\n\nFull report: {study.bundle.report_dir / 'audit.json'}"
    return Done(report, text)


def _fit(ns: argparse.Namespace) -> Done:
    report = Study(ns.bundle).train(
        estimator=ns.model,
        challenger=ns.challenger if ns.challenger != "none" else None,
        allow_negative_control=ns.allow_negative_control,
    )
    following = f"Next: halbrand test {shlex.quote(str(ns.bundle))}"
    return Done(report, f"{report_text('fit', report)}\n\n{following}")


def _test(ns: argparse.Namespace) -> Done:
    report = Study(ns.bundle).evaluate(model_name=ns.model)
    return Done(report, report_text("test", report))


def _compare(ns: argparse.Namespace) -> Done:
    report = compare_runs(ns.run_a, ns.run_b)
    return Done(report, report_text("compare", report))


def _withdraw(ns: argparse.Namespace) -> Done:
    study = Study(ns.bundle)
    report: dict[str, object] = {"impact": study.withdraw(ns.record, ns.reason)}
    if ns.delete:
        report["deleted"] = study.delete_withdrawn()
    return Done(report, f"HALBRAND / WITHDRAW\n{_as_json(report)}")


def _demo(ns: argparse.Namespace) -> Done:
    study = Study.synthetic(ns.out, preset=ns.preset, seed=ns.seed)
    study.plan()
    if ns.preset == "harness":
        report = study.check()
        return Done(report, report_text("check", report))
    study.audit()
    study.train()
    study.evaluate()
    return Done(study.report(), study.report(as_markdown=True))


COMMANDS: dict[str, Callable[[argparse.Namespace], Done]] = {
    "import": _import,
    "check": _check,
    "plan": _plan,
    "audit": _audit,
    "fit": _fit,
    "test": _test,
    "compare": _compare,
    "withdraw": _withdraw,
    "demo": _demo,
}


def _as_json(report: Mapping[str, object]) -> str:
    return json.dumps(report, indent=2, sort_keys=True)


def _say(text: str) -> None:
    """Prints a text. A reader such as `head` may stop before its end."""
    try:
        print(text, flush=True)
    except OSError as problem:
        # Windows calls a pipe that nobody reads any more an invalid argument.
        gone = os.name == "nt" and problem.errno == errno.EINVAL
        if not (gone or isinstance(problem, BrokenPipeError)):
            raise
        # Python would try to write the rest once more when it ends.
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())


def main(argv: Sequence[str] | None = None) -> int:
    """Runs one command and returns its exit code."""
    ns = build_parser().parse_args(argv)
    try:
        if ns.command == "import" and ns.list_tools:
            _say(list_tools(ns.folder, layout=ns.layout, tools=ns.tools))
            return 0
        done = COMMANDS[ns.command](ns)
        _say(_as_json(done.report) if ns.json else done.text)
        return done.code
    except (OSError, ValueError, RuntimeError) as exc:
        print(f"halbrand error: {printable_lines(str(exc))}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("halbrand stopped", file=sys.stderr)
        return 130  # What a shell says about a program that was stopped with Ctrl-C.


if __name__ == "__main__":
    raise SystemExit(main())
