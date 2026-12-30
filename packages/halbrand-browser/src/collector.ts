import { checkSettings, movement, time, wholeFromOne } from "./numbers.js";
import { INPUT_MODES, type InputMode, type ObservationRecord, type QualityFlag } from "./types.js";

/** The action names in Halbrand's default vocabulary. */
export const DEFAULT_ACTIONS: readonly string[] = ["read", "open", "point", "scroll", "wait"];

export interface CollectorOptions {
  /** Every name that `recordAction` accepts, so that no page content slips in. */
  actions?: readonly string[];
  /** Most events to keep in memory. Later ones are lost and counted. 100,000 by default. */
  maxEvents?: number;
  /** Names this page load. By default it is random, so that two page loads never mix. */
  streamId?: string;
}

/**
 * Records events without their content.
 *
 * Times are those of the page's own clock: `event.timeStamp` or `performance.now()`. A page cannot
 * know when its events reach a server, so they are marked `device_monotonic`, which a Halbrand
 * study refuses until the server has converted them.
 *
 * Every page, frame and worker has a clock of its own, so give each its own collector.
 */
export class BrowserSessionCollector {
  readonly trialId: string;
  readonly streamId: string;
  private readonly actions: ReadonlySet<string>;
  private readonly maxEvents: number;
  private events: ObservationRecord[] = [];
  private seq = 0;
  private segmentId = 0;
  private resumed = false;
  private dropped = 0;
  private handedOver = false;

  constructor(trialId: string, options: CollectorOptions = {}) {
    checkSettings("BrowserSessionCollector", options, ["actions", "maxEvents", "streamId"]);
    this.maxEvents = wholeFromOne("maxEvents", options.maxEvents ?? 100_000);
    this.trialId = identifier("trialId", trialId, 64, "-_./");
    this.streamId = identifier("streamId", options.streamId ?? randomStreamId(), 64);
    const actions = options.actions ?? DEFAULT_ACTIONS;
    if (!Array.isArray(actions)) throw new TypeError("actions must be a list of names");
    this.actions = new Set(actions.map((name) => identifier("an action name", name, 48)));
  }

  /**
   * How many events were recorded so far, with those that were lost. A server that has fewer events
   * of this page knows how many it is missing.
   */
  get recordedEvents(): number {
    return this.seq;
  }

  /** How many events were lost because memory was full. */
  get droppedEvents(): number {
    return this.dropped;
  }

  /** Records one of your own actions. Its name must be in the list of `actions`. */
  recordAction(name: string, occurredMs: number, inputMode: InputMode = "unknown"): void {
    if (!this.actions.has(name)) {
      throw new Error("this action name is not in the list given to BrowserSessionCollector");
    }
    this.push(name, occurredMs, inputMode, { unit: "count" });
  }

  recordClick(occurredMs: number, inputMode: InputMode = "unknown"): void {
    this.push("click", occurredMs, inputMode, { unit: "count" });
  }

  /**
   * Records that some key was pressed, never which one. `composing` says that it went to an input
   * method, as for Chinese or Japanese, so that its time says nothing about typing.
   */
  recordKeyPress(occurredMs: number, inputMode: InputMode = "unknown", composing = false): void {
    const flags: QualityFlag[] = composing ? ["composition_span"] : [];
    this.push("key_press", occurredMs, inputMode, { unit: "count" }, flags);
  }

  /** `dx` and `dy` say how far the pointer moved, not where it is. */
  recordPointerDelta(
    dx: number,
    dy: number,
    occurredMs: number,
    inputMode: InputMode = "unknown"
  ): void {
    const moved = { dx: movement("dx", dx), dy: movement("dy", dy) };
    this.push("pointer_move", occurredMs, inputMode, { unit: "pixels", ...moved });
  }

  /** `delta` is positive in one direction and negative in the other. */
  recordScroll(delta: number, occurredMs: number, inputMode: InputMode = "unknown"): void {
    const value = movement("delta", delta);
    this.push("scroll", occurredMs, inputMode, { unit: "scroll_delta", value });
  }

  /** Call this after a pause in recording, so that nothing is measured across the gap. */
  recordPrivacyBoundary(): void {
    this.segmentId += 1;
    // Before the first event, nobody could tell from the segment that something is missing.
    this.resumed = true;
  }

  /** Copies of all events, for extracting features on a page that does not send them. */
  snapshot(): ObservationRecord[] {
    if (this.handedOver) {
      throw new Error(
        "takeBatch() has already handed over some events, and features of the rest would be " +
          "wrong; keep what takeBatch() returns, and extract features from all of it"
      );
    }
    return this.events.map((e) => ({ ...e, quality_flags: [...e.quality_flags] }));
  }

  /**
   * Hands over events and forgets them, the oldest first, so that each is in one batch.
   *
   * Keep a batch until the server has confirmed it. Sending it again is safe: the server recognises
   * an event it already has. `sendBatches()` does all of this.
   */
  takeBatch(maxEvents?: number): ObservationRecord[] {
    const most = maxEvents === undefined ? Infinity : wholeFromOne("maxEvents", maxEvents);
    const batch = this.events.splice(0, most);
    this.handedOver ||= batch.length > 0;
    return batch;
  }

  private push(
    kind: string,
    occurredMs: number,
    inputMode: InputMode,
    measured: Pick<ObservationRecord, "unit" | "value" | "dx" | "dy">,
    flags: QualityFlag[] = []
  ): void {
    const at = Math.round(time("occurredMs", occurredMs));
    if (!INPUT_MODES.includes(inputMode)) {
      throw new Error(`inputMode must be one of ${INPUT_MODES.join(", ")}`);
    }
    // A lost event keeps its number, so that nothing is measured across the place where it was.
    const seq = this.seq++;
    if (this.events.length >= this.maxEvents) {
      this.dropped += 1;
      return;
    }
    this.events.push({
      trial_id: this.trialId,
      stream_id: this.streamId,
      seq,
      event_kind: kind,
      occurred_ms: at,
      available_ms: at,
      clock_domain: "device_monotonic",
      ...measured,
      segment_id: this.segmentId,
      input_mode: inputMode,
      quality_flags: this.resumed ? ["privacy_boundary", ...flags] : flags,
      revision: 1,
    });
    this.resumed = false;
  }
}

/** Without this, a wrong argument would only show when the first event comes. */
export function checkCollector(of: string, given: unknown): void {
  if (given instanceof BrowserSessionCollector) return;
  throw new TypeError(
    `the first argument of ${of} must be a collector: new BrowserSessionCollector("trial-01")`
  );
}

/** The names that Halbrand accepts. Checked here, because on the server it would be too late. */
function identifier(what: string, value: unknown, maxLength: number, signs = "-_."): string {
  const fits = typeof value === "string" && value.length >= 1 && value.length <= maxLength;
  if (!fits || ![...value].every((c) => /[A-Za-z0-9]/.test(c) || signs.includes(c))) {
    throw new Error(
      `${what} must be 1 to ${maxLength} letters, digits or any of ${[...signs].join(" ")} in plain ASCII`
    );
  }
  return value;
}

function randomStreamId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(8));
  return `page-${Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("")}`;
}
