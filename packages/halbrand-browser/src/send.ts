import type { BrowserSessionCollector } from "./collector.js";
import { checkSettings, wholeFromOne } from "./numbers.js";
import type { EventBatch, ObservationRecord } from "./types.js";

/** The answer of `fetch()`, or whether the server has stored the batch. */
export type Answer = boolean | { readonly ok: boolean };

export interface SendSettings {
  /**
   * Sends one batch, and says whether the server has stored it. If not, or if it fails, the events
   * are sent again. With `fetch()`, set `keepalive: true`, so that the request outlives the page.
   */
  send: (batch: EventBatch) => Answer | PromiseLike<Answer>;
  /** How often to send what was recorded. 1000 by default. */
  everyMs?: number;
}

/**
 * Browsers allow 64 KiB for all requests that outlive a page. The rest is for what `send` adds and
 * for the few fields beside the events.
 */
const MOST_BYTES_ON_THE_WAY = 60_000;
/** While the user stays, half of it is kept free for the moment when they leave. */
const BYTES_WHILE_STAYING = MOST_BYTES_ON_THE_WAY / 2;
/** More events than fit into that. */
const MOST_EVENTS_TAKEN = 300;
const LONGEST_WAIT_MS = 60_000;

/**
 * Sends the events of a collector to your server: every second, and when the user leaves the page.
 *
 * Events that were not confirmed are kept and sent again, so a server can get an event twice. Halbrand
 * recognises the copies.
 *
 * Call the function that it returns at the end. It sends the rest, and gives you the events that the
 * server did not confirm.
 */
export function sendBatches(
  collector: BrowserSessionCollector,
  settings: SendSettings
): () => Promise<ObservationRecord[]> {
  checkSettings("sendBatches", settings, ["send", "everyMs"]);
  const { send } = settings;
  if (typeof send !== "function") throw new TypeError("send must be a function");
  const everyMs = wholeFromOne("everyMs", settings.everyMs ?? 1000);
  if (typeof document === "undefined") {
    throw new Error("sendBatches() works on a page; elsewhere, call takeBatch() and send that");
  }

  /** Taken from the collector, and neither confirmed nor on their way. */
  const waiting: ObservationRecord[] = [];
  const requests = new Set<Promise<void>>();
  let bytesOnTheWay = 0;
  let wait = everyMs;

  /** Sends as many events as the browser allows. It starts the request before it returns. */
  function sendNext(most = BYTES_WHILE_STAYING): void {
    const missing = MOST_EVENTS_TAKEN - waiting.length;
    if (missing > 0) waiting.push(...collector.takeBatch(missing));
    let bytes = 0;
    let count = 0;
    for (const event of waiting) {
      // All names in an event are ASCII, so a character is a byte.
      const size = JSON.stringify(event).length + 1;
      if (bytesOnTheWay + bytes + size > most) break;
      bytes += size;
      count += 1;
    }
    if (count === 0) return;
    const events = waiting.splice(0, count);
    bytesOnTheWay += bytes;
    const request = isStored(events).then((stored) => {
      requests.delete(request);
      bytesOnTheWay -= bytes;
      if (!stored) {
        waiting.unshift(...events);
        wait = Math.min(2 * wait, Math.max(everyMs, LONGEST_WAIT_MS));
        return;
      }
      wait = everyMs;
      // These did not fit. Anything newer can wait for its turn.
      if (waiting.length > 0) sendNext();
    });
    requests.add(request);
  }

  async function isStored(events: ObservationRecord[]): Promise<boolean> {
    try {
      const answer = await send({
        trial_id: collector.trialId,
        stream_id: collector.streamId,
        sent_ms: performance.now(),
        recorded_events: collector.recordedEvents,
        events,
      });
      const stored = typeof answer === "boolean" ? answer : answer?.ok;
      if (typeof stored !== "boolean") {
        throw new TypeError("send() must return the answer of fetch(), or true or false");
      }
      if (!stored) throw new Error("the server did not say that it has stored them");
      return true;
    } catch (error) {
      // Once is enough if a server stays away.
      if (wait === everyMs) console.warn("Halbrand could not send events, and tries again:", error);
      return false;
    }
  }

  let timer = setTimeout(function next() {
    sendNext();
    timer = setTimeout(next, wait);
  }, everyMs);
  const listeners = new AbortController();
  const { signal } = listeners;
  // On phones, a page that was hidden often ends without another event.
  const leaving = () => sendNext(MOST_BYTES_ON_THE_WAY);
  const hidden = () => document.visibilityState === "hidden" && leaving();
  document.addEventListener("visibilitychange", hidden, { signal });
  addEventListener("pagehide", leaving, { signal });

  async function allAnswered(): Promise<void> {
    while (requests.size > 0) await Promise.all(requests);
  }

  return async () => {
    clearTimeout(timer);
    await allAnswered();
    sendNext();
    await allAnswered();
    listeners.abort();
    return [...waiting.splice(0), ...collector.takeBatch()];
  };
}
