# @halbrand/browser

Records what happens in a browser without its content, and extracts the same features as the Python package from it. **Experimental, and not on npm.** Build it from the [Halbrand repository](https://github.com/myselfadityaranjan/halbrand). You need Node.js 22, Rust with the target `wasm32-unknown-unknown`, and `wasm-bindgen-cli` 0.2.131:

```sh
cd packages/halbrand-browser
npm ci
npm run build
npm test
```

Then install it in your own project:

```sh
npm install path/to/halbrand/packages/halbrand-browser
```

## In the browser

```js
import { BrowserSessionCollector, HalbrandBrowserEngine } from "@halbrand/browser";

const collector = new BrowserSessionCollector("trial-01", { actions: ["click", "type", "navigate"] });
addEventListener("click", (e) => collector.recordAction("click", e.timeStamp));
addEventListener("wheel", (e) => collector.recordScroll(e.deltaY, e.timeStamp), { passive: true });

const engine = await HalbrandBrowserEngine.load();
const { view } = engine.replayAndExtract("trial-01", collector.snapshot(), 5000, "scroll_v1");
```

Times here count from when the page was opened, so the cutoff of 5000 is five seconds after that.

It records only action names you listed, relative pointer and scroll movement, and times. It never records typed text, keys, form contents, clipboard data, screenshots or URLs. Tell people that you record them, and ask first.

- `engine.extractFeatures(trials, viewNames, cutoffsMs)` extracts many views, cutoffs and trials in one call.
- [What each view measures](https://myselfadityaranjan.github.io/halbrand/features/) explains every number.
- `NaN` and infinite numbers are errors, both when you record and when you pass events to the engine, because JSON would quietly turn them into `null`.

## Sending events to a server

```js
const batch = collector.takeBatch();
```

`takeBatch()` hands over the events in memory and forgets them, so each event is in one batch. Keep a batch until your server has confirmed it, and send it again if it did not.

- Every page load gets a random stream name, so several pages can belong to one trial.
- The collector keeps at most `maxEvents` events, 100,000 by default. Later ones are lost and counted in `collector.droppedEvents`. Send that number too, and store it as the trial's `dropped_events`: the features alone do not show that the end of a recording is missing.

## On the server

A device cannot know when its events reach your server, so recorded times are marked `device_monotonic`. A Halbrand study refuses them until the server converts them:

```js
import { readFile } from "node:fs/promises";
import { HalbrandBrowserEngine } from "@halbrand/browser";

const wasm = new URL(import.meta.resolve("@halbrand/browser/halbrand_wasm_bg.wasm"));
const engine = await HalbrandBrowserEngine.load(await readFile(wasm));

// Both numbers count from the start of the trial.
const events = engine.toServerClock(batch, { deviceOffsetMs, receivedMs });
```

In Python, `halbrand.to_server_clock` does the same. Convert each batch once, as it arrives. A batch that arrives twice is recognised, even if your second estimate of the offset is another one.

## Bundlers

`load()` looks for `halbrand_wasm_bg.wasm` next to the package's JavaScript. Browsers without a bundler and Vite find it there. esbuild does not copy the file by itself, so pass its address and add `--loader:.wasm=file`:

```js
import wasm from "@halbrand/browser/halbrand_wasm_bg.wasm";

const engine = await HalbrandBrowserEngine.load(new URL(wasm, import.meta.url));
```
