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

async function open(name, script = RECORD, doctype = undefined) {
  const tab = await chrome.open(site.page(name, script, BODY, {}, doctype));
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
  /** `touchEnd` lifts these fingers, or all. A finger's number is its place in the list or comes third. */
  const touch = (type, ...points) => touchAt(undefined, type, ...points);
  const touchAt = (timestamp, type, ...points) =>
    tab.send("Input.dispatchTouchEvent", {
      type,
      timestamp,
      touchPoints: points.map(([x, y, id], place) => ({ x, y, id: id ?? place })),
    });
  /** Moves a finger up this far in 50 ms, and lifts it. Then the page goes on by itself. */
  const fling = async (x, y, distance) => {
    // The browser gets the times too, because this can take longer on a slow machine.
    const start = Date.now() / 1000 - 0.05;
    await touchAt(start, "touchStart", [x, y]);
    for (const part of [0.2, 0.4, 0.6, 0.8, 1]) {
      await touchAt(start + 0.05 * part, "touchMove", [x, y - distance * part]);
    }
    await touchAt(start + 0.05, "touchEnd");
  };
  const touchScreen = (enabled = true) =>
    tab.send("Emulation.setTouchEmulationEnabled", { enabled, maxTouchPoints: 5 });
  const pause = (ms) => tab.run(`new Promise((done) => setTimeout(done, ${ms}))`);
  /** Moves the clock that the recorder looks at, but not the times of events. */
  const advance = (ms) => tab.run(`{
    const { now } = performance;
    performance.now = () => now.call(performance) + ${ms};
  }`);
  /** What was recorded: the kind, the input mode, and how far it moved if it did. */
  const recorded = () =>
    tab.run(`collector.snapshot().map((e) =>
      [e.event_kind, e.input_mode, ...(e.unit === "count" ? [] : [e.value ?? [e.dx, e.dy]])])`);
  /** Waits until this is true. If it never is, the error says what the page has seen last. */
  const until = (expression) =>
    tab.until(expression).catch(async ({ message }) => {
      const last = (await recorded()).slice(-5);
      throw new Error(`${message}\nThe last events: ${JSON.stringify(last)}`);
    });
  return { ...tab, until, mouse, click, press, wheel, touch, fling, touchScreen, pause, advance, recorded };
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

test("only the main button of the mouse makes a click", async () => {
  const tab = await open("buttons");
  await tab.run(`window.others = 0; addEventListener("auxclick", () => (others += 1));`);
  for (const button of ["left", "middle", "right"]) await tab.click(10, 10, { button });
  await tab.until("others === 2");
  assert.deepEqual(await tab.recorded(), [["click", "mouse_keyboard"]]);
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
  // Not even one that comes at once.
  await tab.run(`{
    const label = document.querySelector("label");
    label.addEventListener("click", (event) => event.preventDefault(), { once: true });
    label.click();
    label.control.click();
  }`);
  const [script, mouse] = [["click", "programmatic"], ["click", "mouse_keyboard"]];
  const before = [script, script, script, script, mouse];
  assert.deepEqual(await tab.recorded(), [...before, script, script, script, script]);
});

test("a script that moves the pointer of the user does not change how far the user moves it", async () => {
  const tab = await open("same-pointer");
  await tab.run('addEventListener("pointermove", ({ pointerId }) => (window.id = pointerId))');
  await tab.mouse("mouseMoved", 310, 10);
  await tab.until("window.id");
  await tab.run(`for (const clientX of [400, 405])
    document.dispatchEvent(new PointerEvent("pointermove", { pointerId: id, clientX, clientY: 10 }))`);
  await tab.mouse("mouseMoved", 311, 10);
  await tab.until("collector.recordedEvents >= 2");
  assert.deepEqual(await tab.recorded(), [
    ["pointer_move", "programmatic", [5, 0]],
    ["pointer_move", "mouse_keyboard", [1, 0]],
  ]);
});

test("a click of the user counts, whatever the page clicks at the same moment", async () => {
  const tab = await open("page-clicks");
  await tab.run(`{
    const [button, label, field] = ["#button", "label", "#text"].map((name) => document.querySelector(name));
    const clickLate = () => {
      const end = performance.now() + 30;
      while (performance.now() < end);
      field.click();
    };
    for (const type of ["pointerup", "keydown"]) button.addEventListener(type, clickLate);
    label.addEventListener("click", ({ target }) => target === label && field.click());
  }`);
  let count = 0;
  /** With what the clicks since the last call were made. */
  const clicks = async () => {
    const all = (await tab.recorded()).filter(([kind]) => kind === "click").map(([, mode]) => mode);
    return all.slice(count, (count = all.length));
  };
  await tab.click(10, 10);
  assert.deepEqual(await clicks(), ["programmatic", "mouse_keyboard"]);
  await tab.press("Enter", 13, "\r");
  assert.deepEqual(await clicks(), ["programmatic", "mouse_keyboard"]);
  // Here the page's click comes between the one on the label and its echo.
  await tab.click(100, 60);
  assert.deepEqual(await clicks(), ["mouse_keyboard", "programmatic"]);
  await tab.run("document.querySelector('label').click()");
  assert.deepEqual(await clicks(), ["programmatic", "programmatic"]);
  assert.equal(await tab.run("document.querySelector('[type=checkbox]').checked"), false);
  await tab.touchScreen();
  await tab.touch("touchStart", [10, 10]);
  await tab.touch("touchEnd");
  await tab.until("collector.snapshot().at(-1).input_mode === 'touch'");
  assert.deepEqual(await clicks(), ["programmatic", "touch"]);
});

test("a key that makes the browser click something else is a key press only", async () => {
  const tab = await open("keys-that-click");
  await tab.run(`{
    document.getElementById("drawing").innerHTML = \`<form>
      <input id="search"><button id="submit">Search</button>
      <input type="radio" name="size" id="small"><input type="radio" name="size" id="large">
    </form>\`;
    window.clicked = [];
    addEventListener("click", ({ target }) => clicked.push(target.id), true);
    document.querySelector("form").addEventListener("submit", (event) => event.preventDefault());
    // A page that is slow or makes up keys does not change this.
    document.getElementById("search").addEventListener("keydown", (event) => {
      if (!event.isTrusted) return;
      dispatchEvent(new KeyboardEvent("keyup"));
      const end = performance.now() + 30;
      while (performance.now() < end);
    });
    document.getElementById("submit").addEventListener("keydown", () => {
      document.getElementById("search").dispatchEvent(new KeyboardEvent("keydown", { bubbles: true }));
    }, { once: true });
    document.getElementById("search").focus();
  }`);
  await tab.press("a", 65, "a");
  await tab.press("Enter", 13, "\r");
  await tab.run("document.getElementById('small').focus()");
  await tab.press("ArrowDown", 40);
  assert.deepEqual(await tab.run("clicked"), ["submit", "large"]);
  const [key, click] = [["key_press", "mouse_keyboard"], ["click", "mouse_keyboard"]];
  assert.deepEqual(await tab.recorded(), [key, key, key]);

  // The user clicks while a key is down, and presses a key on the button itself.
  const shift = { key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 };
  await tab.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...shift });
  await tab.click(10, 10);
  await tab.send("Input.dispatchKeyEvent", { type: "keyUp", ...shift });
  await tab.run("document.getElementById('submit').focus()");
  await tab.press("Enter", 13, "\r");
  await tab.press(" ", 32, " ", "Space");
  assert.deepEqual(await tab.run("clicked.slice(2)"), ["button", "submit", "submit"]);
  const madeUp = ["key_press", "programmatic"];
  assert.deepEqual((await tab.recorded()).slice(3), [key, click, key, madeUp, click, key, click]);

  // No key is down here. A screen reader clicks like this too.
  await tab.run("document.getElementById('search').focus()");
  await tab.press("a", 65, "a");
  await tab.send("Input.dispatchKeyEvent", { type: "char", text: "\r" });
  assert.deepEqual(await tab.run("clicked.slice(5)"), ["submit"]);
  assert.deepEqual((await tab.recorded()).slice(10), [key, click]);
});

test("a form that the browser fills in was not typed", async () => {
  const tab = await open("autofill");
  await tab.run(`{
    const field = (name) => '<input autocomplete="' + name + '">';
    document.getElementById("drawing").innerHTML = "<form>" + field("name") + field("postal-code") + "</form>";
    window.fields = [...document.querySelectorAll("form input")];
    window.filled = [];
    document.addEventListener("keydown", (event) => filled.push(event.isTrusted), true);
  }`);
  await tab.click(310, 10);
  await tab.press("a", 65, "a");
  await tab.run("fields[0].value = ''; filled.length = 0;");
  await tab.pause(600);
  const { result } = await tab.send("Runtime.evaluate", { expression: "fields[0]" });
  const { node } = await tab.send("DOM.describeNode", { objectId: result.objectId });
  const address = [["NAME_FULL", "Test Person"], ["ADDRESS_HOME_ZIP", "12345"]];
  await tab.send("Autofill.enable");
  await tab.send("Autofill.trigger", {
    fieldId: node.backendNodeId,
    address: { fields: address.map(([name, value]) => ({ name, value })) },
  });
  await tab.until("fields[1].value");
  assert.deepEqual(await tab.run("fields.map((field) => field.value)"), ["Test Person", "12345"]);
  // Chrome sends an event for each field, as if a key had been pressed.
  assert.deepEqual(await tab.run("filled"), [true, true]);
  // Nor is it an input after which the page scrolls.
  await tab.run("scrollTo(0, 30)");
  await tab.until("collector.recordedEvents > 2");
  assert.deepEqual(await tab.recorded(), [
    ["click", "mouse_keyboard"],
    ["key_press", "mouse_keyboard"],
    ["scroll", "programmatic", 30],
  ]);
});

test("the time is that of the event, not of the moment when a busy page gets to it", async () => {
  const slow = `window.seen = [];
    for (const type of ["click", "keydown", "pointermove", "scroll"]) {
      addEventListener(type, (event) => {
        seen.push(Math.round(event.timeStamp));
        const end = performance.now() + 30;
        while (performance.now() < end);
      }, true);
    }`;
  const tab = await open("busy", `${slow}\n${RECORD}`);
  await tab.mouse("mouseMoved", 5, 10);
  await tab.mouse("mouseMoved", 10, 10);
  await tab.click(10, 10);
  await tab.press("a", 65, "a");
  await tab.run("document.getElementById('box').scrollTop = 10");
  await tab.until("collector.recordedEvents === 4");
  const events = await tab.run("collector.snapshot()");
  assert.deepEqual(events.map((e) => e.event_kind), ["pointer_move", "click", "key_press", "scroll"]);
  const [, ...seen] = await tab.run("seen");
  assert.deepEqual(events.map((e) => e.occurred_ms), seen);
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

test("a part that the page takes out and puts back is at its top again", async () => {
  const tab = await open("moved");
  let top = 0;
  const wheel = async (x) => {
    const count = await tab.run("collector.recordedEvents");
    await tab.wheel(x, 300, 100);
    await tab.until(`collector.recordedEvents > ${count}`);
    await tab.until(`performance.now() - collector.snapshot().at(-1).occurred_ms > 100`);
  };
  await tab.run(`{
    window.box = document.getElementById("box");
    window.host = document.getElementById("host");
    host.attachShadow({ mode: "open" }).innerHTML =
      '<section><div style="height: 200px; overflow: auto"><p style="height: 3000px"></p></div></section>';
    window.section = host.shadowRoot.firstChild;
    window.inner = section.firstChild;
  }`);
  await tab.mouse("mouseMoved", 400, 300);
  const steps = [
    [100, "box", "document.body.append(box)"],
    [100, "box", "document.body.prepend(box)"],
    [400, "inner", "document.body.append(host)"],
    [400, "inner", "section.append(inner)"],
    [400, "inner", "host.shadowRoot.append(section)"],
  ];
  for (const [x, name, move] of steps) {
    await wheel(x);
    assert.equal(await tab.run(`${name}.scrollTop`), 100);
    await tab.run(move);
    assert.equal(await tab.run(`${name}.scrollTop`), 0);
  }
  // Something else is removed, and this moves a part that keeps its place.
  await wheel(100);
  await tab.run("document.getElementById('button').remove(); document.body.moveBefore(box, null)");
  await wheel(100);
  assert.equal(await tab.run("box.scrollTop"), 200);
  await wheel(400);
  const scrolls = (await tab.recorded()).filter(([kind]) => kind === "scroll");
  assert.deepEqual(scrolls, Array(8).fill(["scroll", "mouse_keyboard", 100]));
});

/** A part of the page with rows in it, and functions that add more. */
const ROWS = `{
  const rows = (count, height = 50) =>
    \`<p style="height: \${height}px; margin: 0 0 10px">Row</p>\`.repeat(count);
  window.list = document.querySelector("#box > div");
  window.box = document.getElementById("box");
  window.fill = (count, height) => {
    list.style.height = "auto";
    list.innerHTML = rows(count, height);
  };
  window.addAbove = (count) => list.insertAdjacentHTML("afterbegin", rows(count));
  window.addBelow = (count) => list.insertAdjacentHTML("beforeend", rows(count));
}`;
async function openRows(name, count, top, height) {
  const tab = await open(name, `${RECORD}\n${ROWS}`);
  await tab.run(`fill(${count}, ${height}); box.scrollTop = ${top}`);
  if (top > 0) await tab.until("collector.recordedEvents === 1");
  await tab.pause(100);
  /** How far each scroll went since the part was at its place. */
  const steps = async () => {
    await tab.pause(200);
    const scrolls = (await tab.recorded()).filter(([kind]) => kind === "scroll");
    return scrolls.slice(top > 0 ? 1 : 0).map(([, , step]) => step);
  };
  const turn = async (deltaY) => {
    const before = await tab.run("box.scrollTop");
    await tab.wheel(100, 300, deltaY);
    await tab.until(`box.scrollTop !== ${before}`);
    await tab.pause(100);
  };
  return { ...tab, steps, turn };
}

for (const [what, height] of [["rows", 50], ["rows that are higher than what is seen", 400]]) {
  test(`what is added above ${what} is no scroll, although the scrollbar moves`, async () => {
    const tab = await openRows("above", 60, 1500, height);
    for (const [count, deltaY] of [[20, -100], [3, -100], [20, 100], [1, 100]]) {
      await tab.turn(deltaY);
      const top = await tab.run("box.scrollTop");
      await tab.run(`addAbove(${count})`);
      await tab.until(`box.scrollTop === ${top + 60 * count}`);
      // Now it comes in the same moment in which the user goes on.
      await tab.run(`box.addEventListener("wheel", () => addAbove(${count}), { once: true })`);
      await tab.turn(deltaY);
    }
    assert.deepEqual(await tab.steps(), [-100, -100, -100, -100, 100, 100, 100, 100]);
  });
}

test("a picture that gets its height above what is seen of the page is no scroll", async () => {
  const tab = await open("late-picture");
  await tab.run(`{
    document.body.style.height = "auto";
    document.body.innerHTML = '<div id="picture"></div>' + '<p style="height: 40.5px">Text</p>'.repeat(200);
  }`);
  let [top, height] = [0, 0];
  const look = () => tab.run("[scrollY, document.documentElement.scrollHeight]");
  const differences = new Set();
  for (const [step, more] of [[200, 0], [200, 1500], [200, 20.5], [200, 20.5], [200, 20.5], [-200, 900]]) {
    const before = await look();
    await tab.run(`document.getElementById("picture").style.height = "${(height += more)}px"`);
    await tab.until(`Math.abs(scrollY - ${top + more}) <= 2`);
    await tab.pause(100);
    const now = await look();
    differences.add(Math.abs(now[0] - before[0] - (now[1] - before[1])));
    top = now[0];
    await tab.wheel(400, 300, step);
    await tab.until(`scrollY === ${(top += step)}`);
    await tab.pause(100);
  }
  const user = (step) => ["scroll", "mouse_keyboard", step];
  assert.deepEqual(await tab.recorded(), [200, 200, 200, 200, 200, -200].map(user));
  // The browser rounds the height of the page and the place of the scrollbar, each in its own way.
  assert.deepEqual([...differences].sort(), [0, 1]);
});

test("what is added above while a finger scrolls is no scroll", async () => {
  const tab = await openRows("above-finger", 60, 1500);
  await tab.touchScreen();
  await tab.run(`{
    let scrolls = 0;
    box.addEventListener("scroll", () => ++scrolls % 5 === 0 && addAbove(20));
  }`);
  await tab.touch("touchStart", [100, 210]);
  for (let y = 220; y <= 390; y += 10) await tab.touch("touchMove", [100, y]);
  await tab.touch("touchEnd");
  const steps = await tab.steps();
  assert.ok(steps.length > 10 && steps.every((step) => step < 0), String(steps));
  const [top, height] = await tab.run("[box.scrollTop, box.scrollHeight]");
  const added = height - 60 * 60;
  assert.ok(added >= 2 * 1200, String(added));
  const sum = steps.reduce((total, step) => total + step);
  assert.ok(Math.abs(sum - (top - added - 1500)) <= 1, `${sum} is not ${top - added - 1500}`);
});

test("a page that puts the scrollbar back itself after it added something did not scroll", async () => {
  const tab = await openRows("restores", 20, 100);
  await tab.run(`{
    box.style.overflowAnchor = "none";
    window.load = () => {
      const before = box.scrollHeight;
      addAbove(10);
      box.scrollTop += box.scrollHeight - before;
    };
  }`);
  await tab.turn(-100);
  await tab.run("load()");
  await tab.until("box.scrollTop === 600");
  await tab.turn(-100);
  assert.deepEqual(await tab.steps(), [-100, -100]);
});

test("a page that turns the wheel into its own scrolling can add something before and during it", async () => {
  const tab = await openRows("own-wheel", 60, 1500);
  await tab.run(`box.addEventListener("wheel", (event) => {
    event.preventDefault();
    addAbove(20);
    setTimeout(() => {
      addAbove(20);
      box.scrollTop -= 100;
    }, 100);
  }, { passive: false })`);
  await tab.wheel(100, 300, -100);
  await tab.until("box.scrollTop === 3800");
  assert.deepEqual(await tab.steps(), [-100]);
});

for (const what of ["part", "page"]) {
  test(`in a ${what} that grows by as much as the user scrolls, every scroll counts`, async () => {
    const tab = await openRows("endless", 1, 0);
    await tab.run(`{
      if (${what === "page"}) {
        document.body.style.height = "auto";
        document.body.replaceChildren(list);
        box = document.scrollingElement;
      }
      const more = () => {
        while (box.scrollHeight < box.scrollTop + box.clientHeight + 1000) addBelow(1);
      };
      more();
      addEventListener("scroll", more, true);
      window.height = box.scrollHeight;
    }`);
    for (let i = 0; i < 4; i++) await tab.turn(120);
    // Often enough that nothing is left of what was in view.
    for (let i = 0; i < 8; i++) {
      await tab.run("box.scrollTop += 120");
      await tab.pause(100);
    }
    assert.deepEqual(await tab.steps(), Array(12).fill(120));
    assert.equal(await tab.run("box.scrollHeight - height"), 12 * 120);
  });
}

test("a section that opens in view does not change how far the next scroll goes", async () => {
  const tab = await openRows("opens", 60, 300);
  const open = async () => {
    await tab.run(`{
      const inView = (row) => row.getBoundingClientRect().top >= box.getBoundingClientRect().top;
      [...list.children].find(inView).style.height = "350px";
    }`);
    await tab.pause(100);
  };
  await tab.turn(100);
  await open();
  await tab.turn(100);
  await open();
  await tab.run("box.scrollTop += 200");
  assert.deepEqual(await tab.steps(), [100, 100, 200]);
});

test("the element by which movement is measured is looked for only when it is out of view", async () => {
  const tab = await openRows("looks", 60, 300);
  await tab.run(`{
    const { elementFromPoint } = Document.prototype;
    window.looks = 0;
    Document.prototype.elementFromPoint = function (x, y) {
      looks += 1;
      return elementFromPoint.call(this, x, y);
    };
  }`);
  for (let i = 0; i < 20; i++) await tab.turn(10);
  assert.deepEqual(await tab.steps(), Array(20).fill(10));
  // It begins near the middle of a part that is 200 high.
  const looks = await tab.run("looks");
  assert.ok(looks >= 1 && looks <= 3, String(looks));
});

for (const [what, height] of [["short messages", 50], ["one long message", 3000]]) {
  test(`a chat of ${what} that follows its answer scrolls`, async () => {
    const tab = await openRows("answer", 3000 / height, 1, height);
    await tab.run("box.scrollTop = box.scrollHeight");
    await tab.until("collector.recordedEvents === 2");
    for (const growth of [60, 20, 100]) {
      await tab.run(`{
        list.lastChild.style.height = list.lastChild.offsetHeight + ${growth} + "px";
        box.scrollTop = box.scrollHeight;
      }`);
      await tab.pause(50);
    }
    assert.deepEqual((await tab.steps()).slice(1), [60, 20, 100]);
  });
}

test("a page without a doctype scrolls too", async () => {
  const tab = await open("quirks", RECORD, "");
  assert.equal(await tab.run("document.compatMode"), "BackCompat");
  await tab.wheel(400, 450, 200);
  await tab.until("scrollY === 200 && collector.recordedEvents > 0");
  await tab.pause(100);
  assertScrolls(await tab.recorded(), "mouse_keyboard", 200);
});

test("a part that scrolls while the page removes something else is recorded", async () => {
  const tab = await open("removes");
  await tab.run(`{
    const box = document.getElementById("box");
    box.scrollTop = 100;
    setTimeout(() => {
      box.scrollTop = 150;
      document.getElementById("button").remove();
    }, 200);
  }`);
  await tab.until("collector.recordedEvents === 2");
  const script = "programmatic";
  assert.deepEqual(await tab.recorded(), [["scroll", script, 100], ["scroll", script, 50]]);
});

test("a part that the page throws away is not kept in memory", async () => {
  const tab = await open("thrown-away");
  await tab.run(`{
    const box = document.getElementById("box");
    box.scrollTop = 100;
    window.gone = new WeakRef(box);
  }`);
  await tab.until("collector.recordedEvents === 1");
  await tab.run("gone.deref().remove()");
  // Chrome itself keeps the last thing that somebody looked for until the next frame.
  await tab.pause(100);
  await tab.send("HeapProfiler.collectGarbage");
  assert.equal(await tab.run("gone.deref() === undefined"), true);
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
    button.dispatchEvent(new PointerEvent("pointerout", move));
    document.dispatchEvent(new PointerEvent("pointermove", { ...move, clientX: 5 }));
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

  await tab.fling(300, 600, 400);
  await tab.until("scrollY > 0 && collector.snapshot().every((e) => performance.now() - e.occurred_ms > 300)");
  // The finger moves a little before the browser turns the movement into scrolling.
  const events = (await tab.recorded()).slice(2);
  const first = events.findIndex(([kind]) => kind === "scroll");
  const moves = events.slice(0, first).map(([kind, mode]) => `${kind} ${mode}`);
  assert.deepEqual(new Set(moves), new Set(["pointer_move touch"]));
  assertScrolls(events.slice(first), "touch", await tab.run("scrollY"));

  // Then someone goes on at a computer with a mouse.
  await tab.send("Emulation.clearDeviceMetricsOverride");
  await tab.touchScreen(false);
  await tab.wheel(100, 100, 100);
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
  await tab.fling(100, 380, 150);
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

test("a page glides for at most five seconds after a finger was lifted", async () => {
  const tab = await open("long-fling");
  await tab.touchScreen();
  await tab.run(`{
    let ahead = 0;
    const { now } = performance;
    performance.now = () => now.call(performance) + ahead;
    addEventListener("touchend", () => (window.scrolls = 0));
    addEventListener("scroll", () => {
      scrolls += 1;
      // As if it had glided for four seconds, and then for five.
      if (scrolls === 2) ahead = 4000;
      if (scrolls === 4) ahead = 5000;
    }, true);
    addEventListener("scrollend", () => (window.stopped = true), true);
  }`);
  await tab.fling(100, 380, 150);
  await tab.until("window.stopped");
  const events = (await tab.recorded()).filter(([kind]) => kind === "scroll").slice(-(await tab.run("scrolls")));
  const modes = events.map(([, mode]) => mode);
  assert.ok(modes.length > 5, String(modes));
  assert.deepEqual(modes, modes.map((_, i) => (i < 4 ? "touch" : "programmatic")));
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

test("a touch that the system takes away is over", async () => {
  const tab = await open("cancelled");
  await tab.touchScreen();
  await tab.touch("touchStart", [100, 380]);
  await tab.touch("touchMove", [100, 340]);
  await tab.touch("touchMove", [100, 300]);
  await tab.until("document.getElementById('box').scrollTop > 0");
  await tab.touch("touchCancel");
  await isOver(tab, "touch", await tab.run("document.getElementById('box').scrollTop"));
});

test("a finger is lifted, although the page has removed what it touched", async () => {
  const tab = await open("removed-touch");
  await tab.touchScreen();
  await tab.run(`{
    const content = document.querySelector("#box > div");
    content.innerHTML = "<p>Answer</p><p style='height: 500px'>Text</p>";
    const text = content.lastChild;
    document.getElementById("box").addEventListener("scroll", () => text.remove());
    window.lifts = 0;
    addEventListener("touchend", () => lifts++, true);
  }`);
  await tab.touch("touchStart", [100, 380]);
  for (const y of [340, 300]) await tab.touch("touchMove", [100, y]);
  await tab.until("document.getElementById('box').scrollTop > 0");
  await tab.pause(700);
  // The finger is still there.
  await tab.touch("touchMove", [100, 260]);
  await tab.pause(100);
  await tab.touch("touchEnd");
  assert.equal(await tab.run("lifts"), 0);
  await isOver(tab, "touch", await tab.run("document.getElementById('box').scrollTop"));
});

test("one of two fingers is lifted, and the other one goes on", async () => {
  const tab = await open("one-of-two");
  await tab.touchScreen();
  const top = () => tab.run("document.getElementById('box').scrollTop");
  await tab.touch("touchStart", [60, 380], [140, 380]);
  for (const y of [350, 320]) await tab.touch("touchMove", [60, y], [140, y]);
  await tab.until("document.getElementById('box').scrollTop > 0");
  await tab.touch("touchEnd", [140, 320, 1]);
  // Only the user can lift the other one.
  await tab.run("dispatchEvent(new TouchEvent('touchend'))");
  const before = await top();
  // It rests for longer than a page glides.
  await tab.advance(6000);
  for (const y of [290, 260]) await tab.touch("touchMove", [60, y]);
  await tab.until(`document.getElementById('box').scrollTop > ${before}`);
  await tab.pause(100);
  await tab.touch("touchEnd");
  await isOver(tab, "touch", await top());
});

test("an input is over when the next one begins", async () => {
  const tab = await open("next-input");
  await tab.touchScreen();
  await tab.touch("touchStart", [100, 380]);
  for (const y of [340, 300]) await tab.touch("touchMove", [100, y]);
  await tab.until("document.getElementById('box').scrollTop > 0");
  await tab.pause(100);
  await tab.press("a", 65, "a");
  // As if it had been scrolling for longer than a page glides.
  await tab.advance(6000);
  await tab.run("document.getElementById('box').scrollTop += 10");
  await tab.until("collector.snapshot().at(-1).input_mode === 'programmatic'");
  assert.deepEqual((await tab.recorded()).at(-1), ["scroll", "programmatic", 10]);
});

test("a part goes on gliding when another one stops", async () => {
  const tab = await open("two-parts");
  await tab.touchScreen();
  await tab.run(`{
    const other = document.getElementById("drawing");
    other.style.overflow = "auto";
    other.innerHTML = '<p style="height: 3000px">Other</p>';
    let ahead = 0;
    const { now } = performance;
    performance.now = () => now.call(performance) + ahead;
    let scrolls = -Infinity;
    addEventListener("touchend", () => (scrolls = 0), true);
    addEventListener("scroll", () => {
      scrolls += 1;
      // So late, only the glide says that the user has set this in motion.
      if (scrolls === 2) ahead = 1000;
      if (scrolls === 4) other.scrollTop = 10;
    }, true);
    window.stopped = [];
    addEventListener("scrollend", ({ target }) => stopped.push(target.id), true);
  }`);
  await tab.fling(100, 380, 150);
  await tab.until("stopped.includes('box')");
  assert.deepEqual(await tab.run("stopped"), ["drawing", "box"]);
  const events = (await tab.recorded()).filter(([kind]) => kind === "scroll");
  const other = events.findIndex(([, mode]) => mode === "programmatic");
  assert.deepEqual(events.splice(other, 1), [["scroll", "programmatic", 10]]);
  assert.ok(events.length > other + 1);
  assertScrolls(events, "touch", await tab.run("document.getElementById('box').scrollTop"));
});

const TAKE_IT = 'addEventListener("dragover", (event) => event.preventDefault());';
for (const [what, page] of [
  ["dragged and dropped", TAKE_IT],
  ["dragged and dropped, and removed by the page,", `${TAKE_IT} addEventListener("drop", () => dragged.remove());`],
  ["dragged to where nothing takes it", ""],
]) {
  test(`something that was ${what} is no longer held`, async () => {
    const tab = await open("drag");
    await tab.run(`{
      const thing = document.createElement("p");
      Object.assign(thing, { textContent: "Thing", draggable: true });
      document.querySelector("#box > div").append(thing);
      thing.addEventListener("dragstart", () => (window.dragged = thing));
      for (const type of ["drop", "dragend"]) addEventListener(type, () => (window.dropped = true));
      ${page}
    }`);
    await tab.mouse("mousePressed", 20, 225);
    for (const x of [40, 80, 120]) {
      await tab.mouse("mouseMoved", x, 300, { button: "left", buttons: 1 });
    }
    await tab.until("window.dragged");
    await tab.mouse("mouseReleased", 120, 300);
    await tab.until("window.dropped");
    await tab.pause(600);
    await tab.run("document.getElementById('box').scrollTop = 10");
    await tab.until("collector.snapshot().at(-1)?.event_kind === 'scroll'");
    assert.deepEqual((await tab.recorded()).at(-1), ["scroll", "programmatic", 10]);
  });
}

test("a button that opened a menu is no longer held, although its release never comes", async () => {
  const tab = await open("menu");
  await tab.mouse("mousePressed", 100, 300, { button: "right" });
  await tab.pause(600);
  await tab.run("document.getElementById('box').scrollTop = 10");
  await tab.until("collector.recordedEvents === 1");
  assert.deepEqual(await tab.recorded(), [["scroll", "programmatic", 10]]);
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

/** A web component whose content is scrolled down by 300. */
const COMPONENT = `const component = (host, name) => {
    const root = host.attachShadow({ mode: "open" });
    root.innerHTML = '<div style="height: 200px; overflow: auto"><p style="height: 3000px"></p></div>';
    window[name] = root.firstChild;
    return root;
  };
  const root = component(document.getElementById("host"), "outer");
  outer.scrollTop = 300;`;

test("scrolling is recorded in web components, also in nested and in later ones", async () => {
  const wheel = async (tab, name, top, deltaY) => {
    const count = await tab.run("collector.recordedEvents");
    await tab.wheel(400, 300, deltaY);
    await tab.until(`${name}.scrollTop === ${top}`);
    await tab.until(`collector.recordedEvents > ${count}`);
  };
  const user = (value) => ["scroll", "mouse_keyboard", value];

  const before = await open("component-before", `${COMPONENT}
    const nested = document.createElement("div");
    root.append(nested);
    component(nested, "inner");
    await new Promise((done) => requestAnimationFrame(() => setTimeout(done)));
    ${RECORD}`);
  await wheel(before, "outer", 500, 200);
  await before.run("inner.scrollTop = 70");
  await before.until("collector.recordedEvents === 2");
  assert.deepEqual(await before.recorded(), [user(200), ["scroll", "programmatic", 70]]);

  // A page usually defines its components after it has started to record.
  const loading = await open("component-loading", `${RECORD}\n${COMPONENT}`);
  await loading.until("document.readyState === 'complete'");
  await loading.pause(50);
  await loading.run("outer.scrollTop = 310");
  await loading.until("collector.recordedEvents === 1");
  assert.deepEqual(await loading.recorded(), [["scroll", "programmatic", 10]]);

  const later = await open("component-later");
  await later.run(`{ ${COMPONENT} }`);
  await later.pause(50);
  await later.mouse("mouseMoved", 400, 300);
  await wheel(later, "outer", 500, 200);
  await wheel(later, "outer", 400, -100);
  assert.deepEqual(await later.recorded(), [user(200), user(-100)]);
});

test("a later web component is also found by a key press, a touch or a turn of the wheel", async () => {
  const byKey = await open("component-key");
  await byKey.run(`{ ${COMPONENT} outer.tabIndex = 0; outer.focus(); }`);
  await byKey.pause(50);
  await byKey.press("ArrowDown", 40);
  await byKey.until("outer.scrollTop === 340");
  await byKey.until("performance.now() - collector.snapshot().at(-1).occurred_ms > 100");
  assertScrolls((await byKey.recorded()).slice(1), "mouse_keyboard", 40);

  const byTouch = await open("component-touch");
  await byTouch.touchScreen();
  await byTouch.run(`{ ${COMPONENT} }`);
  await byTouch.pause(50);
  await byTouch.touch("touchStart", [400, 300]);
  await byTouch.touch("touchEnd");
  await byTouch.until("collector.recordedEvents === 1");
  await byTouch.run("outer.scrollTop = 310");
  await byTouch.until("collector.recordedEvents === 2");
  assert.deepEqual(await byTouch.recorded(), [["click", "touch"], ["scroll", "touch", 10]]);

  // It appears under a mouse that rests. The first turn can be over before it is found.
  const byWheel = await open("component-wheel");
  await byWheel.mouse("mouseMoved", 400, 300);
  await byWheel.run(`{ ${COMPONENT} }`);
  await byWheel.pause(50);
  for (const top of [400, 500]) {
    await byWheel.wheel(400, 300, 100);
    await byWheel.until(`outer.scrollTop === ${top}`);
    await byWheel.pause(100);
  }
  assert.deepEqual((await byWheel.recorded()).at(-1), ["scroll", "mouse_keyboard", 100]);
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

test("a finger that is lifted does not end the movement of the other one", async () => {
  const tab = await open("other-finger");
  await tab.touchScreen();
  await tab.touch("touchStart", [310, 50], [450, 50]);
  await tab.touch("touchMove", [320, 50], [440, 50]);
  await tab.touch("touchEnd", [440, 50, 1]);
  await tab.touch("touchMove", [320, 80]);
  await tab.touch("touchEnd");
  const moves = (await tab.recorded()).filter(([kind]) => kind === "pointer_move");
  assert.deepEqual(moves.map(([, , step]) => step.join()).sort(), ["-10,0", "0,30", "10,0"]);
});

test("the way of the mouse in another tab is no movement", async () => {
  const tab = await open("tab");
  await tab.mouse("mouseMoved", 10, 10);
  await tab.mouse("mouseMoved", 15, 10);
  const other = await chrome.open(site.elsewhere);
  await other.send("Page.bringToFront");
  await tab.until("document.hidden");
  await tab.send("Page.bringToFront");
  await tab.until("!document.hidden");
  await tab.mouse("mouseMoved", 600, 400);
  await tab.mouse("mouseMoved", 600, 407);
  const events = await tab.run("collector.snapshot().map((e) => [e.dx, e.dy, e.segment_id])");
  // Nothing of this page is missing, so its recording goes on.
  assert.deepEqual(events, [[5, 0, 0], [0, 7, 0]]);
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

const HERE = "127.0.0.1";
const IN_COMPONENT = 'document.body.appendChild(document.createElement("div")).attachShadow({ mode: "open" })';
for (const [what, tag, host, root = "document.body"] of [
  ["a frame of the same site", "iframe", HERE],
  ["a frame of another site", "iframe", "localhost"],
  ["a frame in a web component", "iframe", HERE, IN_COMPONENT],
  ["a page in an object", "object", HERE],
  ["an embedded page", "embed", HERE],
]) {
  test(`the way of the mouse through ${what} is no movement`, async () => {
    const inside = "addEventListener('pointermove', () => parent.postMessage('moved', '*'));";
    const address = new URL(site.page("inside", inside));
    address.hostname = host;
    const tab = await open("around");
    /** Moves the mouse as a hand does. Commands to the debugger skip what the browser does between frames. */
    const moveTo = (...points) => tab.run(`new Promise((done) => {
      const actions = ${JSON.stringify(points)}.flatMap(([x, y]) =>
        [{ name: "pointerMove", x, y }, { name: "pause", duration: 0.05 }]);
      chrome.gpuBenchmarking.pointerActionSequence([{ source: "mouse", actions }], done);
    })`);
    await tab.run(`new Promise((done) => {
      window.frame = document.createElement("${tag}");
      frame.type = "text/html";
      frame[frame instanceof HTMLObjectElement ? "data" : "src"] = ${JSON.stringify(address)};
      frame.style = "position: absolute; left: 100px; top: 100px; width: 400px; height: 300px; border: 0";
      frame.onload = () => done();
      addEventListener("message", () => (window.movedInside = true));
      ${root}.append(frame);
    })`);
    await moveTo([50, 150], [90, 150], [120, 150], [300, 350], [480, 390], [520, 390], [530, 395]);
    await tab.until("window.movedInside");
    // Then the page takes the frame away while the mouse is in it.
    await moveTo([480, 390], [300, 200]);
    await tab.run("frame.remove()");
    await moveTo([450, 390], [450, 380]);
    const user = (...way) => ["pointer_move", "mouse_keyboard", way];
    assert.deepEqual(await tab.recorded(), [user(40, 0), user(10, 5), user(0, -10)]);
  });
}

test("a key press comes from the keyboard, unless it was on the screen", async () => {
  const tab = await open("keys");
  let count = 0;
  /** With what a key was pressed on a real keyboard, and on one on the screen. */
  const type = async () => {
    await tab.press("a", 65, "a");
    await tab.press("Unidentified", 229, undefined, "");
    const keys = (await tab.recorded()).filter(([kind]) => kind === "key_press");
    return keys.map(([, mode]) => mode).slice(count, (count = keys.length));
  };
  const tap = async (x, y) => {
    const before = await tab.run("collector.recordedEvents");
    await tab.touch("touchStart", [x, y]);
    await tab.touch("touchEnd");
    await tab.until(`collector.recordedEvents > ${before}`);
  };
  const mouse = "mouse_keyboard";
  assert.deepEqual(await type(), [mouse, mouse]);
  await tab.click(50, 120, { pointerType: "pen" });
  assert.deepEqual(await type(), [mouse, "unknown"]);
  await tab.touchScreen();
  await tap(50, 120);
  assert.deepEqual(await type(), [mouse, "touch"]);
  // Moving the mouse is enough to be back at it, and so is its wheel.
  await tab.mouse("mouseMoved", 60, 120);
  assert.deepEqual(await type(), [mouse, mouse]);
  await tap(50, 120);
  await tab.wheel(400, 450, 10);
  await tab.until("scrollY === 10");
  assert.deepEqual(await type(), [mouse, mouse]);
  await tab.run("scrollTo(0, 0)");
  // A click by a key is made with what the key was pressed with.
  await tap(50, 120);
  await tab.run("document.getElementById('button').focus()");
  await tab.press("Enter", 13, "\r", "");
  await tab.press("Enter", 13, "\r");
  assert.deepEqual((await tab.recorded()).slice(-4), [
    ["key_press", "touch"], ["click", "touch"], ["key_press", mouse], ["click", mouse],
  ]);
  // Chrome leaves the place of such a key empty, but the standard has a word for it too.
  await tap(50, 120);
  await tab.run(`{ Object.defineProperty(KeyboardEvent.prototype, "code", { value: "Unidentified" }); undefined; }`);
  await tab.press("a", 65, "a");
  assert.deepEqual((await tab.recorded()).at(-1), ["key_press", "touch"]);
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
  const observers = `window.observing = 0;
    const { observe, disconnect } = MutationObserver.prototype;
    MutationObserver.prototype.observe = function (...of) { observing += 1; observe.apply(this, of); };
    MutationObserver.prototype.disconnect = function () { observing = 0; disconnect.call(this); };`;
  const tab = await open("listeners", `${observers}\n${RECORD}`);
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
  assert.equal(await tab.run("observing"), 2);
  await tab.run("stop()");
  assert.deepEqual(await listeners(), [[], [], []]);
  assert.equal(await tab.run("observing"), 0);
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

test("a finger that was down when the page was left is not there when it is shown again", async () => {
  const tab = await open("back-touch");
  await tab.touchScreen();
  await tab.touch("touchStart", [100, 380]);
  for (const y of [340, 300]) await tab.touch("touchMove", [100, y]);
  await tab.until("document.getElementById('box').scrollTop > 0");
  await tab.pause(100);
  await tab.visit(site.elsewhere);
  await tab.touch("touchEnd");
  await tab.back();
  await tab.until("window.ready");
  const count = await tab.run("collector.recordedEvents");
  await tab.run("document.getElementById('box').scrollTop += 10");
  await tab.until(`collector.recordedEvents > ${count}`);
  assert.deepEqual((await tab.recorded()).at(-1), ["scroll", "programmatic", 10]);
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
    import { HalbrandBrowserEngine } from "\${location.origin}/node_modules/@halbrand/browser/dist/index.js";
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
  assert.equal(
    await error(`recordPage("trial-01")`),
    'TypeError: the first argument of recordPage must be a collector: new BrowserSessionCollector("trial-01")'
  );
});
