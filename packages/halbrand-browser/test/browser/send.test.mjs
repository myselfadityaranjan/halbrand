import test, { after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

import { examples, exampleServer } from "../readme.mjs";
import { startChrome } from "./chrome.mjs";
import { startSite } from "./site.mjs";

/**
 * What the server does with the batches of each stream. The last ones of a page can arrive in the
 * next test.
 */
const servers = new Map();
const arrivals = [];
const chrome = await startChrome();
const site = await startSite((batch, request) => {
  if (request.url === "/other") return undefined;
  assert.equal(request.url, "/events");
  const status = servers.get(batch.stream_id)(batch, request);
  for (const { enough, resolve } of arrivals) if (enough()) resolve();
  return status;
});
after(async () => {
  await chrome.close();
  site.close();
});

/** Waits for a batch after which this is true. */
function until(enough) {
  if (enough()) return undefined;
  return new Promise((resolve, reject) => {
    arrivals.push({ enough, resolve });
    setTimeout(reject, 60_000, new Error("too few events arrived")).unref();
  });
}

const [START, STOP] = examples("1. Record a page and send it");
const PAGE = `${START}
  Object.assign(window, { collector, stopRecording, stopSending });`;
const CLICKS = `for (let i = 0; i < count; i++) collector.recordClick(performance.now());`;

/** `refuse` gets a request before the server does. If it returns a status, the server never sees it. */
async function open(name, script = PAGE, refuse = () => undefined) {
  const batches = [];
  const server = await exampleServer();
  const tab = await chrome.open(site.page(name, script, `<button style="height: 40px">Button</button>`));
  await tab.until("window.ready");
  servers.set(await tab.run("collector.streamId"), (batch, request) => {
    const refused = refuse(request);
    if (refused !== undefined) return refused;
    server.store(batch);
    batches.push(batch);
    return undefined;
  });
  const arrived = () => batches.reduce((sum, batch) => sum + batch.events.length, 0);
  return { tab, server, batches, arrived };
}

test("the README's page and server record, send, convert and count", async () => {
  const started = Date.now();
  const { tab, server, arrived } = await open("readme");
  for (const type of ["mousePressed", "mouseReleased"]) {
    await tab.send("Input.dispatchMouseEvent", { type, x: 10, y: 10, button: "left", clickCount: 1 });
  }
  await tab.send("Input.dispatchKeyEvent", { type: "keyDown", key: "a", text: "a" });
  await until(() => arrived() === 2);
  // Leaving sends what the timer has not sent yet.
  await tab.run("collector.recordKeyPress(performance.now())");
  await tab.visit(site.elsewhere);
  await until(() => arrived() === 3);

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
  test(`${count} events at once, and the page is left: what does not arrive is counted`, async () => {
    const { tab, server, batches, arrived } = await open(`leave-${count}`);
    await tab.run(`{ const count = ${count}; ${CLICKS} location = "/elsewhere"; }`);
    await tab.until("document.title === 'elsewhere'");
    // As many as the browser allows.
    await until(() => arrived() >= Math.min(count, 220));
    const { observations, lost } = server.result();
    assert.equal(observations.length + lost, count);
    assert.equal(batches.length > 0, count > 0);
  });

  test(`${count} events, and the page stays open for them: all arrive`, async () => {
    const { tab, server, batches, arrived } = await open(`stay-${count}`);
    await tab.run(`{ const count = ${count}; ${CLICKS} }`);
    await until(() => arrived() === count);
    await tab.visit(site.elsewhere);
    const { observations, lost } = server.result();
    assert.deepEqual([observations.length, lost], [count, 0]);
    assert.equal(batches.length > 0, count > 0);
  });
}

for (const [bytes, least] of [[10_000, 150], [58_000, 1]]) {
  test(`the page itself sends ${bytes} bytes when it is left: the rest of the room is used`, async () => {
    const other = `addEventListener("pagehide", () =>
      navigator.sendBeacon("/other", JSON.stringify("x".repeat(${bytes}))));`;
    const { tab, server, arrived } = await open(`other-${bytes}`, `${other}\n${PAGE}`);
    await tab.run(`{ const count = 250; ${CLICKS} location = "/elsewhere"; }`);
    await tab.until("document.title === 'elsewhere'");
    await until(() => arrived() >= least);
    const { observations, lost } = server.result();
    assert.equal(observations.length + lost, 250);
  });
}

test("the address of the page is sent to nobody", async () => {
  const headers = [];
  const { tab, arrived } = await open("address", PAGE, (request) => void headers.push(request.headers));
  // As a page does that changes its address without loading again.
  await tab.run(`history.pushState({}, "", "/step-2?token=secret")`);
  await tab.run("collector.recordClick(performance.now())");
  await until(() => arrived() === 1);
  assert.equal(headers.length, 1);
  assert.doesNotMatch(JSON.stringify(headers), /step-2|secret/);
  // Servers compare one of these with their own name, to refuse what other sites send.
  assert.equal(headers[0].origin, `http://${headers[0].host}`);
  assert.equal(headers[0].referer, `http://${headers[0].host}/`);
});

for (const status of [302, 307]) {
  test(`a page that answers after a redirect with ${status} has not stored anything`, async () => {
    let redirects = 2;
    const refuse = () => (redirects-- > 0 ? status : undefined);
    const { tab, server, arrived } = await open(`redirect-${status}`, PAGE, refuse);
    await tab.run(`{ const count = 30; ${CLICKS} }`);
    await until(() => arrived() === 30);
    assert.equal(server.result().lost, 0);
  });
}

/** A page whose clock jumps to the end of each pause, and where the user always answers this. */
const impatient = (answer) => `const [pause, now] = [setTimeout, performance.now.bind(performance)];
  let skipped = 0;
  performance.now = () => now() + skipped;
  window.setTimeout = (next, ms) => pause(() => next(skipped += ms));
  window.questions = 0;
  window.confirm = () => (questions += 1) && ${answer};
  ${PAGE}`;

/** Such a page looks as if it had been open for long. So for the next server, the trial began 30 s ago. */
function beginEarlier(t) {
  const start = Date.now() - 30_000;
  t.mock.method(Date, "now", () => start, { times: 1 });
}

test("the user can go on trying until the server is back", async (t) => {
  beginEarlier(t);
  // Two whole ends have ten attempts.
  let refusals = 11;
  const refuse = () => (refusals-- > 0 ? 503 : undefined);
  const { tab, server } = await open("again", impatient(true), refuse);
  const left = await tab.run(`(async () => {
    const count = 400;
    ${CLICKS}
    ${STOP}
    return unconfirmed.length;
  })()`);
  assert.deepEqual([left, await tab.run("questions")], [0, 2]);
  const { lost, table } = server.result();
  assert.deepEqual([lost, table.rows[0].values], [0, [400, 0, 400]]);
});

test("the user can leave the page while it goes on trying", async (t) => {
  beginEarlier(t);
  // The first end has five attempts. After the question, the pauses are as long as they really are.
  let refusals = 6;
  const refuse = () => (refusals-- > 0 ? 503 : undefined);
  const script = impatient("(window.setTimeout = pause)");
  const { tab, server, arrived } = await open("leave-again", script, refuse);
  // Without `void`, this would wait until the end.
  await tab.run(`{ const count = 80; ${CLICKS} void (async () => { ${STOP} })(); }`);
  const refused = `performance.getEntriesByType("resource").filter((e) => e.responseStatus === 503)`;
  await tab.until(`${refused}.length === 6`);
  await tab.visit(site.elsewhere);
  await until(() => arrived() === 80);
  assert.equal(server.result().lost, 0);
});

test("a server that never answers does not keep the page waiting", async () => {
  const script = `const [request, { timeout }] = [fetch, AbortSignal];
    window.asked = new Set();
    AbortSignal.timeout = (ms) => asked.add(ms) && timeout.call(AbortSignal, 200);
    window.fetch = (url, settings) => asked.add(settings.keepalive) && request(url, settings);
    ${impatient(false)}`;
  const { tab } = await open("silent", script, () => new Promise(() => {}));
  await tab.run(`{ const count = 10; ${CLICKS} }`);
  const left = await tab.run(`(async () => { ${STOP} return unconfirmed.map((e) => e.seq); })()`);
  assert.deepEqual(left, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
  assert.deepEqual(await tab.run("[...asked]"), [10_000, true]);
});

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
