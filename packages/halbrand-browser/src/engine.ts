import type * as Bindings from "../pkg/halbrand_wasm.js";
import { compile } from "./load.js";
import { checkSettings, finite, time, toJson } from "./numbers.js";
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
  WasmSource,
} from "./types.js";

export interface ExtractionSettings {
  extractOptions?: ExtractOptions;
  sourceGranularity?: SourceGranularity;
}

let loaded: HalbrandBrowserEngine | undefined;

/** Halbrand's replay and feature extraction, in WebAssembly. */
export class HalbrandBrowserEngine {
  private constructor(private readonly wasm: typeof Bindings) {}

  /**
   * Loads the WebAssembly file that comes with this package.
   *
   * It finds the file next to the package's JavaScript. If your bundler does not put it there, pass
   * its address or its bytes. A page needs only one engine, so later calls return the same one.
   */
  static async load(
    source?: WasmSource | PromiseLike<WasmSource>
  ): Promise<HalbrandBrowserEngine> {
    if (source === undefined && loaded) return loaded;
    const module = await compile(source);
    const wasm = await import("../pkg/halbrand_wasm.js");
    await wasm.default({ module_or_path: module });
    loaded ??= new HalbrandBrowserEngine(wasm);
    return loaded;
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
   * get the server's: `receivedMs` minus the `sent_ms` of the batch. Count from the start of the
   * trial. Fractions are rounded to the nearest millisecond.
   *
   * The offset is only an estimate, so an event that would then lie after its own arrival is placed
   * at its arrival, and one that would lie up to a second before the start of the trial at the start.
   */
  toServerClock(
    records: readonly ObservationRecord[],
    clock: { deviceOffsetMs: number; receivedMs: number }
  ): ObservationRecord[] {
    checkSettings("toServerClock", clock, ["deviceOffsetMs", "receivedMs"]);
    const request = {
      device_offset_ms: finite("deviceOffsetMs", clock.deviceOffsetMs),
      received_ms: finite("receivedMs", clock.receivedMs),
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
  checkSettings("this call", settings, ["extractOptions", "sourceGranularity"]);
  return toJson({
    views,
    // Events arrive at whole milliseconds, so rounding down changes nothing that is visible.
    cutoffs_ms: cutoffsMs.map((cutoff) => Math.floor(time("cutoffMs", cutoff))),
    options: settings.extractOptions,
    source_granularity: settings.sourceGranularity,
  });
}
