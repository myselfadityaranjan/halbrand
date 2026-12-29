"""Cross-host parity test between Rust/Python (`_core`) and Node/WASM (`@halbrand/browser`)."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path

import halbrand as hb

ROOT = Path(__file__).resolve().parent.parent
WEST_GATE = ROOT / "tests" / "fixtures" / "west_gate"
BROWSER_PKG = ROOT / "packages" / "halbrand-browser"


def test_west_gate_python_and_wasm_hosts_are_bit_identical() -> None:
    fixture = json.loads((WEST_GATE / "events_parity.json").read_text(encoding="utf-8"))
    trial_id = fixture["trial_id"]
    observations = fixture["observations"]

    # Compute outputs via compiled Rust WASM in Node.js
    node_script = """
    const fs = require("node:fs");
    const wasm = require("./pkg-node/halbrand_wasm.js");
    const fixture = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
    const out = {};
    for (const cutoff of fixture.cutoffs_ms) {
      for (const view of fixture.views) {
        const key = `${view}@${cutoff}`;
        out[key] = JSON.parse(
          wasm.replay_and_extract_json(
            fixture.trial_id,
            JSON.stringify(fixture.observations),
            cutoff,
            view,
            undefined,
            "event_stream"
          )
        );
      }
    }
    process.stdout.write(JSON.stringify(out));
    """
    proc = subprocess.run(
        ["node", "-e", node_script, str(WEST_GATE / "events_parity.json")],
        cwd=BROWSER_PKG,
        check=True,
        capture_output=True,
        text=True,
    )
    wasm_outputs = json.loads(proc.stdout)

    # Compare every cutoff x view against Python/Rust PyO3 output
    for cutoff in fixture["cutoffs_ms"]:
        for view in fixture["views"]:
            key = f"{view}@{cutoff}"
            py_item = hb.replay_and_extract_batch(
                [{"trial_id": trial_id, "observations": observations}],
                cutoff,
                view,
            )[0]
            wasm_item = wasm_outputs[key]

            assert py_item["view"]["feature_names"] == wasm_item["view"]["feature_names"]
            assert py_item["view"]["units"] == wasm_item["view"]["units"]
            assert py_item["view"]["values"] == wasm_item["view"]["values"]
            assert py_item["view"]["validity_mask"] == wasm_item["view"]["validity_mask"]
            assert py_item["view"]["exact_key"] == wasm_item["view"]["exact_key"]
            assert py_item["view"]["state"] == wasm_item["view"]["state"]
            assert (
                py_item["replay"]["total_visible_events"]
                == wasm_item["replay"]["total_visible_events"]
            )
            assert (
                py_item["replay"]["late_excluded_events"]
                == wasm_item["replay"]["late_excluded_events"]
            )
