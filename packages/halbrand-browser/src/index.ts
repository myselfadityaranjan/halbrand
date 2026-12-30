/**
 * @halbrand/browser — records what happens in a browser without its content, and extracts features
 * with the same Rust code as the Python package, compiled to WebAssembly.
 *
 * Records only listed action names, relative pointer and scroll movement, and times. Never typed
 * text, keys, form contents, clipboard data, screenshots or URLs (Blueprint p. 33).
 */

export type ClockDomain =
  | "service_availability"
  | "device_monotonic"
  | "mapped_cross_clock"
  | "step_order";

export type PhysicalUnit =
  | "count"
  | "milliseconds"
  | "ratio"
  | "dimensionless"
  | "boolean_flag"
  | "pixels"
  | "scroll_delta";

export type InputMode =
  | "mouse_keyboard"
  | "touch"
  | "assisted"
  | "programmatic"
  | "unknown";

export type SourceGranularity = "event_stream" | "summary_only";

export interface ObservationRecord {
  trial_id: string;
  stream_id: string;
  seq: number;
  event_kind: string;
  occurred_ms: number;
  available_ms: number;
  clock_domain: ClockDomain;
  unit: PhysicalUnit;
  value?: number | null;
  dx?: number | null;
  dy?: number | null;
  segment_id: number;
  input_mode: InputMode;
  quality_flags: string[];
  revision: number;
}

export interface FeatureView {
  trial_id: string;
  cutoff_ms: number;
  view_name: string;
  view_revision: string;
  feature_names: string[];
  units: PhysicalUnit[];
  values: number[];
  validity_mask: boolean[];
  coverage: number;
  state: "issued" | "abstain" | "insufficient" | "unsupported" | "degraded";
  reason?: string | null;
  exact_key?: string | null;
  input_key?: string | null;
  available_at_ms: number;
}

export interface ReplayExtractResult {
  trial_id: string;
  replay: Record<string, unknown>;
  view: FeatureView;
}

export interface BundleCompatibilitySpec {
  model_id: string;
  view_name: string;
  view_revision: string;
  cutoff_ms: number;
  candidate_set_version: string;
  feature_names: string[];
  units: PhysicalUnit[];
  supported_profiles: string[];
}

export interface HalbrandWasmBindings {
  wasm_version(): string;
  descriptor_for_view_json(viewName: string, optionsJson?: string): string;
  verify_bundle_compatibility_json(expectedJson: string, actualJson: string): boolean;
  replay_and_extract_json(
    trialId: string,
    observationsJson: string,
    cutoffMs: number,
    viewName: string,
    optionsJson: string | undefined,
    sourceGranularity: SourceGranularity
  ): string;
}

/**
 * Wraps the compiled `halbrand-wasm` Rust module with typed TypeScript helpers.
 */
export class HalbrandBrowserEngine {
  private readonly wasm: HalbrandWasmBindings;

  constructor(wasm: HalbrandWasmBindings) {
    this.wasm = wasm;
  }

  /**
   * Loads the WebAssembly file that comes with this package. Browsers and bundlers find it on their
   * own. Elsewhere, such as in Node.js, pass its bytes or its URL.
   */
  static async load(source?: BufferSource | URL | string): Promise<HalbrandBrowserEngine> {
    const wasm = await import("../pkg/halbrand_wasm.js");
    await wasm.default(source === undefined ? undefined : { module_or_path: source });
    return new HalbrandBrowserEngine(wasm);
  }

  version(): string {
    return this.wasm.wasm_version();
  }

  descriptorForView(
    viewName: string,
    options?: Record<string, unknown>
  ): Record<string, unknown> {
    const raw = this.wasm.descriptor_for_view_json(
      viewName,
      options ? JSON.stringify(options) : undefined
    );
    return JSON.parse(raw) as Record<string, unknown>;
  }

  verifyBundleCompatibility(
    expected: BundleCompatibilitySpec,
    actual: BundleCompatibilitySpec
  ): boolean {
    return this.wasm.verify_bundle_compatibility_json(
      JSON.stringify(expected),
      JSON.stringify(actual)
    );
  }

  replayAndExtract(
    trialId: string,
    observations: ObservationRecord[],
    cutoffMs: number,
    viewName: string,
    options?: {
      extractOptions?: Record<string, unknown>;
      sourceGranularity?: SourceGranularity;
    }
  ): ReplayExtractResult {
    const raw = this.wasm.replay_and_extract_json(
      trialId,
      JSON.stringify(observations),
      cutoffMs,
      viewName,
      options?.extractOptions ? JSON.stringify(options.extractOptions) : undefined,
      options?.sourceGranularity ?? "event_stream"
    );
    return JSON.parse(raw) as ReplayExtractResult;
  }
}

/** The action names in Halbrand's default vocabulary. */
export const DEFAULT_ACTIONS: readonly string[] = ["read", "open", "point", "scroll", "wait"];

/**
 * Records events without their content (Blueprint p. 33).
 *
 * Times are the device's own, for example from `performance.now()`. A device cannot know when its
 * events reach a server, so they are marked `device_monotonic`, which a Halbrand study refuses until
 * the server has converted them with `toServerClock`.
 */
export class BrowserSessionCollector {
  private readonly trialId: string;
  private readonly streamId: string;
  private readonly actions: ReadonlySet<string>;
  private seq = 0;
  private segmentId = 0;
  private readonly events: ObservationRecord[] = [];

  /** `actions` lists every name that `recordAction` accepts, so that no page content slips in. */
  constructor(
    trialId: string,
    options: { streamId?: string; actions?: readonly string[] } = {}
  ) {
    this.trialId = trialId;
    this.streamId = options.streamId ?? "browser-main";
    this.actions = new Set(options.actions ?? DEFAULT_ACTIONS);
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
    this.push("pointer_move", occurredMs, inputMode, { unit: "pixels", dx, dy });
  }

  /** `delta` is positive in one direction and negative in the other. */
  recordScroll(delta: number, occurredMs: number, inputMode: InputMode = "mouse_keyboard"): void {
    this.push("scroll", occurredMs, inputMode, { unit: "scroll_delta", value: delta });
  }

  /** Call this after a pause in recording, so that nothing is measured across the gap. */
  recordPrivacyBoundary(): void {
    this.segmentId += 1;
  }

  snapshot(): ObservationRecord[] {
    return this.events.map((e) => ({ ...e, quality_flags: [...e.quality_flags] }));
  }

  private push(
    kind: string,
    occurredMs: number,
    inputMode: InputMode,
    measured: Pick<ObservationRecord, "unit" | "value" | "dx" | "dy">
  ): void {
    const at = Math.round(occurredMs);
    this.events.push({
      trial_id: this.trialId,
      stream_id: this.streamId,
      seq: this.seq++,
      event_kind: kind,
      occurred_ms: at,
      available_ms: at,
      clock_domain: "device_monotonic",
      ...measured,
      segment_id: this.segmentId,
      input_mode: inputMode,
      quality_flags: [],
      revision: 1,
    });
  }
}

/**
 * Converts one received batch of device events to the server's clock. Call it on the server.
 *
 * `receivedMs` is when the batch arrived, and `deviceOffsetMs` is what to add to a device time to
 * get the server's. Count both from the start of the trial. An event that would then lie after its
 * own arrival, because the offset is only an estimate, is placed at its arrival.
 */
export function toServerClock(
  records: readonly ObservationRecord[],
  clock: { deviceOffsetMs: number; receivedMs: number }
): ObservationRecord[] {
  const received = Math.round(clock.receivedMs);
  return records.map((record) => {
    if (record.clock_domain !== "device_monotonic") {
      throw new Error(`expected device_monotonic times, but found ${record.clock_domain}`);
    }
    return {
      ...record,
      quality_flags: [...record.quality_flags],
      occurred_ms: Math.min(Math.round(record.occurred_ms + clock.deviceOffsetMs), received),
      available_ms: received,
      clock_domain: "mapped_cross_clock",
    };
  });
}
