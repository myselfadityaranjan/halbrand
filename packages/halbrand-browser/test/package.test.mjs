import test, { after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const root = fileURLToPath(new URL("..", import.meta.url));
const work = fs.mkdtempSync(path.join(os.tmpdir(), "halbrand-browser-"));
after(() => fs.rmSync(work, { recursive: true }));

function npm(args, cwd) {
  // Windows runs npm through a script, which Node.js only starts in a shell.
  const windows = process.platform === "win32";
  return execFileSync("npm", args, { cwd, encoding: "utf8", shell: windows, stdio: ["ignore", "pipe", "ignore"] });
}

const [packed] = JSON.parse(npm(["pack", "--json", "--ignore-scripts", "--pack-destination", work], root));

/** Installs the packed file in an empty folder, as someone who downloaded it would. */
const project = path.join(work, "project");
fs.mkdirSync(project);
fs.writeFileSync(path.join(project, "package.json"), '{"private":true,"type":"module"}');
npm(["install", "--offline", "--no-audit", "--no-fund", path.join(work, packed.filename)], project);

function typeErrors(source) {
  const file = path.join(project, "page.ts");
  fs.writeFileSync(file, source);
  const program = ts.createProgram([file], {
    strict: true,
    noEmit: true,
    skipLibCheck: false,
    // Neither browser nor Node.js types: a project may have only one of them.
    lib: ["lib.es2022.d.ts"],
    types: [],
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.NodeNext,
    moduleResolution: ts.ModuleResolutionKind.NodeNext,
  });
  return ts
    .getPreEmitDiagnostics(program)
    .map((d) => `${d.start}: ${ts.flattenDiagnosticMessageText(d.messageText, "\n")}`);
}

test("the package holds the engine once, its licence and no tests", () => {
  assert.deepEqual(packed.files.map((f) => f.path).sort(), [
    "LICENSE",
    "README.md",
    "dist/collector.d.ts",
    "dist/collector.js",
    "dist/engine.d.ts",
    "dist/engine.js",
    "dist/index.d.ts",
    "dist/index.js",
    "dist/numbers.d.ts",
    "dist/numbers.js",
    "dist/types.d.ts",
    "dist/types.js",
    "package.json",
    "pkg/halbrand_wasm.d.ts",
    "pkg/halbrand_wasm.js",
    "pkg/halbrand_wasm_bg.wasm",
    "pkg/halbrand_wasm_bg.wasm.d.ts",
    "types/wasm-file.d.ts",
  ]);
  const licence = (folder) => fs.readFileSync(path.join(folder, "LICENSE"), "utf8");
  assert.equal(licence(root), licence(path.join(root, "../..")));
});

test("the installed package runs in Node.js as the README shows", () => {
  const script = `
    import { readFile } from "node:fs/promises";
    import { BrowserSessionCollector, HalbrandBrowserEngine } from "@halbrand/browser";
    const wasm = new URL(import.meta.resolve("@halbrand/browser/halbrand_wasm_bg.wasm"));
    const engine = await HalbrandBrowserEngine.load(await readFile(wasm));
    const collector = new BrowserSessionCollector("t1");
    collector.recordAction("read", 5);
    const { view } = engine.replayAndExtract("t1", collector.snapshot(), 10, "counts_v1");
    process.stdout.write(engine.version() + " " + view.exact_key);
  `;
  const { stdout, stderr } = spawnSync(process.execPath, ["--input-type=module", "-e", script], {
    cwd: project,
    encoding: "utf8",
  });
  assert.equal(stderr, "");
  assert.equal(stdout, `${packed.version} read=1,open=0,point=0,scroll=0,wait=0`);
});

test("the types need neither browser nor Node.js types, and catch misspelled names", () => {
  const source = `
    import { BrowserSessionCollector, HalbrandBrowserEngine } from "@halbrand/browser";
    import wasm from "@halbrand/browser/halbrand_wasm_bg.wasm";
    const engine = await HalbrandBrowserEngine.load(new Uint8Array(8));
    const collector = new BrowserSessionCollector("t1", { actions: ["click"], maxEvents: 10 });
    const trials = [{ trial_id: "t1", observations: collector.takeBatch() }];
    const address: string = wasm;
    const values: number[] = engine.extractFeatures(trials, ["counts_v1"], [5], {
      extractOptions: { vocabulary: ["click"], allowed_typing_modes: ["touch"] },
    })[0]!.rows[0]!.values;
    // @ts-expect-error: no such view
    engine.extractFeatures(trials, ["count_v9"], [5]);
    // @ts-expect-error: no such setting
    engine.extractFeatures(trials, ["counts_v1"], [5], { extractOptions: { vocabulry: [] } });
    // @ts-expect-error: no such input mode
    collector.recordScroll(1, 5, "mouse");
    export { address, values };
  `;
  assert.deepEqual(typeErrors(source), []);
});

test("the types describe what the engine returns, field by field", async () => {
  const { BrowserSessionCollector, HalbrandBrowserEngine } = await import("../dist/index.js");
  const wasm = fs.readFileSync(path.join(root, "pkg/halbrand_wasm_bg.wasm"));
  const engine = await HalbrandBrowserEngine.load(wasm);
  const collector = new BrowserSessionCollector("t1");
  collector.recordAction("read", 1);
  collector.recordScroll(1.5, 2);
  collector.recordPrivacyBoundary();
  collector.recordPointerDelta(1, 2, 3);
  const device = collector.snapshot();
  const conflict = { ...device[2], dx: 5 };
  const server = engine.toServerClock([...device, conflict], { deviceOffsetMs: 0, receivedMs: 9 });
  const trials = [{ trial_id: "t1", observations: server }];
  const result = engine.replayAndExtract("t1", [server[0], server[1], ...device], 9, "path_v1");
  const degraded = engine.replayAndExtract("t1", server, 9, "path_v1");
  assert.equal(degraded.replay.quarantined.length, 1);
  assert.ok(degraded.replay.degraded_reason);

  // The engine's list of views must be the one that the types offer.
  let views;
  try {
    engine.descriptorForView("no_such_view");
  } catch (error) {
    views = error.message.match(/[a-z_]+_v\d+/g);
  }
  assert.ok(views?.length >= 8, String(views));

  // TypeScript refuses a literal with a missing, unknown or wrongly typed field.
  const literal = (type, value) => `const _${literal.n++}: ${type} = ${JSON.stringify(value)};\n`;
  literal.n = 0;
  const source =
    'import type * as h from "@halbrand/browser";\n' +
    literal("h.ViewName[]", views) +
    literal("h.ObservationRecord[]", server) +
    literal("h.ReplayExtractResult", result) +
    literal("h.ReplayExtractResult", degraded) +
    literal("h.FeatureTable[]", engine.extractFeatures(trials, ["counts_v1", "timing_v1"], [9])) +
    literal("h.ViewDescriptor", engine.descriptorForView("scroll_v1"));
  assert.deepEqual(typeErrors(source), []);
});
