import test, { after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

import { examples, exampleServer } from "../readme.mjs";
import { startChrome } from "./chrome.mjs";
import { startSite } from "./site.mjs";

let receive;
const arrivals = [];
const chrome = await startChrome();
const site = await startSite((batch, path) => {
  assert.equal(path, "/events");
  receive(batch);
  for (const { enough, resolve } of arrivals) if (enough()) resolve();
});
after(async () => {
  await chrome.close();
  site.close();
});

/** Waits for a batch after which this is true. */
function until(enough) {
  if (enough()) return undefined;
  return new Promise((resolve) => arrivals.push({ enough, resolve }));
}

const [START, STOP] = examples("1. Record a page and send it");
const PAGE = `${START}
  Object.assign(window, { collector, stopRecording, stopSending });`;
const CLICKS = `for (let i = 0; i < count; i++) collector.recordClick(performance.now());`;

async function open(name, script = PAGE) {
  const batches = [];
  const server = await exampleServer();
  receive = (batch) => {
    server.store(batch);
    batches.push(batch);
  };
  const tab = await chrome.open(site.page(name, script, `<button style="height: 40px">Button</button>`));
  await tab.until("window.ready");
  return { tab, server, batches };
}

test("the README's page and server record, send, convert and count", async () => {
  const started = Date.now();
  const { tab, server, batches } = await open("readme");
  for (const type of ["mousePressed", "mouseReleased"]) {
    await tab.send("Input.dispatchMouseEvent", { type, x: 10, y: 10, button: "left", clickCount: 1 });
  }
  await tab.send("Input.dispatchKeyEvent", { type: "keyDown", key: "a", text: "a" });
  await until(() => batches.flatMap((b) => b.events).length === 2);
  // Leaving sends what the timer has not sent yet.
  await tab.run("collector.recordKeyPress(performance.now())");
  await tab.visit(site.elsewhere);
  await until(() => batches.flatMap((b) => b.events).length === 3);

  const { observations, lost, table } = server.result();
  assert.equal(lost, 0);
  assert.deepEqual(table.feature_names, ["count_click", "count_key_press", "total_observed_events"]);
  assert.deepEqual(table.rows[0].values, [1, 2, 3]);
  const took = Date.now() - started;
  for (const event of observations) {
    assert.equal(event.clock_domain, "mapped_cross_clock");
    assert.ok(event.occurred_ms >= 0 && event.occurred_ms <= event.available_ms);
    assert.ok(event.available_ms <= took);
  }
});

test("when the trial ends on an open page, everything has arrived", async () => {
  const { tab, server } = await open("stop");
  await tab.run(`{ const count = 2000; ${CLICKS} }`);
  const left = await tab.run(`(async () => { ${STOP} return unconfirmed.length; })()`);
  assert.equal(left, 0);
  const { lost, table } = server.result();
  assert.deepEqual([lost, table.rows[0].values], [0, [2000, 0, 2000]]);
});

for (const count of [0, 200, 250, 20_000]) {
  test(`${count} events at once, and the page is left: what does not arrive is counted`, async (t) => {
    const { tab, server, batches } = await open(`leave-${count}`);
    await tab.run(`{ const count = ${count}; ${CLICKS} location = "/elsewhere"; }`);
    await tab.until("document.title === 'elsewhere'");
    if (count === 0) {
      assert.equal(batches.length, 0);
      return;
    }
    await until(() => batches.length > 0);
    const { observations, lost } = server.result();
    t.diagnostic(`${observations.length} arrived, ${lost} lost and counted`);
    assert.equal(observations.length + lost, count);
    if (count <= 200) assert.equal(lost, 0);
    // As many as the browser allows.
    else assert.ok(observations.length > 200, String(observations.length));
  });

  test(`${count} events, and the page stays open for them: all arrive`, async () => {
    const { tab, server, batches } = await open(`stay-${count}`);
    await tab.run(`{ const count = ${count}; ${CLICKS} }`);
    if (count > 0) await until(() => server.result().observations.length === count);
    await tab.visit(site.elsewhere);
    if (count === 0) assert.equal(batches.length, 0);
    else assert.equal(server.result().lost, 0);
  });
}

test("the engine needs one word in a Content Security Policy, and says so", async () => {
  const load = `
    import { HalbrandBrowserEngine } from "@halbrand/browser";
    window.result = await HalbrandBrowserEngine.load().then((e) => e.version(), (e) => e.message);`;
  const policy = (more) => ({ "content-security-policy": `script-src 'self' 'unsafe-inline'${more}` });
  const result = async (name, headers) => {
    const tab = await chrome.open(site.page(name, load, "", headers));
    await tab.until("window.ready");
    return tab.run("result");
  };
  const { version } = JSON.parse(fs.readFileSync(new URL("../../package.json", import.meta.url)));
  assert.equal(await result("open", {}), version);
  assert.equal(await result("allowed", policy(" 'wasm-unsafe-eval'")), version);
  assert.equal(
    await result("forbidden", policy("")),
    "the Content Security Policy of this page forbids WebAssembly; add 'wasm-unsafe-eval' to its script-src"
  );
});
