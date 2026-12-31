import { checkCollector, type BrowserSessionCollector } from "./collector.js";
import { checkSettings, wholeFromOne } from "./numbers.js";
import type { EventBatch, ObservationRecord } from "./types.js";

/** The answer of `fetch()`, or whether the server has stored the batch. */
export type Answer = boolean | { readonly ok: boolean };

export interface SendSettings {
  /**
   * Sends one batch, and says whether the server is done with it. If not, or if it fails, the events
   * are sent again. The README shows this with `fetch()`, and why each of the settings is needed.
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
/** Less than this is not worth another request. */
const LEAST_BYTES_LEFT = 2000;
/** More events than fit into all of it. */
const MOST_EVENTS_TAKEN = 300;
const LONGEST_WAIT_MS = 10_000;
/** At the end, it gives up when nothing was confirmed for this long. */
const PATIENCE_MS = 10_000;
/** Until then, it tries again after a pause, which doubles each time, and once more at the end. */
const FIRST_PAUSE_MS = 1000;
/** A timer does not wait at all if it is given more. */
const LONGEST_TIMER_MS = 2 ** 31 - 1;

/**
 * Sends the events of a collector to your server: every second, and when the user leaves the page.
 *
 * Events that were not confirmed are kept and sent again, so a server can get an event twice. Halbrand
 * recognises the copies.
 *
 * Call the function that it returns at the end. It sends the rest. If that fails, it tries again, and
 * gives up when the server has confirmed nothing for 10 seconds. It gives you the events that the
 * server did not confirm. Call it again to go on trying.
 */
export function sendBatches(
  collector: BrowserSessionCollector,
  settings: SendSettings
): () => Promise<ObservationRecord[]> {
  checkCollector("sendBatches", collector);
  checkSettings("sendBatches", settings, ["send", "everyMs"]);
  const { send } = settings;
  if (typeof send !== "function") throw new TypeError("send must be a function");
  const everyMs = wholeFromOne("everyMs", settings.everyMs ?? 1000, LONGEST_TIMER_MS);
  if (typeof document === "undefined") {
    throw new Error("sendBatches() works on a page; elsewhere, call takeBatch() and send that");
  }

  /** Taken from the collector, and neither confirmed nor on their way. */
  const waiting: ObservationRecord[] = [];
  const requests = new Set<Promise<void>>();
  let bytesOnTheWay = 0;
  let failed = false;
  /** The timer leaves out more and more turns while the server stays away. */
  const mostTurns = Math.max(1, Math.floor(LONGEST_WAIT_MS / everyMs));
  let turns = 1;
  let turnsLeft = 1;
  /** Only the end needs these. */
  let giveUpAt = 0;
  let pause = FIRST_PAUSE_MS;

  function renewPatience(): void {
    giveUpAt = performance.now() + PATIENCE_MS;
    pause = FIRST_PAUSE_MS;
  }

  /**
   * Sends one batch, if no more than this many bytes are then on their way. It starts the request
   * before it returns, and says whether there was something to send.
   */
  function sendNext(most = BYTES_WHILE_STAYING): boolean {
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
    if (count === 0) return false;
    const events = waiting.splice(0, count);
    bytesOnTheWay += bytes;
    const request = isStored(events).then((stored) => {
      requests.delete(request);
      bytesOnTheWay -= bytes;
      if (!stored) {
        waiting.push(...events);
        waiting.sort((a, b) => a.seq - b.seq);
      } else if (waiting.length > 0) {
        // These did not fit. Anything newer can wait for its turn.
        sendNext();
      }
    });
    requests.add(request);
    return true;
  }

  /**
   * Fills the room that a closing page has. Other requests of the page may have taken a part of it,
   * and a request that does not fit is refused as a whole. So each takes half of what is left.
   */
  function sendWhileLeaving(): void {
    const left = () => MOST_BYTES_ON_THE_WAY - bytesOnTheWay;
    while (left() > LEAST_BYTES_LEFT && sendNext(bytesOnTheWay + left() / 2));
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
      failed = false;
      turnsLeft = 1;
      renewPatience();
      return true;
    } catch (error) {
      // Once is enough if a server stays away.
      if (!failed) console.warn("Halbrand could not send events, and tries again:", error);
      failed = true;
      return false;
    }
  }

  const timer = setInterval(() => {
    turnsLeft -= 1;
    if (turnsLeft > 0) return;
    turns = failed ? Math.min(2 * turns, mostTurns) : 1;
    turnsLeft = turns;
    sendNext();
  }, everyMs);

  /** Sends also when the page is hidden or left, or online again, until this is aborted. */
  function listen(): AbortController {
    const listeners = new AbortController();
    const { signal } = listeners;
    // On phones, a page that was hidden often ends without another event.
    const hidden = () => document.visibilityState === "hidden" && sendWhileLeaving();
    document.addEventListener("visibilitychange", hidden, { signal });
    addEventListener("pagehide", sendWhileLeaving, { signal });
    addEventListener("online", () => sendNext(), { signal });
    return listeners;
  }
  const untilTheEnd = listen();

  async function allAnswered(): Promise<void> {
    while (requests.size > 0) await Promise.all(requests);
  }

  return async () => {
    clearInterval(timer);
    untilTheEnd.abort();
    const listeners = listen();
    renewPatience();
    // The rest does not wait for a request that may never be answered.
    sendNext(Math.min(bytesOnTheWay + BYTES_WHILE_STAYING, MOST_BYTES_ON_THE_WAY));
    await allAnswered();
    while (waiting.length > 0 && performance.now() < giveUpAt) {
      const wait = Math.min(pause, giveUpAt - performance.now());
      await new Promise((resolve) => setTimeout(resolve, wait));
      pause *= 2;
      sendNext();
      await allAnswered();
    }
    listeners.abort();
    for (const event of collector.takeBatch()) waiting.push(event);
    return [...waiting];
  };
}
