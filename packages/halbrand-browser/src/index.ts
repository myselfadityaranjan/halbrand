/**
 * @halbrand/browser — Content-free browser telemetry collector and WebAssembly
 * feature extractor compiling the identical Rust `anor` + `ithil` + `gil` core.
 *
 * Strictly allowlists relative pointer deltas, scroll deltas, action tokens, and
 * inter-key timings. Never captures typed text, key identities, form contents,
 * clipboard data, screenshots, or full URLs (Blueprint p. 33).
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

/**
 * Content-free in-browser event recorder (Blueprint p. 33 allowlist).
 * Records only relative deltas, approved action tokens, and privacy boundaries.
 */
export class BrowserSessionCollector {
  private readonly trialId: string;
  private readonly streamId: string;
  private seq = 0;
  private segmentId = 0;
  private readonly events: ObservationRecord[] = [];

  constructor(trialId: string, streamId = "browser-main") {
    this.trialId = trialId;
    this.streamId = streamId;
  }

  recordAction(
    kind: "read" | "open" | "point" | "scroll" | "wait",
    occurredMs: number,
    availableMs: number = occurredMs,
    inputMode: InputMode = "mouse_keyboard"
  ): void {
    this.events.push({
      trial_id: this.trialId,
      stream_id: this.streamId,
      seq: this.seq++,
      event_kind: kind,
      occurred_ms: Math.round(occurredMs),
      available_ms: Math.round(availableMs),
      clock_domain: "service_availability",
      unit: "count",
      segment_id: this.segmentId,
      input_mode: inputMode,
      quality_flags: [],
      revision: 1,
    });
  }

  recordPointerDelta(
    dx: number,
    dy: number,
    occurredMs: number,
    availableMs: number = occurredMs,
    inputMode: InputMode = "mouse_keyboard"
  ): void {
    this.events.push({
      trial_id: this.trialId,
      stream_id: this.streamId,
      seq: this.seq++,
      event_kind: "pointer_move",
      occurred_ms: Math.round(occurredMs),
      available_ms: Math.round(availableMs),
      clock_domain: "service_availability",
      unit: "pixels",
      dx,
      dy,
      segment_id: this.segmentId,
      input_mode: inputMode,
      quality_flags: [],
      revision: 1,
    });
  }

  recordPrivacyBoundary(): void {
    this.segmentId += 1;
  }

  snapshot(): ObservationRecord[] {
    return this.events.map((e) => ({ ...e, quality_flags: [...e.quality_flags] }));
  }
}
