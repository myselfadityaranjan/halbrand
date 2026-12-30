import type * as Bindings from "../pkg/halbrand_wasm.js";
import { finite, time } from "./numbers.js";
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
    const module_or_path = source as BufferSource | URL | string | undefined;
    await wasm.default(module_or_path === undefined ? undefined : { module_or_path });
    return new HalbrandBrowserEngine(wasm);
  }

  version(): string {
    return this.wasm.wasm_version();
  }

  /** Names, units and meanings of a view's columns, in the order of its values. */
  descriptorForView(viewName: ViewName, options?: ExtractOptions): ViewDescriptor {
    const settings = options && JSON.stringify(options);
    return JSON.parse(this.wasm.descriptor_for_view_json(viewName, settings)) as ViewDescriptor;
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

  /** Extracts every view at every cutoff, one table for each pair, view by view. */
  extractFeatures(
    trials: readonly TrialEvents[],
    viewNames: readonly ViewName[],
    cutoffsMs: readonly number[],
    settings: ExtractionSettings = {}
  ): FeatureTable[] {
    const request = extractRequest(viewNames, cutoffsMs, settings);
    return JSON.parse(
      this.wasm.extract_features_json(JSON.stringify(trials), request)
    ) as FeatureTable[];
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
    const [result] = JSON.parse(
      this.wasm.replay_and_extract_json(JSON.stringify(trials), request)
    ) as [ReplayExtractResult];
    return result;
  }

  /**
   * Converts one received batch of device events to the server's clock. Call it on the server.
   *
   * `receivedMs` is when the batch arrived, and `deviceOffsetMs` is what to add to a device time to
   * get the server's. Count both from the start of the trial. An event that would then lie after its
   * own arrival, because the offset is only an estimate, is placed at its arrival.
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
      this.wasm.to_server_clock_json(JSON.stringify(records), JSON.stringify(request))
    ) as ObservationRecord[];
  }
}

function extractRequest(
  views: readonly ViewName[],
  cutoffsMs: readonly number[],
  settings: ExtractionSettings
): string {
  return JSON.stringify({
    views,
    // Events arrive at whole milliseconds, so rounding down changes nothing that is visible.
    cutoffs_ms: cutoffsMs.map((cutoff) => Math.floor(time("cutoffMs", cutoff))),
    options: settings.extractOptions,
    source_granularity: settings.sourceGranularity,
  });
}
