/**
 * @halbrand/browser: records what happens in a browser without its content, and extracts features
 * with the same Rust code as the Python package, compiled to WebAssembly.
 *
 * Records only listed action names, relative pointer and scroll movement, and times. Never typed
 * text, keys, form contents, clipboard data, screenshots or URLs.
 */

export { BrowserSessionCollector, DEFAULT_ACTIONS } from "./collector.js";
export type { CollectorOptions } from "./collector.js";
export { HalbrandBrowserEngine } from "./engine.js";
export type { ExtractionSettings, WasmSource } from "./engine.js";
export type * from "./types.js";
