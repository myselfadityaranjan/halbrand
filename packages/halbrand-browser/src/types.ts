/** The records, settings and results of Halbrand, with the names they have in its JSON. */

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

export const INPUT_MODES = [
  "mouse_keyboard",
  "touch",
  "pen",
  "assisted",
  "programmatic",
  "unknown",
] as const;

export type InputMode = (typeof INPUT_MODES)[number];

/** What a recorder noted about an event. */
export type QualityFlag =
  | "privacy_boundary"
  | "privacy_interruption"
  | "collection_gap"
  | "segment_reset"
  | "automated_insert"
  | "composition_span";

export type SourceGranularity = "event_stream" | "summary_only";

export type AssessmentState =
  | "issued"
  | "abstain"
  | "insufficient"
  | "unsupported"
  | "degraded";

export type ViewName =
  | "counts_v1"
  | "counts_bit_v1"
  | "order_v1"
  | "path_v1"
  | "timing_v1"
  | "pointer_v1"
  | "scroll_v1"
  | "typing_v1"
  | "rhythm_v1"
  | "ngrams_v1"
  | "trajectory_v1";

export interface ObservationRecord {
  trial_id: string;
  stream_id: string;
  seq: number;
  event_kind: string;
  occurred_ms: number;
  available_ms: number;
  /** The device's own time, kept when the server converted `occurred_ms`. */
  device_ms?: number | null;
  clock_domain: ClockDomain;
  unit: PhysicalUnit;
  value?: number | null;
  dx?: number | null;
  dy?: number | null;
  segment_id: number;
  input_mode: InputMode;
  quality_flags: QualityFlag[];
  revision: number;
}

/** What `sendBatches()` hands over to be sent. */
export interface EventBatch {
  trial_id: string;
  stream_id: string;
  /** The page's clock when this was sent. The server needs it to convert the times. */
  sent_ms: number;
  /** How many events the page has recorded so far, with those that were lost. */
  recorded_events: number;
  events: ObservationRecord[];
}

/** The events of one trial, in any order. */
export interface TrialEvents {
  trial_id: string;
  observations: readonly ObservationRecord[];
}

/** Settings of the views. Anything left out keeps its default. */
export interface ExtractOptions {
  /** Action names that the counts, order and path views give a column. */
  vocabulary?: readonly string[];
  /** The action that `counts_bit_v1` looks for in second place. */
  bit_target_kind?: string;
  /** Fewest gaps between events that `timing_v1` and `typing_v1` need. */
  min_timing_pairs?: number;
  /** Fewest actions, not counting `point`, that `path_v1` needs. */
  min_path_actions?: number;
  /** Longest pause between two scrolls of one burst, for `scroll_v1`. */
  scroll_burst_pause_ms?: number;
  allowed_typing_modes?: readonly InputMode[];
  allowed_pointer_modes?: readonly InputMode[];
}

export interface ViewDescriptor {
  name: ViewName;
  revision: string;
  feature_names: string[];
  units: PhysicalUnit[];
  /** What each feature measures, in one sentence each. */
  feature_meanings: string[];
  requires_adjacency: boolean;
  supported_input_modes: InputMode[];
}

/** What one view measured in one trial, in the order of the table's `feature_names`. */
export interface FeatureRow {
  trial_id: string;
  values: number[];
  validity_mask: boolean[];
  coverage: number;
  state: AssessmentState;
  reason: string | null;
  exact_key: string | null;
  input_key: string | null;
  available_at_ms: number;
}

/** One view at one cutoff, with a row per trial. */
export interface FeatureTable {
  view_name: ViewName;
  view_revision: string;
  cutoff_ms: number;
  feature_names: string[];
  units: PhysicalUnit[];
  rows: FeatureRow[];
}

/** One view of one trial at one cutoff. */
export interface FeatureView extends FeatureRow {
  cutoff_ms: number;
  view_name: ViewName;
  view_revision: string;
  feature_names: string[];
  units: PhysicalUnit[];
}

/** A place in a stream where events are missing or recording was interrupted. */
export interface SequenceGap {
  stream_id: string;
  expected_seq: number;
  observed_seq: number;
  reason: string;
}

/** An event that was left out because it arrived in conflicting versions. */
export interface QuarantinedEvent {
  trial_id: string;
  stream_id: string;
  seq: number;
  revision: number;
  reason: string;
}

/** Events that follow each other without a gap. */
export interface ReplaySegment {
  stream_id: string;
  segment_index: number;
  events: ObservationRecord[];
}

export interface ReplayedStream {
  stream_id: string;
  segments: ReplaySegment[];
  gaps: SequenceGap[];
  total_visible_events: number;
}

/** A trial as it could be seen at the cutoff. */
export interface ReplaySummary {
  trial_id: string;
  cutoff_ms: number;
  source_granularity: SourceGranularity;
  streams: Record<string, ReplayedStream>;
  total_input_events: number;
  total_visible_events: number;
  late_excluded_events: number;
  duplicates_deduplicated: number;
  superseded_revisions: number;
  quarantined: QuarantinedEvent[];
  gaps: SequenceGap[];
  state: AssessmentState;
  degraded_reason: string | null;
  max_available_ms: number;
}

export interface ReplayExtractResult {
  trial_id: string;
  replay: ReplaySummary;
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

/** What `fetch()` answers, as far as `load()` needs it. */
export interface WebResponse {
  readonly ok?: boolean;
  readonly status?: number;
  arrayBuffer(): Promise<ArrayBuffer>;
}

/** A `WebAssembly.Module`, described so that nobody needs the types of a browser. */
export interface CompiledModule {
  readonly [Symbol.toStringTag]?: "WebAssembly.Module";
}

/** `halbrand_wasm_bg.wasm`, or where to get it: a `URL` fits too. */
export type WasmSource =
  | ArrayBuffer
  | ArrayBufferView
  | string
  | { readonly href: string }
  | WebResponse
  | CompiledModule;
