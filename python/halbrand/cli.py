"""Command-line interface for Halbrand."""

from __future__ import annotations

import argparse
import json
import shlex
import sys
from collections.abc import Sequence
from pathlib import Path
from typing import Any

from halbrand.adapters.folder import LAYOUT, import_traces, list_tools
from halbrand.hollin.models import ESTIMATORS
from halbrand.study import Study, compare_runs, report_text


def _emit(payload: dict[str, Any], *, as_json: bool, title: str) -> None:
    if as_json:
        print(json.dumps(payload, indent=2, sort_keys=True))
    else:
        print(f"HALBRAND / {title}")
        print(json.dumps(payload, indent=2, sort_keys=True))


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


def main(argv: Sequence[str] | None = None) -> int:
    parser = build_parser()
    ns = parser.parse_args(argv)
    try:
        if ns.command == "import":
            if ns.list_tools:
                print(list_tools(ns.folder, layout=ns.layout, tools=ns.tools))
                return 0
            report = import_traces(
                ns.folder, ns.out, layout=ns.layout, outsiders=ns.outsider, tools=ns.tools
            )
            if ns.json:
                print(json.dumps(report, indent=2, sort_keys=True))
            else:
                print(f"Imported {report['tasks']} tasks into {ns.out}")
                print(report_text("import", report))
                print(f"\nNext: halbrand check {shlex.quote(str(ns.out))}")
            return 0

        if ns.command == "check":
            report = Study(ns.bundle).check()
            text = report_text("check", report)
            print(json.dumps(report, indent=2, sort_keys=True) if ns.json else text)
            return {"no": 0, "yes": 3, "cannot_tell": 4}[report["answer"]]

        if ns.command == "plan":
            if ns.target.is_file():
                out_dir = ns.out or ns.target.with_suffix(".hb")
                Study.from_toml(ns.target, out_dir)
                report = {
                    "status": "initialized",
                    "bundle": str(out_dir),
                    "next": "write its records with halbrand.RunBundle, as docs/data-contract.md "
                    "shows, then run halbrand check",
                }
                text = (
                    f"Created an empty study in {out_dir}. Write its records with "
                    "halbrand.RunBundle, as docs/data-contract.md shows, then run\n"
                    f"  halbrand check {shlex.quote(str(out_dir))}"
                )
                complete = True
            else:
                report = Study(ns.target).plan()
                text = report_text("plan", report)
                complete = report["complete"]
            print(json.dumps(report, indent=2, sort_keys=True) if ns.json else text)
            return 0 if complete else 3

        if ns.command == "audit":
            study = Study(ns.bundle)
            report = study.audit(
                target=ns.target, budget=ns.budget, max_known_errors=ns.max_known_errors
            )
            if ns.json:
                print(json.dumps(report, indent=2, sort_keys=True))
            else:
                print(report_text("audit", report))
                print(f"\nFull report: {ns.bundle / 'report' / 'audit.json'}")
            return 0

        if ns.command == "fit":
            study = Study(ns.bundle)
            report = study.train(
                estimator=ns.model,
                challenger=ns.challenger if ns.challenger != "none" else None,
                allow_negative_control=ns.allow_negative_control,
            )
            if ns.json:
                print(json.dumps(report, indent=2, sort_keys=True))
            else:
                print(report_text("fit", report))
                print(f"\nNext: halbrand test {shlex.quote(str(ns.bundle))}")
            return 0

        if ns.command == "test":
            study = Study(ns.bundle)
            report = study.evaluate(model_name=ns.model)
            text = report_text("test", report)
            print(json.dumps(report, indent=2, sort_keys=True) if ns.json else text)
            return 0

        if ns.command == "compare":
            report = compare_runs(ns.run_a, ns.run_b)
            text = report_text("compare", report)
            print(json.dumps(report, indent=2, sort_keys=True) if ns.json else text)
            return 0

        if ns.command == "withdraw":
            study = Study(ns.bundle)
            report = {"impact": study.withdraw(ns.record, ns.reason)}
            if ns.delete:
                report["deleted"] = study.delete_withdrawn()
            _emit(report, as_json=ns.json, title="WITHDRAW")
            return 0

        if ns.command == "demo":
            study = Study.synthetic(ns.out, preset=ns.preset, seed=ns.seed)
            study.plan()
            if ns.preset == "harness":
                report = study.check()
                text = report_text("check", report)
                print(json.dumps(report, indent=2, sort_keys=True) if ns.json else text)
                return 0
            study.audit()
            study.train()
            study.evaluate()
            if ns.json:
                print(json.dumps(study.report(as_markdown=False), indent=2, sort_keys=True))
            else:
                print(study.report(as_markdown=True))
            return 0
    except (OSError, ValueError, RuntimeError) as exc:
        print(f"halbrand error: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
