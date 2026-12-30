/**
 * @halbrand/browser: records what happens in a browser without its content, and extracts features
 * with the same Rust code as the Python package, compiled to WebAssembly.
 *
 * Records clicks, key presses, listed action names, relative pointer and scroll movement, and times.
 * Never which key was pressed, text, form contents, clipboard data, screenshots or URLs.
 */

export { BrowserSessionCollector, DEFAULT_ACTIONS } from "./collector.js";
export type { CollectorOptions } from "./collector.js";
export { HalbrandBrowserEngine } from "./engine.js";
export type { ExtractionSettings } from "./engine.js";
export { PAGE_EVENTS, recordPage } from "./page.js";
export type { PageEvent, PageSettings } from "./page.js";
export { sendBatches } from "./send.js";
export type { Answer, SendSettings } from "./send.js";
export type * from "./types.js";
