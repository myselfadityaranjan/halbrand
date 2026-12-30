import { movement, time } from "./numbers.js";
import { INPUT_MODES, type InputMode, type ObservationRecord } from "./types.js";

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
 * Times are the device's own, for example from `performance.now()`. A device cannot know when its
 * events reach a server, so they are marked `device_monotonic`, which a Halbrand study refuses until
 * the server has converted them.
 */
export class BrowserSessionCollector {
  private readonly trialId: string;
  private readonly streamId: string;
  private readonly actions: ReadonlySet<string>;
  private readonly maxEvents: number;
  private events: ObservationRecord[] = [];
  private seq = 0;
  private segmentId = 0;
  private resumed = false;
  private dropped = 0;

  constructor(trialId: string, options: CollectorOptions = {}) {
    const { maxEvents = 100_000 } = options;
    if (!Number.isInteger(maxEvents) || maxEvents < 1) {
      throw new RangeError(`maxEvents must be a whole number from 1 (got ${maxEvents})`);
    }
    this.maxEvents = maxEvents;
    this.trialId = identifier("trialId", trialId, 64, "-_./");
    this.streamId = identifier("streamId", options.streamId ?? randomStreamId(), 64);
    const actions = options.actions ?? DEFAULT_ACTIONS;
    this.actions = new Set(actions.map((name) => identifier("an action name", name, 48)));
  }

  /** How many events were lost because memory was full. Store it as the trial's `dropped_events`. */
  get droppedEvents(): number {
    return this.dropped;
  }

  recordAction(name: string, occurredMs: number, inputMode: InputMode = "mouse_keyboard"): void {
    if (!this.actions.has(name)) {
      throw new Error("this action name is not in the list given to BrowserSessionCollector");
    }
    this.push(name, occurredMs, inputMode, { unit: "count" });
  }

  recordPointerDelta(
    dx: number,
    dy: number,
    occurredMs: number,
    inputMode: InputMode = "mouse_keyboard"
  ): void {
    const moved = { dx: movement("dx", dx), dy: movement("dy", dy) };
    this.push("pointer_move", occurredMs, inputMode, { unit: "pixels", ...moved });
  }

  /** `delta` is positive in one direction and negative in the other. */
  recordScroll(delta: number, occurredMs: number, inputMode: InputMode = "mouse_keyboard"): void {
    const value = movement("delta", delta);
    this.push("scroll", occurredMs, inputMode, { unit: "scroll_delta", value });
  }

  /** Call this after a pause in recording, so that nothing is measured across the gap. */
  recordPrivacyBoundary(): void {
    this.segmentId += 1;
    // Before the first event, nobody could tell from the segment that something is missing.
    this.resumed = true;
  }

  /** Copies of the events in memory, for extracting features on the page. */
  snapshot(): ObservationRecord[] {
    return this.events.map((e) => ({ ...e, quality_flags: [...e.quality_flags] }));
  }

  /**
   * Hands over the events in memory and forgets them, so that each event is in one batch.
   *
   * Keep a batch until the server has confirmed it. Sending it again is safe: the server recognises
   * an event it already has.
   */
  takeBatch(): ObservationRecord[] {
    const batch = this.events;
    this.events = [];
    return batch;
  }

  private push(
    kind: string,
    occurredMs: number,
    inputMode: InputMode,
    measured: Pick<ObservationRecord, "unit" | "value" | "dx" | "dy">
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
      quality_flags: this.resumed ? ["privacy_boundary"] : [],
      revision: 1,
    });
    this.resumed = false;
  }
}

/** The names that Halbrand accepts. Checked here, because on the server it would be too late. */
function identifier(what: string, value: string, maxLength: number, signs = "-_."): string {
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
