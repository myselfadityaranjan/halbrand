import type * as Bindings from "../pkg/halbrand_wasm.js";
import { finite, time, toJson } from "./numbers.js";
import type {
  BundleCompatibilitySpec,
  ExtractOptions,
  FeatureTable,
  ObservationRecord,
  ReplayExtractResult,
  SourceGranularity,
  TrialEvents,
  ViewDescriptor,
  ViewName,
} from "./types.js";

/** The bytes of the WebAssembly file, or its address. */
export type WasmSource = ArrayBuffer | ArrayBufferView | string | { readonly href: string };

export interface ExtractionSettings {
  extractOptions?: ExtractOptions;
  sourceGranularity?: SourceGranularity;
}

/** Halbrand's replay and feature extraction, in WebAssembly. */
export class HalbrandBrowserEngine {
  private constructor(private readonly wasm: typeof Bindings) {}

  /**
   * Loads the WebAssembly file that comes with this package.
   *
   * Browsers find it next to the package's JavaScript, and so does Vite. Other bundlers may not copy
   * it, and Node.js cannot fetch it: then pass its bytes or its address.
   */
  static async load(source?: WasmSource): Promise<HalbrandBrowserEngine> {
    const wasm = await import("../pkg/halbrand_wasm.js");
    await wasm.default({ module_or_path: source as BufferSource | URL | string });
    return new HalbrandBrowserEngine(wasm);
  }

  version(): string {
    return this.wasm.wasm_version();
  }

  /** Names, units and meanings of a view's columns, in the order of its values. */
  descriptorForView(viewName: ViewName, options?: ExtractOptions): ViewDescriptor {
    const settings = options && toJson(options);
    return JSON.parse(this.wasm.descriptor_for_view_json(viewName, settings)) as ViewDescriptor;
  }

  verifyBundleCompatibility(
    expected: BundleCompatibilitySpec,
    actual: BundleCompatibilitySpec
  ): boolean {
    return this.wasm.verify_bundle_compatibility_json(toJson(expected), toJson(actual));
  }

  /** Extracts every view at every cutoff, one table for each pair, view by view. */
  extractFeatures(
    trials: readonly TrialEvents[],
    viewNames: readonly ViewName[],
    cutoffsMs: readonly number[],
    settings: ExtractionSettings = {}
  ): FeatureTable[] {
    const request = extractRequest(viewNames, cutoffsMs, settings);
    return JSON.parse(this.wasm.extract_features_json(toJson(trials), request)) as FeatureTable[];
  }

  /** Extracts one view of one trial, and returns it with the replay and all events in it. */
  replayAndExtract(
    trialId: string,
    observations: readonly ObservationRecord[],
    cutoffMs: number,
    viewName: ViewName,
    settings: ExtractionSettings = {}
  ): ReplayExtractResult {
    const trials: TrialEvents[] = [{ trial_id: trialId, observations }];
    const request = extractRequest([viewName], [cutoffMs], settings);
    const [result] = JSON.parse(this.wasm.replay_and_extract_json(toJson(trials), request)) as [
      ReplayExtractResult,
    ];
    return result;
  }

  /**
   * Converts one received batch of device events to the server's clock. Call it on the server.
   *
   * `receivedMs` is when the batch arrived, and `deviceOffsetMs` is what to add to a device time to
   * get the server's. Count both from the start of the trial. The offset is only an estimate, so an
   * event that would then lie after its own arrival is placed at its arrival, and one that would lie
   * up to a second before the start of the trial at the start.
   */
  toServerClock(
    records: readonly ObservationRecord[],
    clock: { deviceOffsetMs: number; receivedMs: number }
  ): ObservationRecord[] {
    const request = {
      device_offset_ms: Math.round(finite("deviceOffsetMs", clock.deviceOffsetMs)),
      received_ms: Math.round(time("receivedMs", clock.receivedMs)),
    };
    return JSON.parse(
      this.wasm.to_server_clock_json(toJson(records), toJson(request))
    ) as ObservationRecord[];
  }
}

function extractRequest(
  views: readonly ViewName[],
  cutoffsMs: readonly number[],
  settings: ExtractionSettings
): string {
  return toJson({
    views,
    // Events arrive at whole milliseconds, so rounding down changes nothing that is visible.
    cutoffs_ms: cutoffsMs.map((cutoff) => Math.floor(time("cutoffMs", cutoff))),
    options: settings.extractOptions,
    source_granularity: settings.sourceGranularity,
  });
}
