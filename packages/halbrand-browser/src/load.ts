import { VERSION } from "../pkg/version.js";
import type { WebResponse } from "./types.js";

const FILE = "halbrand_wasm_bg.wasm";
const HELP = "the README of @halbrand/browser says what to do under 'If load() fails'";
/** Every WebAssembly file starts with these, and nothing else is needed for a valid one. */
const SMALLEST_MODULE = Uint8Array.of(0, 0x61, 0x73, 0x6d, 1, 0, 0, 0);

/** Compiles the file, and refuses one that does not belong to this version of the JavaScript. */
export async function compile(source: unknown): Promise<WebAssembly.Module> {
  if (typeof WebAssembly === "undefined") {
    throw new Error("WebAssembly is switched off here, so features cannot be extracted");
  }
  // Bundlers look for exactly this expression.
  const nearby = new URL("../pkg/halbrand_wasm_bg.wasm", import.meta.url);
  const given = await (source === undefined ? nearby : source);
  const module = isA("WebAssembly.Module", given)
    ? (given as WebAssembly.Module)
    : await compileBytes(await read(given));
  const [version] = WebAssembly.Module.customSections(module, "halbrand-version");
  if (!version || new TextDecoder().decode(version) !== VERSION) {
    throw new Error(
      `this is not the ${FILE} of @halbrand/browser ${VERSION}; ` +
        "use the file that comes with this version, and empty caches that may hold an older one"
    );
  }
  return module;
}

async function read(given: unknown): Promise<BufferSource> {
  if (ArrayBuffer.isView(given) || isA("ArrayBuffer", given)) return given as BufferSource;
  const { href, arrayBuffer } = Object(given) as Partial<WebResponse & { href: unknown }>;
  if (typeof arrayBuffer === "function") return body(given as WebResponse);
  const address = typeof given === "string" ? given : href;
  if (typeof address !== "string") {
    throw new TypeError(
      `load() takes the bytes or the address of ${FILE}, the answer of fetch(), ` +
        "a WebAssembly.Module, or nothing"
    );
  }
  const files = address.startsWith("file:") && nodeFiles();
  try {
    return await (files ? files.readFile(new URL(address)) : body(await fetch(address)));
  } catch (cause) {
    throw new Error(`${FILE} could not be loaded; ${HELP}`, { cause });
  }
}

/** Node.js cannot fetch files. Asked in this way, bundlers do not look for the module. */
function nodeFiles(): typeof import("node:fs/promises") | undefined {
  return globalThis.process?.getBuiltinModule?.("node:fs/promises");
}

async function body(response: WebResponse): Promise<ArrayBuffer> {
  if (response.ok === false) {
    throw new Error(`the server answered with status ${response.status} instead of ${FILE}`);
  }
  return response.arrayBuffer();
}

async function compileBytes(given: BufferSource): Promise<WebAssembly.Module> {
  // Chrome and Node.js do not compile a DataView.
  const bytes = ArrayBuffer.isView(given)
    ? new Uint8Array(given.buffer, given.byteOffset, given.byteLength)
    : new Uint8Array(given);
  if (SMALLEST_MODULE.subarray(0, 4).some((byte, i) => bytes[i] !== byte)) {
    throw new Error(`something else was loaded instead of ${FILE}; ${HELP}`);
  }
  try {
    return await WebAssembly.compile(bytes);
  } catch (cause) {
    const allowed = await WebAssembly.compile(SMALLEST_MODULE).then(
      () => true,
      () => false
    );
    const problem = allowed
      ? `${FILE} is damaged`
      : "the Content Security Policy of this page forbids WebAssembly; " +
        "add 'wasm-unsafe-eval' to its script-src";
    throw new Error(problem, { cause });
  }
}

/** Also true for a value from another frame, which `instanceof` would not recognise. */
function isA(kind: string, value: unknown): boolean {
  return Object.prototype.toString.call(value) === `[object ${kind}]`;
}
