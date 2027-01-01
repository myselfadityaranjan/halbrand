"""Unit tests for the auto-scaling `boat.dev` VM pool orchestrator."""

from __future__ import annotations

import importlib.util
import sys
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "scripts" / "boat_pool.py"
spec = importlib.util.spec_from_file_location("boat_pool", SCRIPT)
assert spec and spec.loader
boat_pool = importlib.util.module_from_spec(spec)
sys.modules["boat_pool"] = boat_pool
spec.loader.exec_module(boat_pool)


def test_parse_limits_and_auto_scaling_worker_counts() -> None:
    trial = boat_pool.parse_limits_payload(
        {
            "accessTier": "trial",
            "activeSandboxes": 0,
            "creditBalanceHours": 500.0,
            "currentLimits": {"activeSandboxes": 2, "creationRatePerMinute": 5},
            "starts": {"day": {"remaining": 60}},
            "machineTypes": [
                {"type": "small", "available": True},
                {"type": "default", "available": True},
                {"type": "large", "available": False},
            ],
        }
    )
    assert trial.available_slots == 2
    assert trial.available_machine_types == ("small", "default")
    assert boat_pool.choose_worker_count(10, trial) == 2
    assert boat_pool.choose_worker_count(1, trial) == 1
    assert boat_pool.choose_worker_count(0, trial) == 0

    upgraded = boat_pool.parse_limits_payload(
        {
            "accessTier": "standard",
            "activeSandboxes": 4,
            "creditBalanceHours": 2000.0,
            "currentLimits": {"activeSandboxes": 100, "creationRatePerMinute": 12},
            "starts": {"day": {"remaining": 196}},
            "machineTypes": [{"type": "default", "available": True}],
        }
    )
    assert upgraded.available_slots == 96
    assert boat_pool.choose_worker_count(200, upgraded) == 96
    assert boat_pool.choose_worker_count(200, upgraded, max_workers=32) == 32


def test_parse_created_sandbox_id_and_exec_outputs() -> None:
    jsonl = (
        '{"event":"creating"}\n{"event":"ready","sandbox":{"id":"bx_abc12345","state":"idle"}}\n'
    )
    assert boat_pool.parse_created_sandbox_id(jsonl) == "bx_abc12345"

    code, out, err = boat_pool.parse_exec_payload(
        '{"exitCode": 0, "stdout": "hello\\n", "stderr": ""}'
    )
    assert (code, out, err) == (0, "hello\n", "")

    stream = (
        '{"type":"attached","processId":1}\n'
        '{"type":"stdout","data":"line1\\n"}\n'
        '{"type":"stderr","data":"warn\\n"}\n'
        '{"type":"exit","exitCode":0}\n'
    )
    assert boat_pool.parse_exec_payload(stream) == (0, "line1\n", "warn\n")
