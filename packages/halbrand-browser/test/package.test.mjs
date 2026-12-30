import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { fileURLToPath } from "node:url";

import {
  BrowserSessionCollector,
  HalbrandBrowserEngine,
  toServerClock,
} from "../dist/index.js";

const root = fileURLToPath(new URL("..", import.meta.url));
const wasmFile = new URL("../pkg/halbrand_wasm_bg.wasm", import.meta.url);

test("the package holds the engine once, and no tests", () => {
  const npm = process.platform === "win32" ? "npm.cmd" : "npm";
  const raw = execFileSync(npm, ["pack", "--dry-run", "--json", "--ignore-scripts"], {
    cwd: root,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
  });
  const files = JSON.parse(raw)[0].files.map((f) => f.path).sort();
  assert.deepEqual(files, [
    "README.md",
    "dist/index.d.ts",
    "dist/index.js",
    "package.json",
    "pkg/halbrand_wasm.d.ts",
    "pkg/halbrand_wasm.js",
    "pkg/halbrand_wasm_bg.wasm",
    "pkg/halbrand_wasm_bg.wasm.d.ts",
  ]);
});

test("the engine loads its own WebAssembly", async () => {
  const engine = await HalbrandBrowserEngine.load(fs.readFileSync(wasmFile));
  const { version } = JSON.parse(fs.readFileSync(new URL("../package.json", import.meta.url)));
  assert.equal(engine.version(), version);
});

test("recorded times are marked as device time until a server converts them", () => {
  const collector = new BrowserSessionCollector("t1", { actions: ["click", "navigate"] });
  collector.recordAction("click", 100);
  collector.recordScroll(240, 130);
  collector.recordPointerDelta(3, 4, 150);
  const onDevice = collector.snapshot();
  assert.deepEqual([...new Set(onDevice.map((e) => e.clock_domain))], ["device_monotonic"]);

  const onServer = toServerClock(onDevice, { deviceOffsetMs: 1000, receivedMs: 1140 });
  assert.deepEqual([...new Set(onServer.map((e) => e.clock_domain))], ["mapped_cross_clock"]);
  // The third event cannot have happened after the server received it.
  assert.deepEqual(onServer.map((e) => e.occurred_ms), [1100, 1130, 1140]);
  assert.deepEqual(onServer.map((e) => e.available_ms), [1140, 1140, 1140]);
  assert.equal(onDevice[0].occurred_ms, 100);
  assert.throws(
    () => toServerClock(onServer, { deviceOffsetMs: 0, receivedMs: 2000 }),
    /device_monotonic/
  );
});

test("only listed actions can be recorded, so no page content slips in", () => {
  const collector = new BrowserSessionCollector("t1", { actions: ["click"] });
  assert.throws(() => collector.recordAction("my password is hunter2", 5), /not in the list/);
  assert.equal(collector.snapshot().length, 0);
});

test("scrolling reaches the scroll view", async () => {
  const engine = await HalbrandBrowserEngine.load(fs.readFileSync(wasmFile));
  const collector = new BrowserSessionCollector("t1");
  for (const [i, dy] of [120, 120, -60, 120].entries()) collector.recordScroll(dy, 100 * (i + 1));
  const { view } = engine.replayAndExtract("t1", collector.snapshot(), 1000, "scroll_v1");
  assert.equal(view.state, "issued");
});
