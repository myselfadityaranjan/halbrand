import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

import { BrowserSessionCollector, DEFAULT_ACTIONS, HalbrandBrowserEngine } from "../dist/index.js";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url));
const engine = await HalbrandBrowserEngine.load(read("../pkg/halbrand_wasm_bg.wasm"));
const westGate = (name) => JSON.parse(read(`../../../tests/fixtures/west_gate/${name}`));

const VIEWS = [
  "counts_v1",
  "counts_bit_v1",
  "order_v1",
  "path_v1",
  "timing_v1",
  "pointer_v1",
  "scroll_v1",
  "typing_v1",
];
const PATH = { extractOptions: { vocabulary: ["read", "open"] } };

/** A recording that every view can measure. */
function busyPage() {
  const collector = new BrowserSessionCollector("t1", {
    streamId: "page-1",
    actions: ["read", "open"],
  });
  collector.recordAction("read", 100);
  collector.recordAction("open", 220);
  collector.recordAction("read", 290);
  for (const [i, delta] of [120, 120.5, -60].entries()) collector.recordScroll(delta, 400 + 90 * i, "touch");
  for (const at of [700, 780, 900]) collector.recordKeyPress(at, "mouse_keyboard");
  collector.recordPointerDelta(3, 0, 1000, "mouse_keyboard");
  collector.recordPointerDelta(0, 4, 1040, "mouse_keyboard");
  return collector;
}

test("the engine has the version of the package", () => {
  assert.equal(engine.version(), JSON.parse(read("../package.json")).version);
});

test("a recorded page has a value in every view", () => {
  const events = busyPage().snapshot();
  const tables = engine.extractFeatures([{ trial_id: "t1", observations: events }], VIEWS, [2000]);
  assert.deepEqual(tables.map((t) => t.view_name), VIEWS);
  assert.deepEqual(tables.map((t) => t.rows[0].state), VIEWS.map(() => "issued"));
  const values = Object.fromEntries(tables.map((t) => [t.view_name, t.rows[0].values]));
  assert.deepEqual(values.counts_v1, [2, 1, 0, 3, 0, 11]);
  assert.deepEqual(values.timing_v1, [95, 10]);
  assert.deepEqual(values.pointer_v1, [5 / 7, 1]);
  assert.deepEqual(values.scroll_v1, [0.5, 2]);
  assert.deepEqual(values.typing_v1, [100, 2]);
});

test("one call for many views and cutoffs gives what single calls give", () => {
  const events = busyPage().snapshot();
  const cutoffs = [0, 300, 950, 2000];
  const tables = engine.extractFeatures([{ trial_id: "t1", observations: events }], VIEWS, cutoffs);
  const single = VIEWS.flatMap((view) =>
    cutoffs.map((cutoff) => engine.replayAndExtract("t1", events, cutoff, view).view)
  );
  assert.deepEqual(tables.map(({ rows: [row], ...table }) => ({ ...table, ...row })), single);
});

test("a cutoff that is not a time is refused, and a fraction hides nothing", () => {
  const events = busyPage().snapshot();
  const visible = (cutoff) =>
    engine.replayAndExtract("t1", events, cutoff, "counts_v1").replay.total_visible_events;
  for (const bad of [NaN, undefined, null, Infinity, "50"]) {
    assert.throws(() => visible(bad), /cutoffMs must be a finite number/);
  }
  for (const bad of [-0.5, 2 ** 53]) assert.throws(() => visible(bad), /cutoffMs must be from 0/);
  assert.equal(visible(219.9), 1);
  assert.equal(visible(220), 2);
});

test("a number that JSON cannot hold is refused wherever events are passed in", () => {
  const recorded = busyPage().snapshot();
  const clock = { deviceOffsetMs: 0, receivedMs: 2000 };
  for (const field of ["value", "dx", "dy", "occurred_ms"]) {
    for (const bad of [NaN, Infinity, -Infinity]) {
      const events = recorded.with(5, { ...recorded[5], [field]: bad });
      const trials = [{ trial_id: "t1", observations: events }];
      const expected = { name: "RangeError", message: `${field} must be a finite number (got ${bad})` };
      assert.throws(() => engine.extractFeatures(trials, ["scroll_v1"], [2000]), expected);
      assert.throws(() => engine.replayAndExtract("t1", events, 2000, "scroll_v1"), expected);
      assert.throws(() => engine.toServerClock(events, clock), expected);
    }
  }
  const options = { min_timing_pairs: NaN };
  assert.throws(() => engine.descriptorForView("timing_v1", options), /min_timing_pairs must be a finite/);
});

test("the collector takes every input mode that the engine knows", () => {
  const modes = engine.descriptorForView("counts_v1").supported_input_modes;
  assert.equal(modes.length, 6);
  const collector = new BrowserSessionCollector("t1");
  for (const mode of modes) collector.recordAction("read", 1, mode);
  const { view } = engine.replayAndExtract("t1", collector.snapshot(), 9, "counts_v1");
  assert.equal(view.values.at(-1), 6);
});

test("the server converts device time and keeps the original", () => {
  const collector = new BrowserSessionCollector("t1", { actions: ["click"] });
  for (const at of [100, 130, 150]) collector.recordAction("click", at);
  const onDevice = collector.takeBatch();
  const onServer = engine.toServerClock(onDevice, { deviceOffsetMs: 999.6, receivedMs: 1140 });

  assert.deepEqual([...new Set(onServer.map((e) => e.clock_domain))], ["mapped_cross_clock"]);
  // The third event cannot have happened after the server received it.
  assert.deepEqual(onServer.map((e) => e.occurred_ms), [1100, 1130, 1140]);
  assert.deepEqual(onServer.map((e) => e.available_ms), [1140, 1140, 1140]);
  assert.deepEqual(onServer.map((e) => e.device_ms), [100, 130, 150]);
  assert.equal(onDevice[0].clock_domain, "device_monotonic");

  const convert = (events, deviceOffsetMs, receivedMs) => () =>
    engine.toServerClock(events, { deviceOffsetMs, receivedMs });
  assert.throws(convert(onServer, 0, 2000), /device_monotonic.*convert each event once/);
  assert.throws(convert(onDevice, -1101, 2000), /before the start of the trial.*check the offset/);
  assert.throws(convert(onDevice, NaN, 2000), /deviceOffsetMs must be a finite number/);
  assert.throws(convert(onDevice, 0, undefined), /receivedMs must be a finite number/);
  assert.throws(convert(onDevice, 0, -1), /received_ms \(-1\) must count milliseconds from the start/);
  assert.throws(
    () => engine.toServerClock(onDevice, { deviceOffsetMs: 0, receivedMs: 5, offset: 1 }),
    { message: "toServerClock was given an unknown setting; it knows only: deviceOffsetMs, receivedMs" }
  );

  // Fractions are rounded to the nearest millisecond.
  const arrivals = [1140.4, 1140.6].map((at) => convert(onDevice, 0, at)()[0].available_ms);
  assert.deepEqual(arrivals, [1140, 1141]);
  assert.equal(convert(onDevice, 0, -0.4)()[0].available_ms, 0);
  const shifted = [999.4, 999.6].map((by) => convert(onDevice, by, 2000)()[0].occurred_ms);
  assert.deepEqual(shifted, [1099, 1100]);
});

test("sending a recording again does not degrade the trial", () => {
  const collector = new BrowserSessionCollector("t1");
  for (const [i, name] of ["read", "open", "read"].entries()) collector.recordAction(name, 100 * (i + 1));
  // The third event is placed at its arrival in the first batch, but not in the second.
  const first = engine.toServerClock(collector.snapshot(), { deviceOffsetMs: 1000, receivedMs: 1280 });
  collector.recordAction("open", 900);
  const again = engine.toServerClock(collector.snapshot(), { deviceOffsetMs: 1003, receivedMs: 2000 });

  const { replay, view } = engine.replayAndExtract("t1", [...first, ...again], 5000, "path_v1", PATH);
  assert.equal(view.state, "issued");
  assert.equal(view.exact_key, "read>open>read>open");
  assert.equal(replay.duplicates_deduplicated, 3);
  assert.deepEqual(replay.quarantined, []);
});

test("a batch can be sent again with an offset that places its first event before the start", () => {
  const collector = new BrowserSessionCollector("t1");
  for (const [i, at] of [2, 50, 90].entries()) collector.recordAction(["read", "open"][i % 2], at);
  const batch = collector.takeBatch();
  const received = [
    ...engine.toServerClock(batch, { deviceOffsetMs: 0, receivedMs: 100 }),
    ...engine.toServerClock(batch, { deviceOffsetMs: -3, receivedMs: 300 }),
  ];
  assert.deepEqual(received.map((e) => e.occurred_ms), [2, 50, 90, 0, 47, 87]);
  const { replay, view } = engine.replayAndExtract("t1", received, 5000, "path_v1", PATH);
  assert.equal(view.exact_key, "read>open>read");
  assert.equal(replay.duplicates_deduplicated, 3);
  assert.deepEqual(replay.quarantined, []);
});

test("two page loads of one trial are both kept, in the order they happened", () => {
  const pages = [["read", "open"], ["open", "read", "read"]].map((names) => {
    const collector = new BrowserSessionCollector("t1");
    names.forEach((name, i) => collector.recordAction(name, 10 + i));
    return collector.takeBatch();
  });
  const received = pages.flatMap((page, i) =>
    engine.toServerClock(page, { deviceOffsetMs: 1000 * i, receivedMs: 1000 * i + 500 })
  );
  const { replay, view } = engine.replayAndExtract("t1", received, 5000, "path_v1", PATH);
  assert.equal(replay.total_visible_events, 5);
  assert.equal(view.exact_key, "read>open||open>read>read");
});

test("a privacy boundary is reported as a gap, also before the first event", () => {
  const kinds = ["read", "open", "read"];
  for (let cut = 0; cut < kinds.length; cut++) {
    const collector = new BrowserSessionCollector("t1");
    kinds.forEach((kind, at) => {
      if (at === cut) collector.recordPrivacyBoundary();
      collector.recordAction(kind, at);
    });
    const { replay, view } = engine.replayAndExtract("t1", collector.snapshot(), 9, "path_v1", PATH);
    assert.equal(view.state, "insufficient");
    assert.deepEqual(
      replay.gaps.map(({ expected_seq, reason }) => ({ expected_seq, reason })),
      [{ expected_seq: cut, reason: "privacy_or_collection_boundary" }]
    );
  }
});

test("events lost to the memory limit show as a gap", () => {
  const collector = new BrowserSessionCollector("t1", { maxEvents: 1 });
  collector.recordAction("read", 1);
  collector.recordAction("open", 2);
  const sent = collector.takeBatch();
  collector.recordAction("read", 3);
  sent.push(...collector.takeBatch());
  const { replay } = engine.replayAndExtract("t1", sent, 9, "path_v1", PATH);
  assert.equal(collector.droppedEvents, 1);
  assert.deepEqual(replay.gaps.map((g) => [g.expected_seq, g.observed_seq]), [[1, 2]]);
});

test("mistakes in the request are errors that say what is wrong", () => {
  const events = busyPage().snapshot();
  const extract = (view, settings) => () => engine.replayAndExtract("t1", events, 9, view, settings);
  const expected = (pattern) => (error) => error instanceof Error && pattern.test(error.message);
  assert.throws(extract("count_v9"), expected(/unrecognized view name: 'count_v9'.*counts_v1/));
  assert.throws(
    extract("counts_v1", { extractOptions: { vocabulry: ["read"] } }),
    expected(/unknown field `vocabulry`/)
  );
  assert.throws(
    extract("timing_v1", { extractOptions: { min_timing_pairs: 0 } }),
    expected(/min_timing_pairs must be at least 1/)
  );
  assert.throws(extract("order_v1", { sourceGranularity: "summary_only" }), expected(/summary_only/));
  const misplaced = expected(/unknown setting; it knows only: extractOptions, sourceGranularity$/);
  assert.throws(extract("counts_v1", { vocabulary: ["read"] }), misplaced);
  assert.throws(() => engine.extractFeatures([], ["counts_v1"], [9], { options: {} }), misplaced);
  assert.throws(() => engine.descriptorForView("count_v9"), expected(/count_v9/));
});

test("the descriptor says what every column means", () => {
  const { feature_names, feature_meanings } = engine.descriptorForView("counts_v1", {
    vocabulary: ["read"],
  });
  assert.deepEqual(feature_names, ["count_read", "total_observed_events"]);
  assert.deepEqual(feature_meanings, [
    "How many events are named 'read'.",
    "How many events there are, including those outside the vocabulary.",
  ]);
});

test("late events stay out of an earlier cutoff", () => {
  const { trial_id, observations } = westGate("events_parity.json");
  const early = engine.replayAndExtract(trial_id, observations, 450, "counts_bit_v1");
  assert.equal(early.replay.total_visible_events, 1);
  assert.equal(early.replay.late_excluded_events, 2);
  assert.equal(early.view.validity_mask.at(-1), false);

  const { view } = engine.replayAndExtract(trial_id, observations, 800, "order_v1");
  assert.equal(view.values[view.feature_names.indexOf("trans_open_to_read")], 1);
});

test("a model's columns must be in the order it was trained on", () => {
  const { expected, valid_actual, swapped_columns_actual } = westGate("schema_compat.json");
  assert.equal(engine.verifyBundleCompatibility(expected, valid_actual), true);
  assert.throws(
    () => engine.verifyBundleCompatibility(expected, { ...valid_actual, view_revision: "9.9.9" }),
    { message: "bundle compatibility mismatch on 'view_revision': expected '1.0.0', found '9.9.9'" }
  );
  assert.throws(
    () => engine.verifyBundleCompatibility(expected, swapped_columns_actual),
    /column order mismatch/
  );
});

test("an action that never happened is zero if it was listed, and otherwise an error", () => {
  const collector = new BrowserSessionCollector("t1");
  collector.recordClick(1);
  const events = collector.snapshot();
  const extract = (vocabulary) =>
    engine.replayAndExtract("t1", events, 9, "counts_v1", { extractOptions: { vocabulary } }).view;
  assert.deepEqual(extract(["scroll"]).values, [0, 1]);
  assert.deepEqual(extract(["scroll", "click"]).values, [0, 1, 1]);
  const expected = {
    message:
      "the default vocabulary (read, open, point, scroll, wait) matches none of the recorded events " +
      "(click), so there is nothing to count; list the actions to count in the setting 'vocabulary'",
  };
  assert.throws(() => extract(undefined), expected);
  const trials = [{ trial_id: "t1", observations: events }];
  assert.throws(() => engine.extractFeatures(trials, ["timing_v1", "counts_v1"], [9]), expected);
});

test("the collector's default actions are the engine's default vocabulary", () => {
  const names = engine.descriptorForView("counts_v1").feature_names;
  assert.deepEqual(names.slice(0, -1), DEFAULT_ACTIONS.map((name) => `count_${name}`));
});

test("no error of the engine repeats text from an event", () => {
  const secret = "my password is hunter2";
  const recorded = busyPage().snapshot();
  const clock = { deviceOffsetMs: 0, receivedMs: 2000 };
  const refused = new Set();
  const fields = [...Object.keys(recorded[0]), "value", secret];
  for (const field of fields) {
    const events = [{ ...recorded[0], [field]: secret }];
    for (const call of [
      () => engine.toServerClock(events, clock),
      () => engine.replayAndExtract("t1", events, 9, "timing_v1"),
      () => engine.replayAndExtract("t1", events, 9, "counts_v1"),
      () => engine.replayAndExtract(events[0].trial_id, recorded, 9, "timing_v1"),
    ]) {
      try {
        call();
      } catch (error) {
        assert.ok(error instanceof Error && !error.message.includes("hunter2"), error.message);
        refused.add(field);
      }
    }
  }
  assert.deepEqual([...refused], fields);
  assert.throws(() => engine.toServerClock([{ ...recorded[0], [secret]: NaN }], clock), {
    message: "every number must be a finite number (got NaN)",
  });
});
