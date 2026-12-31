import test, { beforeEach } from "node:test";
import assert from "node:assert/strict";

import { BrowserSessionCollector, sendBatches } from "../dist/index.js";

/** As much of a page as sending needs. */
let page;
beforeEach(() => {
  page = { window: new EventTarget(), document: new EventTarget() };
  page.document.visibilityState = "visible";
  globalThis.document = page.document;
  globalThis.addEventListener = page.window.addEventListener.bind(page.window);
});

const size = (batch) => batch.events.reduce((sum, e) => sum + JSON.stringify(e).length + 1, 0);
const total = (batches) => batches.reduce((sum, batch) => sum + size(batch), 0);
const settled = () => new Promise((resolve) => setImmediate(resolve));

/** A collector with a server that answers when it is told to. */
function start(t, settings = {}) {
  t.mock.timers.enable({ apis: ["setInterval", "setTimeout"] });
  const warn = t.mock.method(console, "warn", () => {});
  const collector = new BrowserSessionCollector("t1", { streamId: "page-1", maxEvents: 5000 });
  const record = (count) => {
    for (let i = 0; i < count; i++) collector.recordClick(10);
  };
  const sent = [];
  const answers = [];
  const send = (batch) => {
    sent.push(structuredClone(batch));
    return new Promise((resolve, reject) => answers.push({ resolve, reject }));
  };
  const stop = sendBatches(collector, { send, ...settings });
  const answer = async (value) => {
    answers.shift().resolve(value);
    await settled();
  };
  const seqs = (batch) => batch.events.map((e) => e.seq);
  return { collector, record, sent, answers, answer, stop, warn, seqs };
}

/** Lets time pass on the clock of the page and for its timers. */
function clock(t) {
  let now = 0;
  t.mock.method(performance, "now", () => now);
  return async (ms) => {
    now += ms;
    t.mock.timers.tick(ms);
    await settled();
  };
}

test("every second it sends what was recorded, with what the server needs", async (t) => {
  const { record, sent, answer, seqs } = start(t);
  t.mock.timers.tick(1000);
  assert.equal(sent.length, 0);
  record(2);
  t.mock.timers.tick(999);
  assert.equal(sent.length, 0);
  const before = performance.now();
  t.mock.timers.tick(1);
  assert.deepEqual(Object.keys(sent[0]), ["trial_id", "stream_id", "sent_ms", "recorded_events", "events"]);
  assert.ok(sent[0].sent_ms >= before && sent[0].sent_ms <= performance.now());
  assert.deepEqual([sent[0].trial_id, sent[0].stream_id, sent[0].recorded_events], ["t1", "page-1", 2]);
  assert.deepEqual(seqs(sent[0]), [0, 1]);
  await answer({ ok: true });
  record(1);
  t.mock.timers.tick(1000);
  assert.deepEqual(sent.slice(1).map((batch) => [batch.recorded_events, seqs(batch)]), [[3, [2]]]);
});

test("many events go in pieces, one after the other, and each arrives once", async (t) => {
  const { record, sent, answers, answer, seqs } = start(t, { everyMs: 50 });
  record(1000);
  t.mock.timers.tick(50);
  while (answers.length > 0) {
    assert.equal(answers.length, 1);
    await answer(true);
  }
  assert.deepEqual(sent.flatMap(seqs), Array.from({ length: 1000 }, (_, i) => i));
  assert.deepEqual(new Set(sent.map((batch) => batch.recorded_events)), new Set([1000]));
  const sizes = sent.map(size);
  assert.ok(sizes.slice(0, -1).every((bytes) => bytes > 29_000), String(sizes));
  assert.ok(sizes.every((bytes) => bytes <= 30_000), String(sizes));
});

test("events that did not fit into memory are in the number of recorded ones", async (t) => {
  const { collector, record, sent, answer } = start(t);
  record(5003);
  assert.equal(collector.droppedEvents, 3);
  t.mock.timers.tick(1000);
  await answer(true);
  assert.deepEqual(sent.map((batch) => batch.recorded_events), [5003, 5003]);
});

for (const how of ["hidden", "left"]) {
  test(`when the page is ${how}, there is room for more, even beside a slow request`, (t) => {
    const { record, sent, stop, seqs } = start(t);
    record(1000);
    t.mock.timers.tick(3000);
    assert.equal(sent.length, 1);
    if (how === "left") {
      page.window.dispatchEvent(new Event("pagehide"));
    } else {
      page.document.dispatchEvent(new Event("visibilitychange"));
      assert.equal(sent.length, 1);
      page.document.visibilityState = "hidden";
      page.document.dispatchEvent(new Event("visibilitychange"));
    }
    const count = sent.length;
    const seq = sent.flatMap(seqs);
    assert.deepEqual(seq, Array.from({ length: seq.length }, (_, i) => i));
    const sizes = sent.map(size);
    assert.ok(total(sent) > 58_000 && total(sent) <= 60_000, String(sizes));
    // A request for one or two events more would not be worth it.
    assert.ok(Math.min(...sizes) > 800, String(sizes));
    // Now nothing more fits.
    page.window.dispatchEvent(new Event("pagehide"));
    assert.equal(sent.length, count);
    stop();
    assert.ok(total(sent) <= 60_000, String(total(sent)));
  });
}

test("a page that is left with little to send makes one request", (t) => {
  const { record, sent, seqs } = start(t);
  record(100);
  page.window.dispatchEvent(new Event("pagehide"));
  assert.deepEqual(sent.map((batch) => seqs(batch).length), [100]);
});

test("a page that is left uses the room that its other requests have left", async (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const warn = t.mock.method(console, "warn", () => {});
  for (const [others, least] of [[0, 58_000], [10_000, 45_000], [40_000, 15_000], [60_000, 1_000]]) {
    warn.mock.resetCalls();
    const collector = new BrowserSessionCollector("t1");
    for (let i = 0; i < 1000; i++) collector.recordClick(10);
    // As a browser does it: whatever does not fit is refused as a whole, and the rest is on its way.
    let room = 65_536 - others;
    let arrived = 0;
    const send = async (batch) => {
      const bytes = JSON.stringify(batch).length;
      if (bytes > room) throw new TypeError("Failed to fetch");
      room -= bytes;
      arrived += size(batch);
      return new Promise(() => {});
    };
    sendBatches(collector, { send });
    page.window.dispatchEvent(new Event("pagehide"));
    await settled();
    page.document.visibilityState = "hidden";
    page.document.dispatchEvent(new Event("visibilitychange"));
    await settled();
    assert.ok(arrived >= least, `${arrived} of ${65_536 - others}`);
    assert.equal(warn.mock.callCount(), others > 0 ? 1 : 0);
  }
});

test("what was not confirmed is sent again, less and less often", async (t) => {
  const { record, sent, answers, answer, warn, seqs } = start(t);
  record(1);
  const failures = [{ ok: false }, false, new TypeError("no connection"), { ok: false }];
  let expected = 0;
  // Each new wait counts from the attempt after the failure.
  for (const [i, wait] of [1000, 1000, 2000, 4000, 8000, 10000, 10000, 10000, 10000].entries()) {
    t.mock.timers.tick(wait - 1);
    assert.equal(sent.length, expected);
    t.mock.timers.tick(1);
    assert.equal(sent.length, ++expected);
    const failure = failures[i % failures.length];
    if (failure instanceof Error) {
      answers.shift().reject(failure);
      await settled();
    } else {
      await answer(failure);
    }
  }
  assert.deepEqual(sent.map(seqs), sent.map(() => [0]));
  assert.ok(sent.at(-1).sent_ms > sent[0].sent_ms);
  assert.deepEqual(warn.mock.calls.map((call) => call.arguments[1].message), [
    "the server did not say that it has stored them",
  ]);

  // Leaving does not wait, and one success brings back the usual pace.
  page.window.dispatchEvent(new Event("pagehide"));
  assert.equal(sent.length, expected + 1);
  await answer(true);
  record(1);
  t.mock.timers.tick(1000);
  assert.deepEqual(seqs(sent.at(-1)), [1]);
});

test("when the browser is online again, it sends at once and at the usual pace", async (t) => {
  const { record, sent, answer, seqs } = start(t);
  record(1);
  for (const wait of [1000, 1000, 2000, 4000]) {
    t.mock.timers.tick(wait);
    await answer(false);
  }
  // The next attempt would come after eight seconds.
  page.window.dispatchEvent(new Event("online"));
  assert.equal(sent.length, 5);
  await answer(true);
  record(1);
  t.mock.timers.tick(1000);
  assert.deepEqual(sent.map(seqs), [[0], [0], [0], [0], [0], [1]]);
});

test("a pace slower than once in ten seconds stays as it is when a request fails", async (t) => {
  const { record, sent, answer } = start(t, { everyMs: 100_000 });
  record(1);
  for (let i = 1; i <= 4; i++) {
    t.mock.timers.tick(99_999);
    assert.equal(sent.length, i - 1);
    t.mock.timers.tick(1);
    assert.equal(sent.length, i);
    await answer(false);
  }
});

test("events come back in the order in which they were recorded", async (t) => {
  const { record, answer, stop } = start(t);
  const pass = clock(t);
  for (let i = 0; i < 3; i++) {
    record(2);
    t.mock.timers.tick(1000);
  }
  await answer(false);
  await answer(false);
  await answer(false);
  const left = stop();
  await pass(10_000);
  await answer(false);
  assert.deepEqual((await left).map((e) => e.seq), [0, 1, 2, 3, 4, 5]);
});

test("a lost request loses no event, whatever is recorded meanwhile", async (t) => {
  const { record, sent, answer, seqs } = start(t);
  record(500);
  t.mock.timers.tick(1000);
  record(500);
  await answer(false);
  const confirmed = new Set();
  t.mock.timers.tick(1000);
  for (let i = 1; i < sent.length; i++) {
    for (const seq of seqs(sent[i])) confirmed.add(seq);
    await answer({ ok: true });
  }
  assert.equal(confirmed.size, 1000);
});

test("an answer that says nothing is a failure that is explained", async (t) => {
  const { record, sent, answer, warn } = start(t);
  record(1);
  for (const [i, nothing] of [undefined, null, {}, "yes", 1].entries()) {
    page.window.dispatchEvent(new Event("pagehide"));
    assert.equal(sent.length, i + 1);
    await answer(nothing);
  }
  const [[text, error]] = warn.mock.calls.map((call) => call.arguments);
  assert.equal(text, "Halbrand could not send events, and tries again:");
  assert.equal(error.message, "send() must return the answer of fetch(), or true or false");
});

test("stopping sends the rest, and gives back what was not confirmed", async (t) => {
  const { collector, record, sent, answers, answer, stop, seqs } = start(t);
  const pass = clock(t);
  record(300);
  t.mock.timers.tick(1000);
  const unconfirmed = stop();
  // It does not wait for the answer to the first batch.
  assert.equal(sent.length, 2);
  await answer(true);
  await answer(true);
  record(1);
  await pass(9000);
  await answer(false);
  await pass(1000);
  // It tries once more, now with the event that was recorded last.
  assert.deepEqual(seqs(sent[3]), [...seqs(sent[2]), 300]);
  await answer(false);
  assert.equal(answers.length, 0);
  const arrived = [...seqs(sent[0]), ...seqs(sent[1])];
  const left = (await unconfirmed).map((e) => e.seq);
  assert.deepEqual([...arrived, ...left], Array.from({ length: 301 }, (_, i) => i));

  // Nothing listens any more.
  record(1);
  t.mock.timers.tick(100_000);
  page.window.dispatchEvent(new Event("pagehide"));
  page.document.visibilityState = "hidden";
  page.document.dispatchEvent(new Event("visibilitychange"));
  assert.equal(sent.length, 4);
  assert.equal(collector.takeBatch().length, 1);
});

test("stopping tries again for ten seconds, less and less often", async (t) => {
  const { record, sent, answer, stop, seqs } = start(t);
  const pass = clock(t);
  record(3);
  let left;
  stop().then((events) => (left = events));
  await settled();
  // The last pause would be 8 seconds, but only 3 are left.
  for (const [attempts, wait] of [[1, 1000], [2, 2000], [3, 4000], [4, 3000]]) {
    await answer(false);
    await pass(wait - 1);
    assert.equal(sent.length, attempts);
    await pass(1);
    assert.equal(sent.length, attempts + 1);
  }
  assert.equal(left, undefined);
  await answer(false);
  assert.deepEqual(left.map((e) => e.seq), [0, 1, 2]);
  assert.deepEqual(sent.map(seqs), sent.map(() => [0, 1, 2]));
  assert.deepEqual(sent.map((batch) => batch.sent_ms), [0, 1000, 3000, 7000, 10_000]);
});

/** Lets time pass until something is done, and says how long that took. */
async function duration(pass, promise) {
  const started = performance.now();
  let done = false;
  promise.then(() => (done = true));
  while (!done) await pass(100);
  return performance.now() - started;
}

test("each time that the server stores something, stopping has ten seconds again", async (t) => {
  const pass = clock(t);
  const stored = [];
  let requests = 0;
  // It refuses for 7 seconds, stores for more than 10 seconds, and refuses again.
  const send = async (batch) => {
    await new Promise((resolve) => setTimeout(resolve, 300));
    requests += 1;
    if (requests <= 3 || (requests > 40 && requests <= 43)) return false;
    stored.push(...batch.events.map((e) => e.seq));
    return true;
  };
  const { record, stop } = start(t, { send });
  record(5000);
  const unconfirmed = stop();
  const took = await duration(pass, unconfirmed);
  assert.ok(took > 25_000, String(took));
  assert.deepEqual(await unconfirmed, []);
  assert.deepEqual(stored, Array.from({ length: 5000 }, (_, i) => i));
});

for (const [hiddenAt, end] of [[Infinity, 10_000], [9000, 19_000]]) {
  test(`a server never answers, and the page is hidden after ${hiddenAt} ms: stopping ends`, async (t) => {
    const pass = clock(t);
    // As the README has it: a request ends by itself after ten seconds.
    const send = () => new Promise((_, reject) => setTimeout(reject, 10_000, new Error("timeout")));
    const { record, stop } = start(t, { send });
    record(400);
    await pass(1000);
    await pass(5000);
    setTimeout(() => {
      page.document.visibilityState = "hidden";
      page.document.dispatchEvent(new Event("visibilitychange"));
    }, hiddenAt);
    const unconfirmed = stop();
    assert.equal(await duration(pass, unconfirmed), end);
    assert.deepEqual((await unconfirmed).map((e) => e.seq), Array.from({ length: 400 }, (_, i) => i));
  });
}

test("stopping again goes on trying", async (t) => {
  const { collector, record, sent, answers, answer, stop, seqs } = start(t);
  const pass = clock(t);
  record(400);
  const first = stop();
  await settled();
  await pass(10_000);
  await answer(false);
  const left = await first;
  assert.deepEqual([left.length, collector.takeBatch().length], [400, 0]);
  // They are the caller's now, who can do with the list what they like.
  left.length = 0;
  const second = stop();
  await settled();
  while (answers.length > 0) await answer(true);
  assert.deepEqual(await second, []);
  const arrived = sent.slice(1).flatMap(seqs);
  assert.deepEqual(arrived, Array.from({ length: 400 }, (_, i) => i));
  assert.deepEqual(await stop(), []);
});

test("a page that is left while it stops sending uses the room of a closing page", async (t) => {
  const { record, sent, answers, answer, stop } = start(t);
  const pass = clock(t);
  record(1000);
  const leave = () => {
    sent.length = 0;
    page.window.dispatchEvent(new Event("pagehide"));
    return total(sent);
  };
  // The same when it is called again.
  for (let call = 1; call <= 2; call++) {
    const unconfirmed = stop();
    await answer(false);
    const bytes = leave();
    assert.ok(bytes > 58_000 && bytes <= 60_000, `${bytes} in call ${call}`);
    await pass(10_000);
    while (answers.length > 0) await answer(false);
    assert.equal((await unconfirmed).length, 1000);
    assert.equal(leave(), 0);
  }
});

test("a send function that fails at once is a failure like any other", async (t) => {
  t.mock.method(console, "warn", () => {});
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const pass = clock(t);
  const collector = new BrowserSessionCollector("t1");
  collector.recordClick(1);
  for (let i = 1; i < 1000; i++) collector.recordClick(1);
  const send = () => {
    throw new Error("broken");
  };
  const left = sendBatches(collector, { send })();
  await settled();
  await pass(10_000);
  assert.deepEqual((await left).map((e) => e.seq), Array.from({ length: 1000 }, (_, i) => i));
});

test("settings that cannot work are refused", () => {
  const collector = new BrowserSessionCollector("t1");
  const send = () => true;
  const start = (settings) => () => sendBatches(collector, settings);
  assert.throws(start(), { message: "the settings of sendBatches must be an object with any of: send, everyMs" });
  assert.throws(start({}), { message: "send must be a function" });
  assert.throws(start({ send, every: 5 }), {
    message: "sendBatches was given an unknown setting; it knows only: send, everyMs",
  });
  assert.throws(() => sendBatches("trial-01", { send }), {
    name: "TypeError",
    message: 'the first argument of sendBatches must be a collector: new BrowserSessionCollector("trial-01")',
  });
  // A timer cannot wait longer than this, and would not wait at all.
  const longest = 2 ** 31 - 1;
  for (const bad of [0, -1, 1.5, NaN, "5", Infinity, longest + 1]) {
    const message = /^RangeError: everyMs must be a whole number from 1 to 2147483647 \(got /;
    assert.throws(start({ send, everyMs: bad }), message);
  }
  delete globalThis.document;
  assert.throws(start({ send }), /sendBatches\(\) works on a page; elsewhere, call takeBatch\(\)/);
});
