# @halbrand/browser

Records what happens on a web page without its content, and extracts the same features from it as the Python package. **Experimental, and not on npm.**

It records clicks, key presses, pointer movement, scrolling, and actions that you name. For each it keeps the time, how far it moved, and how it was made: with a mouse or keyboard, a touch, a pen or by a script. For keys and scrolling, how it was made is [partly a guess](#limits). It never records which key was pressed, text, form contents, clipboard data, screenshots, positions or addresses.

Tell people that you record them, and ask first.

## Install

You need Node.js (20.16, or 22.3 and newer), Rust with the `wasm32-unknown-unknown` target, and `wasm-bindgen-cli` 0.2.131. Build the package in the folder `packages/halbrand-browser` of the [Halbrand repository](https://github.com/myselfadityaranjan/halbrand):

```sh
npm ci
npm pack   # builds everything and writes halbrand-browser-0.4.0.tgz
```

Then run `npm install` with the path of that file in your own project.

## 1. Record a page and send it

```js
import { BrowserSessionCollector, recordPage, sendBatches } from "@halbrand/browser";

const collector = new BrowserSessionCollector("trial-01");
const stopRecording = recordPage(collector);
const stopSending = sendBatches(collector, {
  send: (batch) =>
    fetch("/events", {
      method: "POST",
      body: JSON.stringify(batch),
      keepalive: true,
      signal: AbortSignal.timeout(10_000),
      referrerPolicy: "strict-origin",
      redirect: "error",
    }),
});
```

Do this before your own scripts add listeners to `window`. Such a listener can stop an event, and `recordPage()` does not see it then.

This sends every second, and when the user hides or leaves the page. Events stay in memory until your server answers with a status such as 204. Otherwise they are sent again: at first after a second, then less and less often, but at least every 10 seconds. When the browser says that it is online again, it sends at once.

Keep the last four settings:

- Without `keepalive`, the browser cancels the last request when the page closes.
- Without `signal`, a server that never answers blocks everything after that request.
- Without `referrerPolicy`, the browser tells your server the full address of the page with every request, and many servers write it into their logs. With it, it only names the site.
- Without `redirect`, events are lost if your server redirects to another page, such as a login page, because the answer of that page counts as a yes. With it, every redirect is a failure, also one with status 307 or 308, which would have worked. So give `fetch()` the final address.

If the trial ends while the page is still open, stop both:

```js
stopRecording();
let unconfirmed = await stopSending();
while (unconfirmed.length > 0 && confirm("The recording was not sent. Try again?")) {
  unconfirmed = await stopSending();
}
```

`stopSending()` sends the rest. If that fails, it tries again, and gives up when your server has confirmed nothing for 10 seconds. Then it waits for the last request to end, which can take 10 seconds more. If the user hides the page while it waits, it sends once more, and takes longer.

You get back the events that the server did not confirm. Call it again to go on trying. Between two calls, nothing is sent, not even when the user leaves the page.

If you give up, tell your server how many events there were. Send it `collector.streamId` and `collector.recordedEvents`, for example with your own message that the trial has ended, and put the number into `recorded` [there](#2-receive-it-on-the-server). Then `lost` is right. Do not add `unconfirmed.length` to `lost`, because it can contain these events already.

To record actions of your own, name them first. Use no names that contain something private. Here, `button` is an element of your page:

```js
const collector = new BrowserSessionCollector("trial-01", { actions: ["add_to_cart"] });
button.addEventListener("click", (event) => {
  collector.recordAction("add_to_cart", event.timeStamp);
});
```

Give each action the time of its event, as `recordPage()` does. Use `performance.now()` only for an action without an event, such as the end of a download. While the page is busy, a click waits for its turn, and `performance.now()` is then later than the click. The events would be in the wrong order, and [`timing_v1`](https://myselfadityaranjan.github.io/halbrand/features/) would leave out some of the times between them.

## 2. Receive it on the server

The times in a batch are those of the page's clock. Convert them once, when the batch arrives. A Halbrand study refuses events that were not converted.

```js
import { HalbrandBrowserEngine } from "@halbrand/browser";

const engine = await HalbrandBrowserEngine.load();
const trialStart = Date.now(); // before the page is opened
const stored = new Map(); // in your project, a database
const recorded = new Map();

/** Call this with each batch, and answer with status 204 when it returns. */
export function store(batch) {
  const before = recorded.get(batch.stream_id) ?? 0;
  recorded.set(batch.stream_id, Math.max(before, batch.recorded_events));
  const receivedMs = Date.now() - trialStart;
  const deviceOffsetMs = receivedMs - batch.sent_ms;
  let events;
  try {
    events = engine.toServerClock(batch.events, { deviceOffsetMs, receivedMs });
  } catch (error) {
    console.error(error); // it would be refused again, so the answer is still 204
    return;
  }
  for (const event of events) {
    const name = `${event.stream_id} ${event.seq}`;
    if (!stored.has(name)) stored.set(name, event);
  }
}
```

- An event can arrive twice, so keep only the first copy.
- `toServerClock()` refuses a batch if, for example, an event is older than the trial. Answer 204 all the same. Otherwise the page sends the same events again and again, and no newer ones.
- Anyone can send something to this address. `toServerClock()` also refuses what is not an event, but only you can check who sent it.
- In TypeScript, the type of `batch` is `EventBatch`. This package exports it.

[The same in Python](https://myselfadityaranjan.github.io/halbrand/browser/#receive-it-on-the-server) works too.

## 3. Extract features

```js
const observations = [...stored.values()];
const lost = [...recorded.values()].reduce((sum, count) => sum + count, 0) - observations.length;

const trials = [{ trial_id: "trial-01", observations }];
const tables = engine.extractFeatures(trials, ["counts_v1"], [60_000], {
  extractOptions: { vocabulary: ["click", "key_press"] },
});
for (const { feature_names, rows } of tables) {
  for (const { values } of rows) console.log(feature_names, values);
}
console.log(lost);
```

- `lost` says how many events never arrived or were refused. Store it as `dropped_events` of the trial, because the features alone do not show that the end of a recording is missing.
- `60_000` means that only events count that arrived in the first minute of the trial.
- `vocabulary` lists the actions to count: `click`, `key_press`, `pointer_move`, `scroll`, and your own. An action that never happened has the number 0. [What each view measures](https://myselfadityaranjan.github.io/halbrand/features/) explains every number and setting.

You can also do this on the page, without a server. Then use `collector.snapshot()` instead of `sendBatches()`, and count times from when the page was opened. Use a worker for long recordings: 100,000 events take about a second, in which the page stands still, and up to 160 MB of memory.

## Without a bundler

A browser does not know where `@halbrand/browser` is. Tell it with an import map in the page, above your first script. Here the server hands out the folder `node_modules`:

```html
<script type="importmap">
  {"imports": {"@halbrand/browser": "/node_modules/@halbrand/browser/dist/index.js"}}
</script>
```

The server must hand out two folders of the package, side by side: `dist` with the JavaScript, and `pkg` with the WebAssembly file `halbrand_wasm_bg.wasm`. The file is not next to the JavaScript.

## If load() fails

`load()` gets the file `halbrand_wasm_bg.wasm` from the folder `pkg` of the package. That works in Node.js, in browsers without a bundler, and with webpack 5 and Vite. These need help:

- **Vite 5, 6 and 7, development server.** Add `optimizeDeps: { exclude: ["@halbrand/browser"] }` to `vite.config.js`.
- **esbuild.** Build with `--format=esm --loader:.wasm=file`, and pass the address of the file:

  ```js
  import wasm from "@halbrand/browser/halbrand_wasm_bg.wasm";

  const engine = await HalbrandBrowserEngine.load(new URL(wasm, import.meta.url));
  ```

- **A Content Security Policy.** Add `'wasm-unsafe-eval'` to `script-src`.
- **Anything else.** Pass `load()` the address or the bytes of the file, the answer of `fetch()`, or a `WebAssembly.Module`. The file must come from the same version of this package.

## Limits

- Browsers let a closing page send 64 KiB, in all its requests together. That is about 200 events, and fewer if other scripts on the page send something at that moment. If more are waiting, for example after a time without a connection, the rest is lost. `lost` counts them. If nothing arrives after that moment, for example because the browser crashed or the connection was gone, `lost` cannot include the last events.
- The collector keeps up to 100,000 events that were not sent. Later ones are lost, and `lost` counts them too. `maxEvents` changes the number.
- Every page, frame and worker has a clock of its own. Give each its own collector, with the same trial name.
- You cannot give a collector to a frame (`iframe`, `object` or `embed`) from another site. What the user does in it is missing, and `lost` does not count it.
- The way of the mouse outside the page, in another tab or through a frame is missing too. `pointer_v1` joins the parts before and after it. If the frame is in a web component with a closed shadow root, the way through it counts as one straight movement.
- The time that the user spends in another tab or program counts as a pause between two events.
- While the page holds the mouse, as many games do (pointer lock), its movement is not recorded.
- Only clicks with the main button are recorded, not those with the middle or the right one. `lost` does not count these.
- When the browser fills in a form by itself, nothing is recorded.
- A key can make the browser click something else: Enter in a form clicks its button, and an arrow key selects the next radio button. That is recorded as a key press only. Enter on a button itself is a key press and a click.
- Scrolling sideways is not recorded, only up and down.
- If the page adds something above what the user sees, the browser moves the scrollbar, so that the user goes on seeing the same. This is not recorded. It is recorded as a scroll by mistake if the page also takes something away below at the same moment, or if the user starts to scroll with a key or a finger just then.
- Scrolling inside a web component is not recorded if its shadow root is closed. If the page adds a component after it has loaded, scrolling in it is recorded once the user has moved the pointer over it, or has clicked, pressed a key or turned the wheel in it. That first turn can be missing.
- A program that controls the real mouse or keyboard looks like a person.
- Browsers say how a click or a pointer movement was made, but not how a key press or a scroll was. These are the most likely answers:
  - A key press counts as `touch` if it came from a keyboard on the screen and the user touched the page last. After a pen it is then `unknown`. Every other key press of a user counts as `mouse_keyboard`.
  - A scroll counts as the user's if it starts while they press or up to half a second after they pressed, turned the wheel or used a key, in the same part of the page. It stays theirs until it stops, for at most 5 seconds. So a script that scrolls at that moment is taken for the user.
  - Every other scroll counts as `programmatic`. That is wrong if the browser scrolled by itself, for example to a word that the user searched for, or if the user scrolled from inside a frame.
- It was tried in Chrome only, with touch and pen simulated.
