import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

import { HalbrandBrowserEngine, BrowserSessionCollector } from "../dist/index.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const wasm = require("../pkg-node/halbrand_wasm.js");

const fixturesDir = path.resolve(__dirname, "../../../tests/fixtures/west_gate");

test("west_gate WASM engine verifies schema compatibility and rejects column swap", () => {
  const engine = new HalbrandBrowserEngine(wasm);
  assert.equal(engine.version(), "0.1.0");

  const compat = JSON.parse(
    fs.readFileSync(path.join(fixturesDir, "schema_compat.json"), "utf8")
  );
  assert.equal(
    engine.verifyBundleCompatibility(compat.expected, compat.valid_actual),
    true
  );
  assert.throws(
    () => engine.verifyBundleCompatibility(compat.expected, compat.swapped_columns_actual),
    /column order mismatch/
  );
});

test("west_gate WASM extraction respects two-clock cutoffs and summary_only guards", () => {
  const engine = new HalbrandBrowserEngine(wasm);
  const fixture = JSON.parse(
    fs.readFileSync(path.join(fixturesDir, "events_parity.json"), "utf8")
  );

  // At 450 ms only seq 0 (read, available_ms=200) is visible; seq 1 (occurred 380, avail 550) excluded
  const early = engine.replayAndExtract(
    fixture.trial_id,
    fixture.observations,
    450,
    "counts_bit_v1"
  );
  assert.equal(early.replay.total_visible_events, 1);
  assert.equal(early.replay.late_excluded_events, 2);
  assert.equal(early.view.validity_mask.at(-1), false);

  // At 800 ms all 3 events visible; order_v1 finds open->read = 1
  const lateOrder = engine.replayAndExtract(
    fixture.trial_id,
    fixture.observations,
    800,
    "order_v1"
  );
  const idx = lateOrder.view.feature_names.indexOf("trans_open_to_read");
  assert.equal(lateOrder.view.values[idx], 1);

  // Summary-only source rejects order_v1 (Blueprint Fault 04)
  assert.throws(
    () =>
      engine.replayAndExtract(fixture.trial_id, fixture.observations, 800, "order_v1", {
        sourceGranularity: "summary_only",
      }),
    /summary_only/
  );
});

test("BrowserSessionCollector records content-free pointer deltas and privacy boundaries", () => {
  const engine = new HalbrandBrowserEngine(wasm);
  const collector = new BrowserSessionCollector("browser-trial-01");
  collector.recordPointerDelta(3, 0, 100, 110);
  collector.recordPointerDelta(0, 4, 150, 160);
  collector.recordPrivacyBoundary();
  collector.recordAction("read", 200, 210);

  const res = engine.replayAndExtract(
    "browser-trial-01",
    collector.snapshot(),
    500,
    "pointer_v1"
  );
  assert.equal(res.view.state, "issued");
  assert.ok(Math.abs(res.view.values[0] - 5 / 7) < 1e-9);
});
