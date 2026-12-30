"""Command-line interface for Halbrand."""

from __future__ import annotations

import argparse
import json
import sys
from collections.abc import Sequence
from pathlib import Path
from typing import Any

from halbrand._harness import as_text
from halbrand.adapters.folder import LAYOUT, import_traces
from halbrand.study import Study, compare_runs


def _emit(payload: dict[str, Any], *, as_json: bool, title: str) -> None:
    if as_json:
        print(json.dumps(payload, indent=2, sort_keys=True))
    else:
        print(f"HALBRAND / {title}")
        print(json.dumps(payload, indent=2, sort_keys=True))


def _imported(report: dict[str, Any]) -> str:
    """What `import` found, as a table with a line for anything that needs a look."""
    rows = [("Harness", "Agent", "Traces", "Unreadable", "Missing")]
    rows += [
        (r["runner"], r["agent"], str(r["traces"]), str(r["unreadable"]), str(r["missing"]))
        for r in report["runs"]
    ]
    widths = [max(len(row[i]) for row in rows) for i in range(5)]
    lines = [f"Imported {report['tasks']} tasks into {report['bundle']}", ""]
    for row in rows:
        names = [cell.ljust(w) for cell, w in zip(row[:2], widths[:2], strict=True)]
        counts = [cell.rjust(w) for cell, w in zip(row[2:], widths[2:], strict=True)]
        lines.append("  " + "  ".join(names + counts))
    if report["unreadable"]:
        lines += ["", "Unreadable traces stay in the study as failed runs:"]
        lines += [f"  {count} x {reason}" for reason, count in report["unreadable"].items()]
    if report["ignored_files"]:
        examples = ", ".join(report["ignored_examples"])
        lines += ["", f"Ignored {report['ignored_files']} files that are not traces: {examples}"]
    for runner, seen in report["versions"].items():
        if len(seen) > 1:
            lines += [
                "",
                f"{runner} ran in {len(seen)} versions: {', '.join(seen)}. If they are not the "
                "same for every agent, a difference between agents may come from them.",
            ]
    return "\n".join(lines)


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="halbrand",
        description="Behavioral agent fingerprinting and biometric continuity framework.",
    )
    sub = p.add_subparsers(dest="command", required=True)

    p_import = sub.add_parser("import", help="Create a study from a folder of agent traces.")
    p_import.add_argument("folder", type=Path, help="Folder of agent traces.")
    p_import.add_argument("--out", type=Path, required=True, help="Path of the new .hb study.")
    p_import.add_argument(
        "--layout",
        default=LAYOUT,
        help="Where a file's path names the harness ({runner}), agent and task, or `harbor` for "
        "the jobs folder of Harbor. Default: %(default)s",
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
        description="Exits with 0 if every comparison is clear, and with 3 if any is not.",
    )
    p_check.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_check.add_argument("--json", action="store_true")

    p_plan = sub.add_parser("plan", help="Audit crossed coverage and build lineage splits.")
    p_plan.add_argument("target", type=Path, help="Path to study.toml or existing .hb directory.")
    p_plan.add_argument("--out", type=Path, default=None, help="Output .hb directory for TOML.")
    p_plan.add_argument("--json", action="store_true")

    p_audit = sub.add_parser("audit", help="Run pre-training exact feasibility audit.")
    p_audit.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_audit.add_argument("--target", type=int, default=None)
    p_audit.add_argument("--budget", type=int, default=None)
    p_audit.add_argument("--max-known-errors", type=int, default=None)
    p_audit.add_argument("--json", action="store_true")

    p_fit = sub.add_parser("fit", help="Fit frozen baseline and challenger models inside hollin.")
    p_fit.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_fit.add_argument(
        "--model",
        default="logistic",
        choices=("majority", "single_feature", "cell_purity", "logistic", "white_tree"),
    )
    p_fit.add_argument("--challenger", default="white_tree")
    p_fit.add_argument("--allow-negative-control", action="store_true")
    p_fit.add_argument("--json", action="store_true")

    p_test = sub.add_parser("test", help="Evaluate frozen model(s) on the sealed test split.")
    p_test.add_argument("bundle", type=Path, help="Path to .hb run directory.")
    p_test.add_argument("--model", default=None)
    p_test.add_argument("--json", action="store_true")

    p_cmp = sub.add_parser("compare", help="Compare two evaluated .hb runs on common attempts.")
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

    p_demo = sub.add_parser("demo", help="Generate and run a complete synthetic study.")
    p_demo.add_argument("--preset", choices=("companion", "nine_agents"), default="companion")
    p_demo.add_argument("--out", type=Path, default=Path("demo.hb"))
    p_demo.add_argument("--json", action="store_true")

    return p


def main(argv: Sequence[str] | None = None) -> int:
    parser = build_parser()
    ns = parser.parse_args(argv)
    try:
        if ns.command == "import":
            report = import_traces(ns.folder, ns.out, layout=ns.layout, outsiders=ns.outsider)
            print(json.dumps(report, indent=2, sort_keys=True) if ns.json else _imported(report))
            return 0

        if ns.command == "check":
            report = Study(ns.bundle).check()
            print(json.dumps(report, indent=2, sort_keys=True) if ns.json else as_text(report))
            return 0 if report["clear"] else 3

        if ns.command == "plan":
            if ns.target.is_file():
                out_dir = ns.out or ns.target.with_suffix(".hb")
                study = Study.from_toml(ns.target, out_dir)
                report = {"status": "initialized", "bundle": str(out_dir)}
            else:
                study = Study(ns.target)
                report = study.plan()
            _emit(report, as_json=ns.json, title="PLAN")
            return 3 if report.get("status") in ("collect", "confounded_no_overlap") else 0

        if ns.command == "audit":
            study = Study(ns.bundle)
            report = study.audit(
                target=ns.target, budget=ns.budget, max_known_errors=ns.max_known_errors
            )
            _emit(report, as_json=ns.json, title="AUDIT")
            return 0

        if ns.command == "fit":
            study = Study(ns.bundle)
            report = study.train(
                estimator=ns.model,
                challenger=ns.challenger if ns.challenger != "none" else None,
                allow_negative_control=ns.allow_negative_control,
            )
            _emit(report, as_json=ns.json, title="FIT")
            return 0

        if ns.command == "test":
            study = Study(ns.bundle)
            report = study.evaluate(model_name=ns.model)
            _emit(report, as_json=ns.json, title="TEST")
            return 0

        if ns.command == "compare":
            report = compare_runs(ns.run_a, ns.run_b)
            _emit(report, as_json=ns.json, title="COMPARE")
            return 0

        if ns.command == "withdraw":
            study = Study(ns.bundle)
            report = {"impact": study.withdraw(ns.record, ns.reason)}
            if ns.delete:
                report["deleted"] = study.delete_withdrawn()
            _emit(report, as_json=ns.json, title="WITHDRAW")
            return 0

        if ns.command == "demo":
            study = Study.synthetic(ns.out, preset=ns.preset)
            study.plan()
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
