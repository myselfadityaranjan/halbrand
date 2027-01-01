"""Public real-LLM trace importer stress study executed inside ephemeral `boat.dev` VMs.

Fetches real public third-party LLM agent trajectories from HuggingFace's public datasets-server
inside an ephemeral `boat.dev` Linux sandbox (never committing third-party raw traces to git):
  1. `SWE-bench/SWE-smith-trajectories` (`tool` split — real Claude 3.7 Sonnet tool-calling runs)
  2. `SWE-bench/SWE-smith-trajectories` (`ticks` split — real Claude 3.7 Sonnet bash-block runs)
  3. `nebius/SWE-agent-trajectories` (`train` split — real Llama-70B / SWE-agent trajectories)
  4. Multi-format protocol stress check (Harbor ATIF v1.7 + OTLP GenAI `invoke_agent` spans)

Runs `halbrand.adapters.read_trace` and `halbrand import` across every archive, measures parse
rates, action-mapping coverage (`other` share), top tools, and throughput, and writes aggregate
metrics to `studies/public_traces/results.json`.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request
from collections import Counter
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

HF_ARCHIVES: list[dict[str, Any]] = [
    {
        "id": "swesmith_tool_claude37_250",
        "dataset": "SWE-bench/SWE-smith-trajectories",
        "config": "default",
        "split": "tool",
        "field": "messages",
        "wrap_key": "messages",
        "n_rows": 250,
        "format": "openai/anthropic messages (tool calls, with tools.toml)",
        "tools_toml": '["*"]\nbash = { shell = "command" }\nsubmit = "finish"\n',
    },
    {
        "id": "swesmith_ticks_claude37_50",
        "dataset": "SWE-bench/SWE-smith-trajectories",
        "config": "default",
        "split": "ticks",
        "field": "messages",
        "wrap_key": "messages",
        "n_rows": 50,
        "format": "untagged fenced code-block messages (unsupported format baseline)",
        "tools_toml": None,
    },
    {
        "id": "nebius_sweagent_train_50",
        "dataset": "nebius/SWE-agent-trajectories",
        "config": "default",
        "split": "train",
        "field": "trajectory",
        "wrap_key": "messages",
        "n_rows": 50,
        "format": "nebius role=ai text transcripts (unsupported format baseline)",
        "tools_toml": None,
    },
]


def _fetch_hf_rows(dataset: str, config: str, split: str, n_rows: int) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    batch = 50
    for offset in range(0, n_rows, batch):
        length = min(batch, n_rows - offset)
        q = urllib.parse.urlencode(
            {
                "dataset": dataset,
                "config": config,
                "split": split,
                "offset": offset,
                "length": length,
            }
        )
        url = f"https://datasets-server.huggingface.co/rows?{q}"
        req = urllib.request.Request(url, headers={"User-Agent": "halbrand-public-traces/0.4"})
        with urllib.request.urlopen(req, timeout=60) as resp:
            payload = json.loads(resp.read().decode("utf-8"))
        for item in payload.get("rows", []):
            rows.append(item["row"])
    return rows


def _row_to_trace_json(row: dict[str, Any], field: str, wrap_key: str) -> str:
    raw = row[field]
    parsed = json.loads(raw) if isinstance(raw, str) else raw
    if isinstance(parsed, list):
        return json.dumps({wrap_key: parsed})
    return json.dumps(parsed)


def _protocol_stress_cases() -> list[tuple[str, str]]:
    """Well-formed multi-format traces (Harbor ATIF v1.7 and OTLP GenAI with invoke_agent root)."""
    return [
        (
            "harbor_atif_v17_opencode",
            json.dumps(
                {
                    "schema_version": "ATIF-v1.7",
                    "session_id": "s-atif",
                    "agent": {"name": "opencode-v2", "version": "1"},
                    "steps": [
                        {"step_id": 1, "source": "user", "message": "fix bug"},
                        {
                            "step_id": 2,
                            "source": "agent",
                            "message": "check",
                            "tool_calls": [
                                {
                                    "tool_call_id": "1",
                                    "function_name": "grep",
                                    "arguments": {"pattern": "foo"},
                                },
                                {
                                    "tool_call_id": "2",
                                    "function_name": "read",
                                    "arguments": {"path": "a.py"},
                                },
                            ],
                        },
                        {
                            "step_id": 3,
                            "source": "agent",
                            "message": "fix",
                            "tool_calls": [
                                {
                                    "tool_call_id": "3",
                                    "function_name": "edit",
                                    "arguments": {"path": "a.py"},
                                },
                                {
                                    "tool_call_id": "4",
                                    "function_name": "shell",
                                    "arguments": {"command": "pytest -q"},
                                },
                            ],
                        },
                    ],
                }
            ),
        ),
        (
            "otel_genai_invoke_agent_otlp",
            json.dumps(
                {
                    "resourceSpans": [
                        {
                            "scopeSpans": [
                                {
                                    "spans": [
                                        {
                                            "traceId": f"{1:032x}",
                                            "spanId": f"{1:016x}",
                                            "parentSpanId": "",
                                            "name": "agent",
                                            "startTimeUnixNano": "1000000",
                                            "endTimeUnixNano": "9000000",
                                            "attributes": [
                                                {
                                                    "key": "gen_ai.operation.name",
                                                    "value": {"stringValue": "invoke_agent"},
                                                }
                                            ],
                                        },
                                        {
                                            "traceId": f"{1:032x}",
                                            "spanId": f"{2:016x}",
                                            "parentSpanId": f"{1:016x}",
                                            "name": "read_file",
                                            "startTimeUnixNano": "2000000",
                                            "endTimeUnixNano": "2500000",
                                            "attributes": [
                                                {
                                                    "key": "gen_ai.operation.name",
                                                    "value": {"stringValue": "execute_tool"},
                                                },
                                                {
                                                    "key": "gen_ai.tool.name",
                                                    "value": {"stringValue": "read_file"},
                                                },
                                            ],
                                        },
                                        {
                                            "traceId": f"{1:032x}",
                                            "spanId": f"{3:016x}",
                                            "parentSpanId": f"{1:016x}",
                                            "name": "shell",
                                            "startTimeUnixNano": "3000000",
                                            "endTimeUnixNano": "3500000",
                                            "attributes": [
                                                {
                                                    "key": "gen_ai.operation.name",
                                                    "value": {"stringValue": "execute_tool"},
                                                },
                                                {
                                                    "key": "gen_ai.tool.name",
                                                    "value": {"stringValue": "shell"},
                                                },
                                                {
                                                    "key": "gen_ai.tool.call.arguments",
                                                    "value": {
                                                        "stringValue": '{"command": "pytest -q"}'
                                                    },
                                                },
                                            ],
                                        },
                                    ]
                                }
                            ]
                        }
                    ]
                }
            ),
        ),
    ]


def _run_worker(out_path: Path) -> None:
    from halbrand.adapters import read_trace
    from halbrand.errors import HalbrandError

    t0 = time.monotonic()
    archives_report: list[dict[str, Any]] = []

    for spec in HF_ARCHIVES:
        t_fetch = time.monotonic()
        rows = _fetch_hf_rows(spec["dataset"], spec["config"], spec["split"], spec["n_rows"])
        t_parse = time.monotonic()

        parsed = 0
        unreadable = 0
        error_kinds: Counter[str] = Counter()
        sample_error: str | None = None
        action_counts: Counter[str] = Counter()
        tool_counts: Counter[str] = Counter()

        with tempfile.TemporaryDirectory() as tmp:
            trace_dir = Path(tmp) / "traces" / "hf" / spec["id"]
            trace_dir.mkdir(parents=True, exist_ok=True)
            tools_path: Path | None = None
            if spec.get("tools_toml"):
                tools_path = Path(tmp) / "tools.toml"
                tools_path.write_text(spec["tools_toml"], encoding="utf-8")
            for idx, row in enumerate(rows):
                text = _row_to_trace_json(row, spec["field"], spec["wrap_key"])
                (trace_dir / f"task-{idx:04d}.json").write_text(text, encoding="utf-8")
                try:
                    acts = read_trace(text, tools=tools_path)
                except HalbrandError as err:
                    unreadable += 1
                    error_kinds[type(err).__name__] += 1
                    if sample_error is None:
                        sample_error = str(err)[:240]
                    continue
                if acts is None or not acts.shared:
                    unreadable += 1
                    error_kinds["EmptyOrNone"] += 1
                    continue
                parsed += 1
                for _, kind in acts.shared:
                    action_counts[kind] += 1
                for _, tool in acts.tools:
                    tool_counts[tool] += 1

            # Verify CLI `halbrand import` when traces parsed cleanly
            cli_import_ok = False
            cli_imported_traces = 0
            if parsed > 0:
                study_out = Path(tmp) / "imported.hb"
                cmd = [
                    sys.executable,
                    "-m",
                    "halbrand",
                    "import",
                    str(Path(tmp) / "traces"),
                    "--out",
                    str(study_out),
                    "--json",
                ]
                if tools_path is not None:
                    cmd.extend(["--tools", str(tools_path)])
                imp_proc = subprocess.run(cmd, capture_output=True, text=True)
                cli_import_ok = imp_proc.returncode == 0
                if cli_import_ok:
                    imp_json = json.loads(imp_proc.stdout)
                    cli_imported_traces = sum(r["traces"] for r in imp_json.get("runs", []))

        total_acts = sum(action_counts.values())
        other_share = action_counts["other"] / total_acts if total_acts else 0.0
        archives_report.append(
            {
                "id": spec["id"],
                "dataset": spec["dataset"],
                "split": spec["split"],
                "format": spec["format"],
                "fetched": len(rows),
                "parsed": parsed,
                "unreadable": unreadable,
                "parse_rate": round(parsed / len(rows), 4) if rows else 0.0,
                "error_kinds": dict(error_kinds),
                "sample_error": sample_error,
                "total_actions": total_acts,
                "other_share": round(other_share, 4),
                "action_breakdown": dict(action_counts),
                "top_tools": tool_counts.most_common(8),
                "cli_import_ok": cli_import_ok,
                "cli_imported_traces": cli_imported_traces,
                "fetch_elapsed_s": round(t_parse - t_fetch, 2),
                "parse_elapsed_s": round(time.monotonic() - t_parse, 3),
            }
        )

    # Protocol stress cases (Harbor ATIF v1.7 + OTLP GenAI with explicit tools.toml)
    proto_cases = _protocol_stress_cases()
    proto_parsed = 0
    proto_actions: Counter[str] = Counter()
    proto_failures: dict[str, str] = {}
    with tempfile.TemporaryDirectory() as ptmp:
        otel_tools = Path(ptmp) / "otel_tools.toml"
        otel_tools.write_text(
            '["*"]\nread_file = "read"\nshell = { shell = "command" }\n', encoding="utf-8"
        )
        for name, payload in proto_cases:
            try:
                acts = read_trace(payload, tools=otel_tools if "otel" in name else None)
            except HalbrandError as err:
                proto_failures[name] = f"{type(err).__name__}: {err}"
                continue
            if acts is None or not acts.shared:
                proto_failures[name] = "empty_or_none"
            else:
                proto_parsed += 1
                for _, k in acts.shared:
                    proto_actions[k] += 1

    archives_report.append(
        {
            "id": "protocol_harbor_and_otel_genai",
            "format": "harbor ATIF v1.7 + OTLP GenAI invoke_agent",
            "fetched": len(proto_cases),
            "parsed": proto_parsed,
            "unreadable": len(proto_failures),
            "parse_rate": round(proto_parsed / len(proto_cases), 4),
            "failures": proto_failures,
            "total_actions": sum(proto_actions.values()),
            "other_share": round(proto_actions["other"] / max(1, sum(proto_actions.values())), 4),
            "action_breakdown": dict(proto_actions),
        }
    )

    payload = {
        "study": "public_real_llm_traces_stress_test",
        "elapsed_s": round(time.monotonic() - t0, 2),
        "archives": archives_report,
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    print(json.dumps(payload, indent=2))


def run_on_boat(out_path: Path) -> None:
    import boat_pool

    setup = (
        "set -euo pipefail\n"
        'export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"\n'
        "if ! command -v cargo >/dev/null 2>&1; then "
        "curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal; "
        'export PATH="$HOME/.cargo/bin:$PATH"; fi\n'
        "cd /home/user/halbrand\n"
        "python3 -m venv .venv && source .venv/bin/activate\n"
        "pip install -q --upgrade pip maturin\n"
        "maturin develop --manifest-path crates/halbrand-py/Cargo.toml\n"
    )
    pool = boat_pool.BoatPool(max_workers=1, ttl_s=1800, label="study=public-traces-audit")
    job = boat_pool.ShardedJob(
        job_id="public-traces-audit",
        command=(
            "source /home/user/halbrand/.venv/bin/activate && "
            "python -u /home/user/halbrand/studies/public_traces/run.py worker "
            "--out /tmp/public_traces_results.json"
        ),
        collect_files={"/tmp/public_traces_results.json": str(out_path)},
        timeout_s=600,
    )
    res = pool.run_sharded_jobs(
        [job],
        push_dir=ROOT,
        remote_dir="/home/user/halbrand",
        setup_command=setup,
        setup_timeout_s=900,
        name_prefix="hb-public-traces",
    )[0]
    if not res.ok:
        raise RuntimeError(f"Boat public traces job failed:\n{res.stdout}\n{res.stderr}")
    print(res.stdout.strip())


def main() -> int:
    p = argparse.ArgumentParser(description="Public real-LLM trace importer stress study.")
    sub = p.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--out", type=Path, required=True)
    r.add_argument("--backend", choices=("boat", "local"), default="boat")

    w = sub.add_parser("worker")
    w.add_argument("--out", type=Path, required=True)

    args = p.parse_args()
    if args.cmd == "run":
        if args.backend == "boat":
            run_on_boat(args.out)
        else:
            _run_worker(args.out)
    elif args.cmd == "worker":
        _run_worker(args.out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
