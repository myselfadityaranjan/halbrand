import test, { after } from "node:test";
import assert from "node:assert/strict";

import { startChrome } from "./chrome.mjs";
import { startSite } from "./site.mjs";

const chrome = await startChrome();
const site = await startSite();
after(async () => {
  await chrome.close();
  site.close();
});

const at = (left, top, width, height) =>
  `style="position: absolute; left: ${left}px; top: ${top}px; width: ${width}px; height: ${height}px`;
const BODY = `
  <button id="button" ${at(0, 0, 100, 40)}">Button</button>
  <label ${at(0, 50, 200, 40)}"><input type="checkbox">Label</label>
  <input id="text" ${at(0, 100, 200, 40)}">
  <div id="box" ${at(0, 200, 200, 200)}; overflow: auto"><div style="height: 2000px"></div></div>`;
const RECORD = `
  import { BrowserSessionCollector, recordPage } from "@halbrand/browser";
  window.collector = new BrowserSessionCollector("t1");
  window.recordPage = recordPage;
  window.stop = recordPage(collector);`;

async function open(name, script = RECORD) {
  const tab = await chrome.open(site.page(name, script, BODY));
  await tab.until("window.ready");
  const mouse = async (type, x, y, more = {}) => {
    const button = type === "mouseMoved" ? "none" : "left";
    await tab.send("Input.dispatchMouseEvent", { type, x, y, button, clickCount: 1, ...more });
  };
  const click = async (x, y, more) => {
    await mouse("mousePressed", x, y, more);
    await mouse("mouseReleased", x, y, more);
  };
  const press = async (key, code, text) => {
    const common = { key, code: key, windowsVirtualKeyCode: code };
    await tab.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", text, ...common });
    await tab.send("Input.dispatchKeyEvent", { type: "keyUp", ...common });
  };
  /** What was recorded: the kind, the input mode, and how far it moved if it did. */
  const recorded = () =>
    tab.run(`collector.snapshot().map((e) =>
      [e.event_kind, e.input_mode, ...(e.unit === "count" ? [] : [e.value ?? [e.dx, e.dy]])])`);
  return { ...tab, mouse, click, press, recorded };
}

/** Scrolls of one mode only, which together went as far as the page did. */
function assertScrolls(events, mode, distance) {
  assert.ok(events.length > 0);
  assert.deepEqual(new Set(events.map(([kind, how]) => `${kind} ${how}`)), new Set([`scroll ${mode}`]));
  const sum = events.reduce((total, event) => total + event[2], 0);
  assert.ok(Math.abs(sum - distance) < 0.01, `${sum} is not ${distance}`);
}

test("mouse and keyboard are recorded, also where the page hides its events", async () => {
  const tab = await open("mouse");
  await tab.run(`for (const type of ["pointerdown", "pointermove", "click", "keydown"])
    document.body.addEventListener(type, (event) => event.stopImmediatePropagation(), true);`);
  await tab.mouse("mouseMoved", 10, 10);
  await tab.mouse("mouseMoved", 13, 6);
  await tab.click(13, 6);
  await tab.click(100, 120);
  await tab.press("a", 65, "a");
  assert.equal(await tab.run("document.getElementById('text').value"), "a");
  const mouse = "mouse_keyboard";
  assert.deepEqual(await tab.recorded(), [
    ["pointer_move", mouse, [3, -4]],
    ["click", mouse],
    ["pointer_move", mouse, [87, 114]],
    ["click", mouse],
    ["key_press", mouse],
  ]);
  const events = await tab.run("collector.snapshot()");
  const now = await tab.run("performance.now()");
  assert.ok(events.every((e, i) => e.occurred_ms <= now + 1 && e.occurred_ms >= (events[i - 1]?.occurred_ms ?? 0)));
  assert.doesNotMatch(JSON.stringify(events), /"a"|button|text|Label/i);
});

test("a click on a label is one click, and so is a key press on a button", async () => {
  const tab = await open("label");
  await tab.click(100, 60);
  assert.equal(await tab.run("document.querySelector('[type=checkbox]').checked"), true);
  await tab.click(100, 60);
  await tab.run("document.getElementById('button').focus()");
  await tab.press("Enter", 13, "\r");
  const mouse = "mouse_keyboard";
  assert.deepEqual(await tab.recorded(), [
    ["click", mouse],
    ["click", mouse],
    ["key_press", mouse],
    ["click", mouse],
  ]);
});

test("a key that is held down is one key press", async () => {
  const tab = await open("repeat");
  const key = { key: "a", code: "KeyA", windowsVirtualKeyCode: 65, text: "a" };
  await tab.run("document.getElementById('text').focus()");
  for (const autoRepeat of [false, true, true]) {
    await tab.send("Input.dispatchKeyEvent", { type: "keyDown", ...key, autoRepeat });
  }
  await tab.send("Input.dispatchKeyEvent", { type: "keyUp", ...key });
  assert.equal(await tab.run("document.getElementById('text').value"), "aaa");
  assert.deepEqual(await tab.recorded(), [["key_press", "mouse_keyboard"]]);
});

test("scrolling is recorded however it is done, also in a part of the page", async () => {
  const tab = await open("scroll");
  await tab.press("End", 35);
  await tab.until("scrollY === document.documentElement.scrollHeight - innerHeight");
  await tab.until("!collector.snapshot().some((e) => performance.now() - e.occurred_ms < 100)");
  const bottom = await tab.run("scrollY");
  const [key, ...byKey] = await tab.recorded();
  assert.deepEqual(key, ["key_press", "mouse_keyboard"]);
  assertScrolls(byKey, "mouse_keyboard", bottom);

  // A script scrolls long after the last input.
  await tab.until("collector.snapshot().every((e) => performance.now() - e.occurred_ms > 700)");
  await tab.run("scrollTo(0, 0)");
  await tab.until("collector.snapshot().at(-1).input_mode === 'programmatic'");
  const byScript = (await tab.recorded()).slice(1 + byKey.length);
  assert.deepEqual(byScript, [["scroll", "programmatic", -bottom]]);

  await tab.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 100, y: 300, deltaX: 0, deltaY: 200 });
  await tab.until("document.getElementById('box').scrollTop === 200");
  await tab.until("collector.snapshot().at(-1).input_mode === 'mouse_keyboard'");
  assert.equal(await tab.run("scrollY"), 0);
  assertScrolls((await tab.recorded()).slice(2 + byKey.length), "mouse_keyboard", 200);
});

test("what was scrolled before recording started does not count", async () => {
  const tab = await open("scrolled");
  await tab.run(`{
    stop();
    document.getElementById("box").scrollTop = 500;
    scrollTo(0, 100);
    window.scrolls = 0;
    addEventListener("scroll", () => scrolls++, true);
  }`);
  await tab.until("scrolls === 2");
  await tab.run("recordPage(collector)");
  await tab.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 100, y: 200, deltaX: 0, deltaY: 200 });
  await tab.until("document.getElementById('box').scrollTop === 700");
  await tab.until("collector.recordedEvents > 0");
  assertScrolls(await tab.recorded(), "mouse_keyboard", 200);
  await tab.until("collector.snapshot().every((e) => performance.now() - e.occurred_ms > 700)");
  // Moving the mouse over the page does not scroll it.
  await tab.mouse("mouseMoved", 50, 50);
  await tab.mouse("mouseMoved", 60, 60);
  await tab.run("scrollTo(0, 130)");
  await tab.until("collector.snapshot().at(-1).input_mode === 'programmatic'");
  assert.deepEqual((await tab.recorded()).at(-1), ["scroll", "programmatic", 30]);
});

test("what a script does is not taken for a person", async () => {
  const tab = await open("script");
  await tab.mouse("mouseMoved", 10, 10);
  await tab.click(10, 10);
  await tab.run(`{
    const button = document.getElementById("button");
    button.click();
    button.click();
    button.dispatchEvent(new KeyboardEvent("keydown", { key: "a", isComposing: true, bubbles: true }));
    const move = { pointerId: 9, pointerType: "mouse", bubbles: true };
    button.dispatchEvent(new PointerEvent("pointermove", { ...move, clientX: 1 }));
    button.dispatchEvent(new PointerEvent("pointermove", { ...move, clientX: 5 }));
    button.dispatchEvent(new PointerEvent("pointerdown", { pointerId: 8, pointerType: "touch", bubbles: true }));
  }`);
  await tab.press("b", 66, "b");
  const script = "programmatic";
  const flags = await tab.run("collector.snapshot().map((e) => e.quality_flags)");
  assert.deepEqual(flags, [[], [], [], ["composition_span"], [], []]);
  assert.deepEqual(await tab.recorded(), [
    ["click", "mouse_keyboard"],
    ["click", script],
    ["click", script],
    ["key_press", script],
    ["pointer_move", script, [4, 0]],
    ["key_press", "mouse_keyboard"],
  ]);
});

test("a touch is a touch: tapping, dragging and scrolling", async () => {
  const tab = await open("touch");
  await tab.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await tab.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await tab.visit(site.page("touch", RECORD, BODY));
  await tab.until("window.ready");
  for (const x of [30, 60]) {
    await tab.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y: 20 }] });
    await tab.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  }
  await tab.until("collector.recordedEvents === 2");
  // The way from one finger to the next is no movement.
  assert.deepEqual(await tab.recorded(), [["click", "touch"], ["click", "touch"]]);

  const gesture = { x: 300, y: 600, yDistance: -400, speed: 1500, gestureSourceType: "touch" };
  await tab.send("Input.synthesizeScrollGesture", gesture);
  await tab.until("scrollY > 0 && collector.snapshot().every((e) => performance.now() - e.occurred_ms > 300)");
  // The finger moves a little before the browser turns the movement into scrolling.
  const events = (await tab.recorded()).slice(2);
  const first = events.findIndex(([kind]) => kind === "scroll");
  const moves = events.slice(0, first).map(([kind, mode]) => `${kind} ${mode}`);
  assert.deepEqual(new Set(moves), new Set(["pointer_move touch"]));
  assertScrolls(events.slice(first), "touch", await tab.run("scrollY"));

  // Then someone uses the wheel of a mouse.
  await tab.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 300, y: 600, deltaX: 0, deltaY: 100 });
  await tab.until("collector.snapshot().at(-1).input_mode !== 'touch'");
  assert.deepEqual((await tab.recorded()).at(-1).slice(0, 2), ["scroll", "mouse_keyboard"]);
});

test("scrolling that goes on by itself still belongs to the input that started it", async () => {
  const tab = await open("momentum");
  await tab.click(10, 10);
  await tab.run(`new Promise((done) => {
    const end = performance.now() + 1200;
    (function step() {
      scrollBy(0, 1);
      if (performance.now() < end) requestAnimationFrame(step);
      else done();
    })();
  })`);
  await tab.until("collector.snapshot().every((e) => performance.now() - e.occurred_ms > 100)");
  const [click, ...scrolls] = await tab.recorded();
  assert.deepEqual(click, ["click", "mouse_keyboard"]);
  assertScrolls(scrolls, "mouse_keyboard", await tab.run("scrollY"));
});

test("a pen is a pen", async () => {
  const tab = await open("pen");
  const pen = { pointerType: "pen" };
  await tab.mouse("mouseMoved", 5, 10, pen);
  await tab.mouse("mouseMoved", 9, 10, pen);
  await tab.click(9, 10, pen);
  assert.deepEqual(await tab.recorded(), [["pointer_move", "pen", [4, 0]], ["click", "pen"]]);
});

test("a page that is shown again after the back button starts a new segment", async () => {
  const tab = await open("back");
  await tab.click(10, 10);
  await tab.visit(site.elsewhere);
  await tab.back();
  await tab.until("window.ready");
  await tab.click(10, 10);
  const events = await tab.run("collector.snapshot()");
  assert.deepEqual(events.map((e) => [e.event_kind, e.segment_id, e.quality_flags]), [
    ["click", 0, []],
    ["click", 1, ["privacy_boundary"]],
  ]);
});

test("after stopping nothing is recorded, and recording again leaves a gap", async () => {
  const tab = await open("stop");
  await tab.click(10, 10);
  await tab.run("stop(); stop()");
  await tab.click(10, 10);
  await tab.press("a", 65, "a");
  assert.equal(await tab.run("collector.recordedEvents"), 1);

  await tab.run(`window.stopAgain = recordPage(collector, { events: ["key_press"] })`);
  await tab.run("stop()");
  await tab.click(10, 10);
  await tab.press("a", 65, "a");
  const events = await tab.run("collector.snapshot()");
  assert.deepEqual(events.map((e) => [e.event_kind, e.segment_id]), [["click", 0], ["key_press", 1]]);
});

test("a frame needs a collector of its own, because it has its own events and clock", async () => {
  const inner = site.page("inner", RECORD, `<button ${at(0, 0, 100, 40)}">Inner</button>`);
  const outer = `${RECORD}
    const frame = document.createElement("iframe");
    frame.src = ${JSON.stringify(inner)};
    frame.style = "position: absolute; left: 0; top: 0; width: 300px; height: 100px; border: 0";
    await new Promise((done) => setTimeout(done, 300));
    document.body.append(frame);
    await new Promise((done) => frame.addEventListener("load", done));`;
  const tab = await open("outer", outer);
  await tab.until("frames[0].ready");
  await tab.click(10, 10);
  assert.deepEqual(await tab.recorded(), []);
  const [click] = await tab.run("frames[0].collector.snapshot()");
  assert.equal(click.event_kind, "click");
  const [here, there] = await tab.run("[performance.now(), frames[0].performance.now()]");
  assert.ok(here - there >= 299 && click.occurred_ms <= there, `${here} ${there}`);
});

test("a worker can extract features while the page goes on", async () => {
  const worker = `
    import { HalbrandBrowserEngine } from "\${location.origin}/package/dist/index.js";
    const engine = await HalbrandBrowserEngine.load();
    onmessage = ({ data }) =>
      postMessage(engine.replayAndExtract("t1", data, 1e6, "timing_v1").view.values);
    postMessage("ready");`;
  const tab = await open("worker", `${RECORD}
    const code = new Blob([\`${worker}\`], { type: "text/javascript" });
    const worker = new Worker(URL.createObjectURL(code), { type: "module" });
    const answer = () => new Promise((done) => (worker.onmessage = (event) => done(event.data)));
    await answer();
    for (const at of [100, 220, 300]) collector.recordClick(at);
    worker.postMessage(collector.snapshot());
    window.values = await answer();`);
  assert.deepEqual(await tab.run("values"), [100, 2]);
});

test("mistakes are errors that say what to do", async () => {
  const tab = await open("mistakes");
  const error = (call) => tab.run(`{ let text; try { ${call} } catch (error) { text = String(error); } text }`);
  assert.equal(
    await error("recordPage(collector)"),
    "Error: this page is being recorded already; call the function that the first recordPage() returned"
  );
  await tab.run("stop()");
  assert.equal(
    await error(`recordPage(collector, { events: ["keydown"] })`),
    "Error: events must be a list with any of: click, key_press, pointer_move, scroll"
  );
  assert.equal(
    await error(`recordPage(collector, { event: ["click"] })`),
    "Error: recordPage was given an unknown setting; it knows only: events"
  );
  assert.equal(await error("recordPage(collector)()"), undefined);
});
