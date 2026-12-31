# Record what happens on a web page

The package `@halbrand/browser` records how a person or an agent uses a web page, without what the page says or what is typed. Its events fit into the tables of a [study](data-contract.md), and it can calculate [features](features.md) on the page.

> **Experimental.** The package is not on npm, so you have to build it yourself. [Its README](https://github.com/myselfadityaranjan/halbrand/blob/main/packages/halbrand-browser/README.md) says how, and lists [what it does not see](https://github.com/myselfadityaranjan/halbrand/blob/main/packages/halbrand-browser/README.md#limits). It was tried in Chrome only.

Tell people that you record them, and ask first. [Responsible use](responsible-use.md) says what else to think of.

## What is recorded

- **Clicks, key presses, pointer movement, and scrolling up and down.** You can add actions with names of your own.
- **When** each event happened.
- **How far** the pointer moved, and how far the page was scrolled. Positions are not recorded.
- **How it was made**: with a mouse or keyboard, by touch, with a pen or by a program. Browsers do not say this for key presses and scrolling, so there it is a guess.

It never records which key was pressed, text, the contents of forms or of the clipboard, screenshots, or addresses of pages. If you record an action of your own that is not in your list, you get an error. So a text from the page cannot slip in as the name of an action.

## Record a page and send it

This records a page, and sends the events to the address `/events` of your server:

<!-- not run: it needs a web page; the tests of the package run the example of its README -->
```js
import { BrowserSessionCollector, recordPage, sendBatches } from "@halbrand/browser";

const collector = new BrowserSessionCollector("trial-01", { actions: ["add_to_cart"] });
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

- **`recordPage(collector)`** records until you call the function that it returns. Call it before your own scripts add listeners to `window`, because these could hide events from it. To record only some events, name them: `{ events: ["click", "scroll"] }`. The names are `click`, `key_press`, `pointer_move` and `scroll`.
- **`sendBatches(collector, { send })`** calls `send` with a batch every second, and when the user hides or leaves the page. It keeps the events until your server answers that it has them. Otherwise it sends them again.
- **The last four settings of `fetch()`** must stay:
    - Without `keepalive`, the browser cancels the last request when the page closes.
    - Without `signal`, a server that never answers blocks everything after that request.
    - Without `referrerPolicy`, the browser tells your server the full address of the page with every request, and many servers write it into their logs. With it, it only names the site.
    - Without `redirect`, events are lost if your server redirects to another page, such as a login page, because the answer of that page counts as a yes. With it, every redirect is a failure, also one with status 307 or 308, which would have worked. So give `fetch()` the final address.
- **To stop**, call `stopRecording()` and then `await stopSending()`. The second sends the rest. If that fails, it tries again, and gives up when your server has confirmed nothing for 10 seconds. It returns the events that your server did not confirm. Call it again to go on trying. Between two calls, nothing is sent.

If the page is not enough, call the collector yourself, for example when somebody clicks on an element `button` of your page:

<!-- not run: it needs a web page; the tests of the package run the example of its README -->
```js
button.addEventListener("click", (event) => {
  collector.recordAction("add_to_cart", event.timeStamp);
});
```

`time` is in milliseconds on the page's own clock. Take `event.timeStamp`, as `recordPage()` does. Use `performance.now()` only for an action without an event, such as the end of a download. On a busy page it is later than the click, and the events would be in the wrong order. These are all the calls:

| Call | What it records |
| --- | --- |
| `recordAction(name, time)` | An action from your list |
| `recordClick(time)` | A click |
| `recordKeyPress(time)` | That a key was pressed, not which one |
| `recordPointerDelta(dx, dy, time)` | How far the pointer moved |
| `recordScroll(delta, time)` | How far the page was scrolled |
| `recordPrivacyBoundary()` | That recording goes on after a pause, so that nothing is measured across it |

All but the last one take the input mode as one more argument, such as `"touch"` or `"pen"`. Without it, they record `unknown`. [Files of a study](data-contract.md#observationsparquet) lists all modes.

Every page, frame and worker has a clock of its own. So give each its own collector, with the same name for the run.

## Receive it on the server

Your server gets batches like this one:

```json title="batch.json"
{
  "trial_id": "trial-01",
  "stream_id": "page-5f0c",
  "sent_ms": 2000.4,
  "recorded_events": 3,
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
      "input_mode": "pen",
      "quality_flags": [],
      "revision": 1
    }
  ]
}
```

Convert the times of each batch once, when it arrives:

<!-- run -->
```python
import json

import halbrand as hb

with open("batch.json") as file:
    batch = json.load(file)

received_ms = 5000  # on your server: (time.time() - start_of_the_run) * 1000
events = hb.to_server_clock(
    batch["events"],
    device_offset_ms=received_ms - batch["sent_ms"],
    received_ms=received_ms,
)
print(events[0]["occurred_ms"], events[0]["available_ms"], events[0]["clock_domain"])
```

<!-- printed -->
```text
4200 5000 mapped_cross_clock
```

These events can go into `observations.parquet`. [Build a study from your own records](data-contract.md#build-a-study-from-your-own-records) shows the rest.

- An event can arrive twice. That is no problem: a study counts it once.
- `to_server_clock` refuses a batch with an event that is older than the run. Tell the page all the same that you have it. Otherwise the page sends the same events again and again, and no newer ones.
- Anyone can send something to your address. Only you can check who sent it.

[The README of the package](https://github.com/myselfadityaranjan/halbrand/blob/main/packages/halbrand-browser/README.md#2-receive-it-on-the-server) has the same in JavaScript, with `toServerClock`.

## Times of the device

A web page counts time from when it was opened, and does not know when its events reach your server. So its times are marked `device_monotonic`, and a study refuses them until they are converted.

`to_server_clock` in Python and `toServerClock` of the engine in JavaScript do the same. Both take two numbers in milliseconds, and round them if they have a fraction. In Rust, `to_server_clock` does the same with whole numbers. It is in [the crate that replays events](how-it-is-built.md#the-crates). The two numbers are:

- `received_ms` is when the batch arrived, counted from the start of the run.
- `device_offset_ms` is what to add to a time of the device to get the time of the server. The difference between `received_ms` and `sent_ms` of the batch is a good estimate. `sent_ms` is the page's own clock at the moment of sending. With this estimate, all times are a little too late: by the time that the batch needed to reach your server.

What happens to the events:

- `occurred_ms` becomes the time on the clock of the server, and `available_ms` becomes `received_ms`.
- An event that would lie after its own arrival is placed at its arrival.
- An event that would lie up to 1 second before the start of the run is placed at the start. An earlier one is an error, because it does not belong to the run.
- `device_ms` keeps the time of the device. The time between two events is taken from it. It therefore does not depend on your estimate, or on how the events were divided into batches. It also shows that two events are copies.

## Lost events

An event is lost if the memory of the page is full, or if it could not be sent before the page was closed. The page keeps at most 100,000 events that were not sent. You can change that with `maxEvents`.

Each batch says in `recorded_events` how many events its page has recorded so far. So you can count what is missing. For each `stream_id`, keep the highest of these numbers. Add them up, and subtract the number of different events that you have:

<!-- run -->
```python
recorded = {batch["stream_id"]: batch["recorded_events"]}
stored = {(event["stream_id"], event["seq"]): event for event in events}
print(sum(recorded.values()) - len(stored), "events are missing")
```

<!-- printed -->
```text
2 events are missing
```

Store that number as [`dropped_events`](data-contract.md#assignmentsparquet) of the run. The features alone do not show that the end of a recording is missing. A run with lost events is not used for training and never gets a name.

If no batch arrives after an event was recorded, nothing shows that it was lost. If `stopSending()` returns events and you give up, tell your server the number `collector.recordedEvents` for `collector.streamId` in another way, for example with your own message that the run has ended. Do not add the number of returned events to the missing ones, because they can be among them already.

If your server is written in Rust, it can use `BoundedIngestionQueue`. This holds the events that wait to be stored, and counts for each run what it had to refuse. [How Halbrand is built](how-it-is-built.md#the-crates) says in which crate it is.

## The same numbers as in Python

`HalbrandBrowserEngine` calculates features with `replayAndExtract` and `extractFeatures`. Name the actions that `counts_v1`, `order_v1` and `path_v1` should count: pass `{ extractOptions: { vocabulary: ["click", "key_press"] } }` as the last argument. In a study, this is [`vocabulary`](settings.md#extract-what-the-views-count) in `study.toml`.

The package runs the same Rust code as the Python package, compiled to WebAssembly. A test compares both on 3,000 random recordings in every view, and they agree to the last digit.

## Without a bundler

A browser does not know where `@halbrand/browser` is. Tell it with an import map in the page, above your first script. Here the server hands out the folder `node_modules`:

<!-- not run: it needs a web page; the tests of the package use the same map -->
```html
<script type="importmap">
  {"imports": {"@halbrand/browser": "/node_modules/@halbrand/browser/dist/index.js"}}
</script>
```

Your server must hand out two folders of the package, side by side: `dist` with the JavaScript, and `pkg` with the WebAssembly file `halbrand_wasm_bg.wasm`. The file is not next to the JavaScript, and `HalbrandBrowserEngine.load()` looks for it in `pkg`.

If the file is not found, for example with esbuild or in the development server of Vite, [the README of the package](https://github.com/myselfadityaranjan/halbrand/blob/main/packages/halbrand-browser/README.md#if-load-fails) says what to do.
