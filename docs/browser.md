# Record what happens on a web page

The package `@halbrand/browser` records how a person or an agent uses a web page, without what the page says or what is typed. Its events fit into the tables of a [study](data-contract.md), and it can calculate [features](features.md) on the page.

> **Experimental.** The package is not on npm, so you have to build it yourself. [Its README](https://github.com/myselfadityaranjan/halbrand/blob/main/packages/halbrand-browser/README.md) says how.

Tell people that you record them, and ask first. [Responsible use](responsible-use.md) says what else to think of.

## What is recorded

- The names of actions that you listed, such as `click`.
- How far the pointer moved, and how far the page was scrolled. Positions are not recorded.
- When each event happened, and whether it was made with a mouse or keyboard, by touch or by a program.
- Where recording was paused, if you call `recordPrivacyBoundary()` after the pause.

It never records which key was pressed, text, the contents of forms or of the clipboard, screenshots, or addresses of pages. If you record an action that is not in your list, you get an error. So a text from the page cannot slip in as the name of an action.

## From the page to the study

First, record and send. This records clicks:

<!-- not run: it needs a web page; the tests of the package run the same calls -->
```js
import { BrowserSessionCollector } from "@halbrand/browser";

const collector = new BrowserSessionCollector("trial-01", { actions: ["click"] });
addEventListener("click", (event) => collector.recordAction("click", event.timeStamp));

// Send this to your server from time to time, and before the page is closed.
function batch() {
  return JSON.stringify({
    events: collector.takeBatch(),
    sent_ms: performance.now(),
    lost: collector.droppedEvents,
  });
}
```

The recorder has four calls. `time` is in milliseconds, such as `event.timeStamp`:

| Call | What it records |
| --- | --- |
| `recordAction(name, time)` | An action from your list |
| `recordScroll(delta, time)` | How far the page was scrolled |
| `recordPointerDelta(dx, dy, time)` | How far the pointer moved |
| `recordPrivacyBoundary()` | That recording goes on after a pause, so that nothing is measured across it |

The first three take the input mode as a last argument, such as `"touch"`. Without it, they record `mouse_keyboard`. [Files of a study](data-contract.md#observationsparquet) lists all modes.

Your server then gets batches like this one:

```json title="batch.json"
{
  "events": [
    {
      "trial_id": "trial-01",
      "stream_id": "page-5f0c",
      "seq": 0,
      "event_kind": "click",
      "occurred_ms": 1200,
      "available_ms": 1200,
      "clock_domain": "device_monotonic",
      "unit": "count",
      "segment_id": 0,
      "input_mode": "mouse_keyboard",
      "quality_flags": [],
      "revision": 1
    }
  ],
  "sent_ms": 2000.4,
  "lost": 0
}
```

Convert the times of each batch when it arrives:

<!-- run -->
```python
import json

import halbrand as hb

with open("batch.json") as file:
    batch = json.load(file)

received = 5000  # milliseconds since the start of the run, on the clock of your server
events = hb.to_server_clock(
    batch["events"],
    device_offset_ms=received - round(batch["sent_ms"]),
    received_ms=received,
)
print(events[0]["occurred_ms"], events[0]["available_ms"], events[0]["clock_domain"])
```

<!-- printed -->
```text
4200 5000 mapped_cross_clock
```

These events can go into `observations.parquet`. [Build a study from your own records](data-contract.md#build-a-study-from-your-own-records) shows the rest.

`takeBatch()` hands over the events and forgets them, so keep a batch until your server has confirmed it. You can send it again: an event that arrives twice counts once.

## Times of the device

A web page counts time from when it was opened, and does not know when its events reach your server. So its times are marked `device_monotonic`, and a study refuses them until they are converted.

`to_server_clock` in Python and `toServerClock` of the engine in JavaScript do the same. [The README of the package](https://github.com/myselfadityaranjan/halbrand/blob/main/packages/halbrand-browser/README.md#on-the-server) shows how to load the engine. Both take two numbers in milliseconds:

- `received_ms` is when the batch arrived, counted from the start of the run.
- `device_offset_ms` is what to add to a time of the device to get the time of the server. The difference between `received_ms` and the page's own clock at the moment of sending is a good estimate. With this estimate, all times are a little too late: by the time that the batch needed to reach your server.

What happens to the events:

- `occurred_ms` becomes the time on the clock of the server, and `available_ms` becomes `received_ms`.
- An event that would lie after its own arrival is placed at its arrival.
- An event that would lie up to 1 second before the start of the run is placed at the start. An earlier one is an error, because it does not belong to the run.
- `device_ms` keeps the time of the device. The time between two events is taken from it. It therefore does not depend on your estimate, or on how the events were divided into batches.

## Lost events

The recorder keeps at most 100,000 events in memory. You can change that with `maxEvents`. Later events are lost and counted in `droppedEvents`.

Store that number as [`dropped_events`](data-contract.md#assignmentsparquet) of the run. The features alone do not show that the end of a recording is missing. A run with lost events is not used for training and never gets a name.

## The same numbers as in Python

`HalbrandBrowserEngine` calculates features with `replayAndExtract` and `extractFeatures`. If your actions have names of their own, name them for `counts_v1`, `order_v1` and `path_v1`: pass `{ extractOptions: { vocabulary: ["click"] } }` as the last argument. In a study, this is [`vocabulary`](settings.md) in `study.toml`.

The package runs the same Rust code as the Python package, compiled to WebAssembly. A test compares both on 3,000 random recordings in every view, and they agree to the last digit.

## Without a bundler

A browser does not know where `@halbrand/browser` is. Tell it with an import map in the page, above your first script. Here the server hands out the folder `node_modules`:

<!-- not run: it needs a web page -->
```html
<script type="importmap">
  {"imports": {"@halbrand/browser": "/node_modules/@halbrand/browser/dist/index.js"}}
</script>
```

## If the WebAssembly file is not found

`HalbrandBrowserEngine.load()` looks for `halbrand_wasm_bg.wasm` in the folder `pkg` of the package. Vite finds it there. So do browsers without a bundler, if your server hands out the folders `dist` and `pkg`. esbuild does not copy the file by itself, so give it `--loader:.wasm=file` and pass the address:

<!-- not run: it needs esbuild and a web page -->
```js
import wasm from "@halbrand/browser/halbrand_wasm_bg.wasm";
import { HalbrandBrowserEngine } from "@halbrand/browser";

const engine = await HalbrandBrowserEngine.load(new URL(wasm, import.meta.url));
```
