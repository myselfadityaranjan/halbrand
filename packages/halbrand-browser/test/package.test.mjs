import test, { after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

import { examples } from "./readme.mjs";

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

function typeErrors(source, options = {}) {
  const file = path.join(project, "page.ts");
  fs.writeFileSync(file, source);
  const program = ts.createProgram([file], {
    strict: true,
    exactOptionalPropertyTypes: true,
    noUncheckedIndexedAccess: true,
    noPropertyAccessFromIndexSignature: true,
    noEmit: true,
    skipLibCheck: false,
    // Neither browser nor Node.js types: a project may have only one of them.
    lib: ["lib.es2022.d.ts"],
    types: [],
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.NodeNext,
    moduleResolution: ts.ModuleResolutionKind.NodeNext,
    ...options,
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
    "dist/input.d.ts",
    "dist/input.js",
    "dist/load.d.ts",
    "dist/load.js",
    "dist/numbers.d.ts",
    "dist/numbers.js",
    "dist/page.d.ts",
    "dist/page.js",
    "dist/place.d.ts",
    "dist/place.js",
    "dist/scroll.d.ts",
    "dist/scroll.js",
    "dist/send.d.ts",
    "dist/send.js",
    "dist/types.d.ts",
    "dist/types.js",
    "package.json",
    "pkg/THIRD-PARTY-LICENCES.txt",
    "pkg/halbrand_wasm.d.ts",
    "pkg/halbrand_wasm.js",
    "pkg/halbrand_wasm_bg.wasm",
    "pkg/halbrand_wasm_bg.wasm.d.ts",
    "pkg/version.d.ts",
    "pkg/version.js",
    "types/wasm-file.d.ts",
  ]);
  const licence = (folder) => fs.readFileSync(path.join(folder, "LICENSE"), "utf8");
  assert.equal(licence(root), licence(path.join(root, "../..")));
});

test("no file says on whose computer it was built", () => {
  const repository = fs.realpathSync(path.join(root, "../.."));
  const installed = path.join(project, "node_modules/@halbrand/browser");
  for (const { path: name } of packed.files) {
    const content = fs.readFileSync(path.join(installed, name), "latin1");
    for (const folder of [os.homedir(), repository]) {
      assert.ok(!content.includes(folder), `${name} contains ${folder}`);
    }
    assert.doesNotMatch(content, /\.cargo\/registry|\.rustup\/toolchains/, name);
  }
});

test("the licences name every Rust package whose code is in the WebAssembly file", () => {
  const read = (name) => fs.readFileSync(path.join(root, "pkg", name), "latin1");
  // Rust writes the paths of its source files into error messages.
  const used = [...read("halbrand_wasm_bg.wasm").matchAll(/\/registry\/src\/[^/]+\/([\w-]+)-(\d+\.\d+\.\d+)/g)];
  const found = [...new Set(used.map(([, name, version]) => `${name} ${version}`))];
  assert.ok(found.some((name) => name.startsWith("serde_json ")), String(found));
  const licences = read("THIRD-PARTY-LICENCES.txt");
  const listed = [...licences.matchAll(/^([\w-]+ \d+\.\d+\.\d+) \((.+)\)$/gm)];
  assert.deepEqual(found.filter((name) => !listed.some(([, other]) => other === name)), []);
  // A licence that is not Apache-2.0 must be there word for word.
  const other = listed.filter(([, , licence]) => !licence.split(/ OR |\//).includes("Apache-2.0"));
  assert.ok(other.length > 0);
  for (const [heading] of other) {
    const [section] = licences.slice(licences.indexOf(heading)).split("-".repeat(80));
    assert.match(section, /Permission is hereby granted, free of charge/, heading);
    assert.match(section, /THE SOFTWARE IS PROVIDED "AS IS"/, heading);
  }
});

test("the installed package runs in Node.js", () => {
  const script = `
    import { BrowserSessionCollector, HalbrandBrowserEngine } from "@halbrand/browser";
    const engine = await HalbrandBrowserEngine.load();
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

test("a program that uses require() can load it too", () => {
  const script = `
    const { HalbrandBrowserEngine } = require("@halbrand/browser");
    HalbrandBrowserEngine.load().then((engine) => process.stdout.write(engine.version()));
  `;
  const options = { cwd: project, encoding: "utf8" };
  const { stdout } = spawnSync(process.execPath, ["--input-type=commonjs", "-e", script], options);
  assert.equal(stdout, packed.version);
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

test("the types fit what browsers have, with the strictest settings", () => {
  const source = `
    import {
      BrowserSessionCollector, HalbrandBrowserEngine, PAGE_EVENTS, recordPage, sendBatches,
      type EventBatch, type WasmSource,
    } from "@halbrand/browser";
    import wasm from "@halbrand/browser/halbrand_wasm_bg.wasm";
    const response = fetch(wasm);
    const sources: WasmSource[] = [
      wasm, new URL(wasm, import.meta.url), location, await response, new ArrayBuffer(8),
      new DataView(new ArrayBuffer(8)), await WebAssembly.compileStreaming(response),
    ];
    for (const source of sources) await HalbrandBrowserEngine.load(source);
    await HalbrandBrowserEngine.load(response);
    // @ts-expect-error: not a source
    await HalbrandBrowserEngine.load(5);
    // @ts-expect-error: a class of WebAssembly, but not a compiled file
    await HalbrandBrowserEngine.load(new WebAssembly.Table({ element: "anyfunc", initial: 1 }));

    const collector = new BrowserSessionCollector("t1");
    const stop: () => void = recordPage(collector, { events: ["click", ...PAGE_EVENTS] });
    const body = (batch: EventBatch) => JSON.stringify(batch);
    const stopSending = sendBatches(collector, {
      send: (batch) => fetch("/events", { method: "POST", body: body(batch), keepalive: true }),
      everyMs: 500,
    });
    sendBatches(collector, { send: async () => true });
    sendBatches(collector, { send: () => false });
    // @ts-expect-error: this does not say whether the events arrived
    sendBatches(collector, { send: async (batch) => { await fetch("/events", { body: body(batch) }); } });
    // @ts-expect-error: no such event
    recordPage(collector, { events: ["keydown"] });
    const left: number = (await stopSending()).length;
    export { left, stop };
  `;
  const dom = ["lib.es2022.d.ts", "lib.dom.d.ts"];
  assert.deepEqual(typeErrors(source, { lib: dom }), []);
  const bundler = {
    module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Bundler,
    verbatimModuleSyntax: true,
  };
  assert.deepEqual(typeErrors(source, { lib: dom, ...bundler }), []);
});

test("the examples of the README compile in a strict TypeScript project", () => {
  const [record, stop, own] = examples("1. Record a page and send it");
  const [receive] = examples("2. Receive it on the server");
  const [extract] = examples("3. Extract features");
  const [bundler] = examples("If load() fails");
  const typed = receive.replace("store(batch)", "store(batch: EventBatch)");
  assert.notEqual(typed, receive);
  const lib = ["lib.es2022.d.ts", "lib.dom.d.ts"];
  for (const example of [
    record + stop,
    `import { BrowserSessionCollector } from "@halbrand/browser";
     declare const button: HTMLButtonElement;\n${own}`,
    `import type { EventBatch } from "@halbrand/browser";\n${typed}${extract}`,
    `import { HalbrandBrowserEngine } from "@halbrand/browser";\n${bundler}`,
  ]) {
    assert.deepEqual(typeErrors(example, { lib }), [], example);
  }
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
