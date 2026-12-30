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
  <style>#box::-webkit-scrollbar { width: 20px } #box::-webkit-scrollbar-thumb { background: gray }</style>
  <div id="box" ${at(0, 200, 200, 200)}; overflow: auto"><div style="width: 900px; height: 2000px"></div></div>
  <div id="host" ${at(300, 200, 200, 200)}"></div>
  <div id="drawing" ${at(300, 0, 200, 190)}; touch-action: none"></div>`;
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
  /** Presses a key of a real keyboard, or of one on the screen, which has no `code`. */
  const press = async (key, number, text, code = text === key ? `Key${key.toUpperCase()}` : key) => {
    const common = { key, code, windowsVirtualKeyCode: number };
    await tab.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", text, ...common });
    await tab.send("Input.dispatchKeyEvent", { type: "keyUp", ...common });
  };
  const wheel = (x, y, deltaY, deltaX = 0) =>
    tab.send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX, deltaY });
  /** Moves the fingers here, and lifts those that are no longer there. */
  const touch = (type, ...points) =>
    tab.send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });
  const touchScreen = () =>
    tab.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  const pause = (ms) => tab.run(`new Promise((done) => setTimeout(done, ${ms}))`);
  /** What was recorded: the kind, the input mode, and how far it moved if it did. */
  const recorded = () =>
    tab.run(`collector.snapshot().map((e) =>
      [e.event_kind, e.input_mode, ...(e.unit === "count" ? [] : [e.value ?? [e.dx, e.dy]])])`);
  return { ...tab, mouse, click, press, wheel, touch, touchScreen, pause, recorded };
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

test("a click on a label is one click for a script too, and in a web component", async () => {
  const tab = await open("label-script");
  await tab.run(`{
    const label = document.querySelector("label");
    label.click();
    // These are clicks of their own, however soon they come.
    label.control.click();
    label.control.click();
    label.click();
    document.getElementById("host").attachShadow({ mode: "closed" }).innerHTML =
      '<label><input type="checkbox">Hidden</label>';
  }`);
  assert.equal(await tab.run("document.querySelector('[type=checkbox]').checked"), false);
  await tab.click(340, 210);
  // If the page cancels the click on the label, a later one on the field is not its echo.
  await tab.run(`{
    const label = document.querySelector("label");
    label.addEventListener("click", (event) => event.preventDefault(), { once: true });
    label.click();
  }`);
  await tab.pause(50);
  await tab.run("document.querySelector('label').control.click()");
  const [script, mouse] = [["click", "programmatic"], ["click", "mouse_keyboard"]];
  assert.deepEqual(await tab.recorded(), [script, script, script, script, mouse, script, script]);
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

  await tab.wheel(100, 300, 200);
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
  await tab.wheel(100, 200, 200);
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

test("a page that scrolls while it loads is recorded", async () => {
  const scroll = `addEventListener("load", () => (document.getElementById("box").scrollTop = 30), true);`;
  const tab = await open("load-scroll", `${scroll}\n${RECORD}`);
  await tab.until("document.readyState === 'complete'");
  await tab.until("performance.now() - performance.getEntriesByType('navigation')[0].loadEventEnd > 100");
  assert.deepEqual(await tab.recorded(), [["scroll", "programmatic", 30]]);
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
  await tab.run(`{
    const box = document.getElementById("box");
    box.dispatchEvent(new WheelEvent("wheel", { deltaY: 20, bubbles: true }));
    box.scrollTop += 20;
  }`);
  await tab.until("collector.recordedEvents === 7");
  const script = "programmatic";
  const flags = await tab.run("collector.snapshot().map((e) => e.quality_flags)");
  assert.deepEqual(flags, [[], [], [], ["composition_span"], [], [], []]);
  assert.deepEqual(await tab.recorded(), [
    ["click", "mouse_keyboard"],
    ["click", script],
    ["click", script],
    ["key_press", script],
    ["pointer_move", script, [4, 0]],
    ["key_press", "mouse_keyboard"],
    ["scroll", script, 20],
  ]);
});

test("a touch is a touch: tapping, dragging and scrolling", async () => {
  const tab = await open("touch");
  await tab.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await tab.touchScreen();
  await tab.visit(site.page("touch", RECORD, BODY));
  await tab.until("window.ready");
  for (const x of [30, 60]) {
    await tab.touch("touchStart", [x, 20]);
    await tab.touch("touchEnd");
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
  await tab.wheel(300, 600, 100);
  await tab.until("collector.snapshot().at(-1).input_mode !== 'touch'");
  assert.deepEqual((await tab.recorded()).at(-1).slice(0, 2), ["scroll", "mouse_keyboard"]);
});

test("scrolling goes on after a finger is lifted, and is still a touch", async () => {
  const tab = await open("fling");
  await tab.touchScreen();
  await tab.run(`{
    addEventListener("touchend", () => (window.lifted = performance.now()));
    addEventListener("scrollend", () => (window.stopped = true), true);
  }`);
  const fling = { x: 100, y: 380, yDistance: -150, speed: 6000, gestureSourceType: "touch" };
  await tab.send("Input.synthesizeScrollGesture", { ...fling, preventFling: false });
  // Meanwhile the user goes on elsewhere.
  await tab.click(50, 20);
  await tab.until("window.stopped");
  const last = await tab.run(
    "collector.snapshot().findLast((e) => e.event_kind === 'scroll').occurred_ms - lifted"
  );
  assert.ok(last > 500, String(last));
  const events = (await tab.recorded()).filter(([kind]) => kind === "scroll");
  assertScrolls(events, "touch", await tab.run("document.getElementById('box').scrollTop"));
});

test("a script that scrolls for long is taken for the user for half a second only", async () => {
  const tab = await open("follows");
  await tab.click(100, 300);
  await tab.run(`new Promise((done) => {
    const end = performance.now() + 1000;
    (function step() {
      document.getElementById("box").scrollTop += 1;
      if (performance.now() < end) requestAnimationFrame(step);
      else done();
    })();
  })`);
  const [click, ...scrolls] = await tab.run("collector.snapshot()");
  const modes = (from, to) => {
    const some = scrolls.map((e) => [e.occurred_ms - click.occurred_ms, e.input_mode]);
    return [...new Set(some.filter(([at]) => at >= from && at < to).map(([, mode]) => mode))];
  };
  assert.deepEqual(modes(0, 450), ["mouse_keyboard"]);
  assert.deepEqual(modes(550, 5000), ["programmatic"]);
});

test("a script that scrolls another part of the page is not taken for the user", async () => {
  const tab = await open("chat");
  await tab.click(100, 120);
  await tab.press("Enter", 13);
  await tab.run(`(async () => {
    for (let i = 0; i < 3; i++) {
      document.getElementById("box").scrollTop += 10;
      await new Promise((done) => setTimeout(done, 50));
    }
  })()`);
  const script = ["scroll", "programmatic", 10];
  assert.deepEqual((await tab.recorded()).slice(2), [script, script, script]);
});

test("a key scrolls what was clicked before", async () => {
  const tab = await open("key-scroll");
  await tab.click(100, 300);
  await tab.pause(600);
  await tab.press("ArrowDown", 40);
  await tab.until("document.getElementById('box').scrollTop === 40");
  await tab.until("performance.now() - collector.snapshot().at(-1).occurred_ms > 100");
  assertScrolls((await tab.recorded()).slice(2), "mouse_keyboard", 40);
});

/** Half a second after the finger or the button is gone, it does not scroll any more. */
async function isOver(tab, mode, scrolled) {
  await tab.pause(600);
  const count = await tab.run("collector.recordedEvents");
  await tab.run("document.getElementById('box').scrollTop += 10");
  await tab.until(`collector.recordedEvents > ${count}`);
  const events = (await tab.recorded()).filter(([kind]) => kind === "scroll");
  assert.deepEqual(events.pop(), ["scroll", "programmatic", 10]);
  assertScrolls(events, mode, scrolled);
}

test("a finger or a button that rests before it scrolls is still there", async () => {
  const touch = await open("rest-touch");
  await touch.touchScreen();
  await touch.touch("touchStart", [100, 380]);
  await touch.touch("touchMove", [100, 340]);
  await touch.touch("touchMove", [100, 330]);
  await touch.pause(700);
  await touch.touch("touchMove", [100, 280]);
  await touch.pause(100);
  await touch.touch("touchEnd");
  const byTouch = await touch.run("document.getElementById('box').scrollTop");
  assert.ok(byTouch > 0);
  await isOver(touch, "touch", byTouch);

  const mouse = await open("rest-mouse");
  await mouse.mouse("mousePressed", 190, 205);
  await mouse.pause(700);
  await mouse.mouse("mouseMoved", 190, 225, { button: "left", buttons: 1 });
  await mouse.until("document.getElementById('box').scrollTop > 0");
  await mouse.mouse("mouseReleased", 190, 225);
  await isOver(mouse, "mouse_keyboard", await mouse.run("document.getElementById('box').scrollTop"));
});

test("the half second after an input begins when the button is released", async () => {
  const tab = await open("long-press");
  await tab.run(`addEventListener("pointerup", () => (document.getElementById("box").scrollTop = 10))`);
  await tab.mouse("mousePressed", 100, 300);
  await tab.pause(700);
  await tab.mouse("mouseReleased", 100, 300);
  await tab.until("collector.recordedEvents === 2");
  const user = "mouse_keyboard";
  assert.deepEqual(await tab.recorded(), [["click", user], ["scroll", user, 10]]);
});

test("scrolling sideways is not recorded", async () => {
  const tab = await open("sideways");
  await tab.wheel(100, 300, 0, 200);
  await tab.until("document.getElementById('box').scrollLeft === 200");
  await tab.wheel(100, 300, 50);
  await tab.until("document.getElementById('box').scrollTop === 50");
  await tab.until("collector.recordedEvents > 0");
  assert.deepEqual(await tab.recorded(), [["scroll", "mouse_keyboard", 50]]);
});

test("scrolling is recorded in web components, also in nested and in later ones", async () => {
  const inside = `(host, name) => {
    const root = host.attachShadow({ mode: "open" });
    root.innerHTML = '<div style="height: 200px; overflow: auto"><p style="height: 3000px"></p></div>';
    window[name] = root.firstChild;
    return root;
  }`;
  const component = `const component = ${inside};
    const outer = component(document.getElementById("host"), "outer");
    outer.firstChild.scrollTop = 300;`;
  const wheel = async (tab, name, top, deltaY) => {
    const count = await tab.run("collector.recordedEvents");
    await tab.wheel(400, 300, deltaY);
    await tab.until(`${name}.scrollTop === ${top}`);
    await tab.until(`collector.recordedEvents > ${count}`);
  };
  const user = (value) => ["scroll", "mouse_keyboard", value];

  const before = await open("component-before", `${component}
    const nested = document.createElement("div");
    outer.append(nested);
    component(nested, "inner");
    await new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
    ${RECORD}`);
  await wheel(before, "outer", 500, 200);
  await before.run("inner.scrollTop = 70");
  await before.until("collector.recordedEvents === 2");
  assert.deepEqual(await before.recorded(), [user(200), ["scroll", "programmatic", 70]]);

  // A page usually defines its components after it has started to record.
  const loading = await open("component-loading", `${RECORD}\n${component}`);
  await loading.until("document.readyState === 'complete'");
  await loading.pause(50);
  await loading.run("outer.scrollTop = 310");
  await loading.until("collector.recordedEvents === 1");
  assert.deepEqual(await loading.recorded(), [["scroll", "programmatic", 10]]);

  const later = await open("component-later");
  await later.run(`{ ${component} }`);
  await later.pause(50);
  await later.mouse("mouseMoved", 400, 300);
  await wheel(later, "outer", 500, 200);
  await wheel(later, "outer", 400, -100);
  assert.deepEqual(await later.recorded(), [user(200), user(-100)]);
});

test("two fingers are two movements, and a finger that comes back is a new one", async () => {
  const tab = await open("fingers");
  await tab.touchScreen();
  await tab.touch("touchStart", [310, 50], [450, 50]);
  await tab.touch("touchMove", [320, 60], [440, 70]);
  await tab.touch("touchMove", [330, 70], [430, 90]);
  await tab.touch("touchEnd");
  await tab.touch("touchStart", [400, 100]);
  await tab.touch("touchMove", [400, 120]);
  await tab.touch("touchEnd");
  const moves = (await tab.recorded()).filter(([kind]) => kind === "pointer_move");
  assert.deepEqual(new Set(moves.map(([, mode]) => mode)), new Set(["touch"]));
  // The browser may report either finger first.
  const steps = moves.map(([, , step]) => step.join()).sort();
  assert.deepEqual(steps, ["-10,20", "-10,20", "0,20", "10,10", "10,10"]);
});

test("the way of the mouse outside the page is no movement", async () => {
  const tab = await open("outside");
  await tab.mouse("mouseMoved", 10, 10);
  await tab.mouse("mouseMoved", 5, 10);
  await tab.mouse("mouseMoved", -5, 10);
  await tab.until("collector.recordedEvents === 1");
  await tab.mouse("mouseMoved", 500, 400);
  await tab.mouse("mouseMoved", 500, 410);
  const mouse = "mouse_keyboard";
  assert.deepEqual(await tab.recorded(), [["pointer_move", mouse, [-5, 0]], ["pointer_move", mouse, [0, 10]]]);
});

test("a key press comes from the keyboard, unless it was on the screen", async () => {
  const tab = await open("keys");
  const [key, onScreen] = [["a", 65, "a"], ["Unidentified", 229, undefined, ""]];
  const type = async () => {
    await tab.press(...key);
    await tab.press(...onScreen);
  };
  await type();
  await tab.click(50, 120, { pointerType: "pen" });
  await type();
  await tab.touchScreen();
  await tab.touch("touchStart", [50, 120]);
  await tab.touch("touchEnd");
  await tab.until("collector.recordedEvents === 6");
  await type();
  const modes = (await tab.recorded()).map(([kind, mode]) => `${kind} ${mode}`);
  assert.deepEqual(modes, [
    "key_press mouse_keyboard",
    "key_press mouse_keyboard",
    "click pen",
    "key_press mouse_keyboard",
    "key_press unknown",
    "click touch",
    "key_press mouse_keyboard",
    "key_press touch",
  ]);
});

test("every key that goes to an input method is marked", async () => {
  const tab = await open("composition");
  await tab.click(50, 120);
  for (const text of ["n", "ni"]) {
    await tab.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Process", code: "KeyN", windowsVirtualKeyCode: 229 });
    await tab.send("Input.imeSetComposition", { text, selectionStart: text.length, selectionEnd: text.length });
  }
  await tab.send("Input.insertText", { text: "ni" });
  await tab.press("b", 66, "b");
  const flags = await tab.run("collector.snapshot().map((e) => [e.event_kind, ...e.quality_flags])");
  const composed = ["key_press", "composition_span"];
  assert.deepEqual(flags, [["click"], composed, composed, ["key_press"]]);
});

test("a kind of pointer that is not known is not guessed", async () => {
  const tab = await open("glove");
  await tab.run(`{ Object.defineProperty(PointerEvent.prototype, "pointerType", { value: "glove" }); undefined; }`);
  await tab.click(10, 10);
  assert.deepEqual(await tab.recorded(), [["click", "unknown"]]);
});

test("recording never holds up the page, and leaves nothing behind", async () => {
  const tab = await open("listeners");
  await tab.run(`{
    const root = document.getElementById("host").attachShadow({ mode: "open" });
    root.innerHTML = '<p style="height: 200px"></p>';
  }`);
  await tab.mouse("mouseMoved", 400, 300);
  const listeners = async () => {
    const found = [];
    for (const expression of ["window", "document", "document.getElementById('host').shadowRoot"]) {
      const { result } = await tab.send("Runtime.evaluate", { expression });
      const { listeners } = await tab.send("DOMDebugger.getEventListeners", { objectId: result.objectId });
      found.push(listeners.map((listener) => listener.passive));
    }
    return found;
  };
  const [onWindow, onDocument, onComponent] = await listeners();
  assert.ok(onWindow.length > 10 && onWindow.every(Boolean));
  assert.deepEqual([onDocument, onComponent], [[], [true, true]]);
  await tab.run("stop()");
  assert.deepEqual(await listeners(), [[], [], []]);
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
  await tab.mouse("mouseMoved", 600, 400);
  await tab.back();
  await tab.until("window.ready");
  await tab.mouse("mouseMoved", 600, 410);
  await tab.mouse("mouseMoved", 600, 415);
  await tab.click(600, 415);
  const events = await tab.run("collector.snapshot()");
  // The way from the button to the other side happened on another page.
  assert.deepEqual(events.map((e) => [e.event_kind, e.dy, e.segment_id, e.quality_flags]), [
    ["click", undefined, 0, []],
    ["pointer_move", 5, 1, ["privacy_boundary"]],
    ["click", undefined, 1, []],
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
