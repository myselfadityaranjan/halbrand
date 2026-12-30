# @halbrand/browser

Records what happens in a browser without its content, and extracts the same features as the Python package from it. **Experimental, and not on npm.** Build it from the [Halbrand repository](https://github.com/myselfadityaranjan/halbrand):

```sh
npm ci
npm run build   # needs Rust with the wasm32-unknown-unknown target, and wasm-bindgen-cli 0.2.131
npm test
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

## On the server

A device cannot know when its events reach your server, so recorded times are marked `device_monotonic`. A Halbrand study refuses them until the server converts them:

```js
import { toServerClock } from "@halbrand/browser";

// Both numbers count from the start of the trial.
const events = toServerClock(batch, { deviceOffsetMs, receivedMs });
```
