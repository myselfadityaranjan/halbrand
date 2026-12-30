// Runs calls on the browser package. Usage: node west_gate_host.mjs <package> <calls> <results>
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { isDeepStrictEqual } from "node:util";

const [root, callsFile, resultsFile] = process.argv.slice(2);
const load = (file) => import(pathToFileURL(path.join(root, file)));
const { HalbrandBrowserEngine } = await load("dist/index.js");
const engine = await HalbrandBrowserEngine.load(
  await readFile(path.join(root, "pkg/halbrand_wasm_bg.wasm"))
);
const wasm = await load("pkg/halbrand_wasm.js");

function run([name, ...args]) {
  try {
    return { ok: wasm[name](...args) };
  } catch (error) {
    return { error: error.message };
  }
}

/** The public function reads and writes every number in JavaScript, which must not change any. */
function sameThroughJavaScript([, trials, request], { ok }) {
  const { views, cutoffs_ms, options, source_granularity } = JSON.parse(request);
  const settings = { extractOptions: options, sourceGranularity: source_granularity };
  const tables = engine.extractFeatures(JSON.parse(trials), views, cutoffs_ms, settings);
  return isDeepStrictEqual(tables, JSON.parse(ok));
}

const results = JSON.parse(await readFile(callsFile, "utf8")).map((call) => {
  const result = run(call);
  if (call[0] === "extract_features_json" && result.ok && !sameThroughJavaScript(call, result)) {
    return { error: "extractFeatures differs from the binding it calls" };
  }
  return result;
});
await writeFile(resultsFile, JSON.stringify(results));
