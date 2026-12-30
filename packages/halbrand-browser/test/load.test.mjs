import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

import { HalbrandBrowserEngine } from "../dist/index.js";

const wasm = new URL("../pkg/halbrand_wasm_bg.wasm", import.meta.url);

test("without a source, the engine fetches the file next to its JavaScript", async (t) => {
  const warn = t.mock.method(console, "warn", () => {});
  const fetch = t.mock.method(globalThis, "fetch", async () => {
    const headers = { "content-type": "application/wasm" };
    return new Response(fs.readFileSync(wasm), { headers });
  });
  const engine = await HalbrandBrowserEngine.load();
  assert.equal(engine.descriptorForView("counts_v1").name, "counts_v1");
  assert.deepEqual(fetch.mock.calls.map((call) => String(call.arguments[0])), [wasm.href]);
  assert.equal(warn.mock.callCount(), 0);
});
