import test from "node:test";
import assert from "node:assert/strict";

import { BrowserSessionCollector, DEFAULT_ACTIONS } from "../dist/index.js";

const clicks = (options = {}) => new BrowserSessionCollector("t1", { actions: ["click"], ...options });

test("events carry the device's time, and only names, movement and times", () => {
  const collector = clicks({ streamId: "page-1" });
  collector.recordAction("click", 100.4);
  collector.recordPointerDelta(3, -4.5, 150, "touch");
  collector.recordPrivacyBoundary();
  collector.recordScroll(240, 130.5, "mouse_keyboard");
  collector.recordClick(200, "pen");
  collector.recordPrivacyBoundary();
  collector.recordKeyPress(210, "programmatic", true);
  collector.recordKeyPress(220);

  const common = {
    trial_id: "t1",
    stream_id: "page-1",
    clock_domain: "device_monotonic",
    quality_flags: [],
    revision: 1,
  };
  const [mouse, unknown] = ["mouse_keyboard", "unknown"];
  const flags = ["privacy_boundary", "composition_span"];
  assert.deepEqual(collector.snapshot(), [
    { ...common, seq: 0, event_kind: "click", occurred_ms: 100, available_ms: 100, unit: "count", segment_id: 0, input_mode: unknown },
    { ...common, seq: 1, event_kind: "pointer_move", occurred_ms: 150, available_ms: 150, unit: "pixels", dx: 3, dy: -4.5, segment_id: 0, input_mode: "touch" },
    { ...common, seq: 2, event_kind: "scroll", occurred_ms: 131, available_ms: 131, unit: "scroll_delta", value: 240, segment_id: 1, quality_flags: ["privacy_boundary"], input_mode: mouse },
    { ...common, seq: 3, event_kind: "click", occurred_ms: 200, available_ms: 200, unit: "count", segment_id: 1, input_mode: "pen" },
    { ...common, seq: 4, event_kind: "key_press", occurred_ms: 210, available_ms: 210, unit: "count", segment_id: 2, quality_flags: flags, input_mode: "programmatic" },
    { ...common, seq: 5, event_kind: "key_press", occurred_ms: 220, available_ms: 220, unit: "count", segment_id: 2, input_mode: unknown },
  ]);
});

test("every privacy boundary starts a new segment, and marks only the next event", () => {
  const collector = clicks();
  for (let at = 0; at < 6; at += 2) {
    collector.recordPrivacyBoundary();
    collector.recordAction("click", at);
    collector.recordAction("click", at + 1);
  }
  const events = collector.snapshot();
  assert.deepEqual(events.map((e) => e.segment_id), [1, 1, 2, 2, 3, 3]);
  assert.deepEqual(events.map((e) => e.quality_flags.length), [1, 0, 1, 0, 1, 0]);
});

test("only listed actions can be recorded, and the error does not repeat the text", () => {
  const collector = clicks();
  assert.throws(
    () => collector.recordAction("my password is hunter2", 5),
    (error) => /not in the list/.test(error.message) && !error.message.includes("hunter2")
  );
  assert.equal(collector.snapshot().length, 0);
});

test("a number that is missing or not finite is refused at once", () => {
  const collector = clicks();
  for (const bad of [NaN, Infinity, -Infinity, undefined, null, "5"]) {
    assert.throws(() => collector.recordAction("click", bad), /occurredMs must be a finite number/);
    assert.throws(() => collector.recordScroll(bad, 5), /delta must be a finite number/);
    assert.throws(() => collector.recordPointerDelta(bad, 0, 5), /dx must be a finite number/);
    assert.throws(() => collector.recordPointerDelta(0, bad, 5), /dy must be a finite number/);
  }
  assert.throws(() => collector.recordAction("click", -1), /occurredMs must be from 0 to/);
  assert.throws(() => collector.recordAction("click", 2 ** 53), /occurredMs must be from 0 to/);
  // The server would refuse a trial with a movement this large.
  for (const bad of [2 ** 53, -(2 ** 53), 1e160]) {
    assert.throws(() => collector.recordScroll(bad, 5), /delta must be from -9007199254740991 to/);
    assert.throws(() => collector.recordPointerDelta(bad, 0, 5), /dx must be from -9007199254740991/);
    assert.throws(() => collector.recordPointerDelta(0, bad, 5), /dy must be from -9007199254740991/);
  }

  // A refused event leaves no hole in the numbering.
  collector.recordAction("click", 5);
  assert.deepEqual(collector.snapshot().map((e) => e.seq), [0]);
});

test("an unknown input mode is refused at once and leaves no hole in the numbering", () => {
  const collector = clicks();
  for (const bad of ["mouse", "", null, 7]) {
    const expected = /inputMode must be one of mouse_keyboard, touch, pen, assisted, programmatic, unknown/;
    assert.throws(() => collector.recordAction("click", 1, bad), expected);
    assert.throws(() => collector.recordScroll(1, 1, bad), expected);
    assert.throws(() => collector.recordPointerDelta(1, 1, 1, bad), expected);
  }
  collector.recordAction("click", 1);
  assert.deepEqual(collector.snapshot().map((e) => e.seq), [0]);
});

test("names that Halbrand would refuse later are refused when the collector is made", () => {
  for (const bad of ["", "two words", "naïve", "x".repeat(65), 42]) {
    assert.throws(() => new BrowserSessionCollector(bad), /trialId must be 1 to 64/);
    assert.throws(() => clicks({ streamId: bad }), /streamId must be 1 to 64/);
    assert.throws(() => clicks({ actions: [bad] }), /an action name must be 1 to 48/);
  }
  assert.throws(() => clicks({ actions: ["x".repeat(49)] }), /1 to 48/);
  assert.equal(new BrowserSessionCollector("a-Z_0/9.x").snapshot().length, 0);
  // Only a trial can have a path as its name.
  assert.throws(() => clicks({ streamId: "page/1" }), /streamId must be .* any of - _ \. in plain/);
  assert.throws(() => clicks({ actions: ["menu/open"] }), /an action name must be 1 to 48/);
  for (const bad of [0, -1, 1.5, NaN, Infinity]) {
    assert.throws(() => clicks({ maxEvents: bad }), /maxEvents must be a whole number from 1/);
  }
});

test("a batch hands over each event once, the oldest first", () => {
  const collector = clicks();
  const batch = (maxEvents) => collector.takeBatch(maxEvents).map((e) => e.seq);
  assert.deepEqual(batch(), []);
  for (let at = 0; at < 5; at++) collector.recordAction("click", at);
  assert.deepEqual([batch(1), batch(2), batch(3), batch()], [[0], [1, 2], [3, 4], []]);
  collector.recordAction("click", 9);
  assert.equal(collector.recordedEvents, 6);
  assert.deepEqual(batch(), [5]);
  for (const bad of [0, -1, 1.5, NaN, null, "2"]) {
    assert.throws(() => collector.takeBatch(bad), /maxEvents must be a whole number from 1/);
  }
});

test("a snapshot is refused once events were handed over, because it would lack them", () => {
  const collector = clicks();
  collector.takeBatch();
  collector.recordAction("click", 1);
  assert.equal(collector.snapshot().length, 1);
  collector.takeBatch(1);
  assert.throws(() => collector.snapshot(), /^Error: takeBatch\(\) has already handed over some events/);
  assert.deepEqual(collector.takeBatch(), []);
  collector.recordAction("click", 2);
  assert.throws(() => collector.snapshot(), /keep what takeBatch\(\) returns/);
});

test("an input mode that nobody gave is unknown", () => {
  const collector = clicks();
  collector.recordAction("click", 1);
  collector.recordClick(2);
  collector.recordKeyPress(3);
  collector.recordPointerDelta(1, 1, 4);
  collector.recordScroll(1, 5);
  assert.deepEqual(collector.snapshot().map((e) => e.input_mode), Array(5).fill("unknown"));
});

test("a misspelled option is refused", () => {
  const known = "it knows only: actions, maxEvents, streamId";
  assert.throws(() => clicks({ maxEvent: 5 }), {
    message: `BrowserSessionCollector was given an unknown setting; ${known}`,
  });
  assert.throws(() => new BrowserSessionCollector("t1", null), /must be an object with any of: actions/);
  assert.throws(() => clicks({ actions: "click" }), { message: "actions must be a list of names" });
  // Without a value, the default counts.
  const collector = new BrowserSessionCollector("t1", { actions: undefined, maxEvents: undefined });
  for (const name of DEFAULT_ACTIONS) collector.recordAction(name, 1);
  assert.equal(collector.snapshot().length, 5);
});

test("no error repeats text that could come from a page", () => {
  const secret = "my password is hunter2";
  const collector = clicks();
  for (const wrong of [
    () => collector.recordAction(secret, 5),
    () => collector.recordAction("click", secret),
    () => collector.recordClick(5, secret),
    () => collector.recordClick(secret),
    () => collector.recordKeyPress(secret),
    () => collector.recordScroll(secret, 5),
    () => collector.recordPointerDelta(secret, 1, 5),
    () => collector.takeBatch(secret),
    () => new BrowserSessionCollector(secret),
    () => clicks({ [secret]: 1 }),
    () => clicks({ maxEvents: secret }),
    () => clicks({ actions: [secret] }),
  ]) {
    assert.throws(wrong, (error) => error instanceof Error && !error.message.includes("hunter2"));
  }
  assert.equal(collector.recordedEvents, 0);
});

test("changing a snapshot does not change the recording", () => {
  const collector = clicks();
  collector.recordAction("click", 1);
  const copy = collector.snapshot();
  copy[0].event_kind = "changed";
  copy[0].quality_flags.push("changed");
  assert.equal(collector.snapshot()[0].event_kind, "click");
  assert.deepEqual(collector.takeBatch()[0].quality_flags, []);
});

test("events beyond the limit are counted and leave a hole in the numbering", () => {
  const collector = clicks({ maxEvents: 2 });
  for (let i = 0; i < 5; i++) collector.recordAction("click", i);
  assert.equal(collector.droppedEvents, 3);
  assert.equal(collector.recordedEvents, 5);
  assert.deepEqual(collector.takeBatch().map((e) => e.seq), [0, 1]);

  collector.recordAction("click", 9);
  assert.deepEqual(collector.takeBatch().map((e) => e.seq), [5]);
  assert.equal(collector.droppedEvents, 3);
});

test("a collector keeps 100,000 events unless told otherwise", () => {
  const collector = clicks();
  for (let i = 0; i < 100_001; i++) collector.recordAction("click", i);
  assert.equal(collector.droppedEvents, 1);
  assert.equal(collector.takeBatch().length, 100_000);
});

test("every page load gets a random stream name of its own", (t) => {
  assert.notEqual(clicks().streamId, clicks().streamId);
  t.mock.method(crypto, "getRandomValues", (bytes) => bytes.fill(10).fill(255, 7));
  assert.equal(clicks().streamId, "page-0a0a0a0a0a0a0aff");
});
