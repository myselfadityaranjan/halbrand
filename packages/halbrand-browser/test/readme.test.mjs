import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

import { BrowserSessionCollector, HalbrandBrowserEngine } from "../dist/index.js";
import { examples, exampleServer, readme, run } from "./readme.mjs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");
const manifest = JSON.parse(read("../package.json"));

const batch = (collector, events = collector.takeBatch()) => ({
  trial_id: "trial-01",
  stream_id: collector.streamId,
  sent_ms: performance.now(),
  recorded_events: collector.recordedEvents,
  events,
});

test("the server example stores the first copy, and counts what is missing", async () => {
  const server = await exampleServer();
  const pages = ["page-1", "page-2"].map(
    (streamId) => new BrowserSessionCollector("trial-01", { streamId, maxEvents: 3 })
  );
  const [first, second] = pages;
  first.recordClick(performance.now());
  first.recordKeyPress(performance.now());
  const sent = batch(first);
  server.store(sent);
  // The answer was lost, so the page sends the same events again.
  server.store({ ...sent, sent_ms: performance.now() });
  first.recordClick(performance.now());
  first.takeBatch(); // never arrives
  first.recordClick(performance.now());
  server.store(batch(first));
  server.store({ ...sent, events: [] });
  // Two of these five did not fit into memory.
  for (let i = 0; i < 5; i++) second.recordClick(performance.now());
  server.store(batch(second));

  const { observations, lost, table } = server.result();
  assert.deepEqual(observations.map((e) => `${e.stream_id} ${e.seq}`), [
    "page-1 0", "page-1 1", "page-1 3", "page-2 0", "page-2 1", "page-2 2",
  ]);
  assert.equal(lost, 3);
  assert.deepEqual(table.rows[0].values, [5, 1, 6]);
});

test("a trial in which nobody did what is counted has zeros", async () => {
  const server = await exampleServer();
  const page = new BrowserSessionCollector("trial-01", { streamId: "page-1" });
  page.recordScroll(200, performance.now());
  server.store(batch(page));
  const { lost, table } = server.result();
  assert.deepEqual([lost, table.rows[0].values], [0, [0, 0, 1]]);
});

test("a batch that the server example refuses is counted as lost, and newer ones are stored", async (t) => {
  const { mock } = t.mock.method(console, "error", () => {});
  const server = await exampleServer();
  const page = new BrowserSessionCollector("trial-01", { streamId: "page-1" });
  page.recordClick(0);
  // The page was opened long before the trial began.
  server.store({ ...batch(page), sent_ms: 60_000 });
  assert.match(mock.calls[0].arguments[0].message, /before the start of the trial/);
  assert.equal(server.result().lost, 1);
  page.recordClick(performance.now());
  server.store(batch(page));
  const { observations, lost } = server.result();
  assert.deepEqual([observations.map((e) => e.seq), lost], [[1], 1]);
});

test("the example with an action of one's own takes the time of the click", async () => {
  const [, , example] = examples("1. Record a page and send it");
  const code = `import { BrowserSessionCollector } from "@halbrand/browser";
    const button = new EventTarget();
    ${example}
    export { button, collector };`;
  const { button, collector } = await run(code);
  const click = new Event("click");
  // The page is busy, and only gets to it later.
  await new Promise((resolve) => setTimeout(resolve, 20));
  button.dispatchEvent(click);
  const recorded = collector.snapshot().map((e) => [e.event_kind, e.occurred_ms]);
  assert.deepEqual(recorded, [["add_to_cart", Math.round(click.timeStamp)]]);
});

test("no example is left out by the tests", () => {
  // Three to record, one to receive, one to extract, and one for a bundler.
  assert.equal(readme.match(/^ *```js$/gm).length, 6);
  const [bundler] = examples("If load() fails");
  assert.match(bundler, /^ *import wasm from "@halbrand\/browser\/halbrand_wasm_bg.wasm";$/m);
});

test("the documentation sends in the same way, and tells a page without a bundler the same", () => {
  const [sending] = readme.match(/^const stopSending = .*?^}\);$/ms);
  const [map] = readme.match(/^```html$.*?^```$/ms);
  assert.ok(map.includes(`"/node_modules/${manifest.name}/${manifest.main.slice(2)}"`), map);
  for (const code of [sending, map]) assert.ok(read("../../../docs/browser.md").includes(code), code);
});

test("errors point to a heading that the README has", async () => {
  await assert.rejects(HalbrandBrowserEngine.load("nowhere:"), (error) => {
    const [, heading] = error.message.match(/README .* under '(.+)'$/);
    assert.ok(readme.includes(`\n## ${heading}\n`), heading);
    return true;
  });
});

test("the versions in the README are the real ones", () => {
  assert.ok(readme.includes(`halbrand-browser-${manifest.version}.tgz`));
  const [, bindgen] = read("../../../Cargo.lock").match(/name = "wasm-bindgen"\nversion = "(.+)"/);
  assert.ok(readme.includes(`\`wasm-bindgen-cli\` ${bindgen}`), bindgen);
  assert.equal(manifest.engines.node, "^20.16.0 || >=22.3.0");
  assert.ok(readme.includes("Node.js (20.16, or 22.3 and newer)"));
});
