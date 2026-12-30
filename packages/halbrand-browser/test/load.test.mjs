import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

import { HalbrandBrowserEngine } from "../dist/index.js";
import { VERSION } from "../pkg/version.js";

const address = new URL("../pkg/halbrand_wasm_bg.wasm", import.meta.url);
const file = fs.readFileSync(address);
const load = (source) => HalbrandBrowserEngine.load(source);
const answer = (body, options) => new Response(body, options);
const works = (engine) => assert.equal(engine.descriptorForView("counts_v1").name, "counts_v1");

/** Runs lines in a new process, because an engine stays loaded. */
function fresh(lines) {
  const script = `
    import { HalbrandBrowserEngine } from ${JSON.stringify(new URL("../dist/index.js", import.meta.url))};
    import fs from "node:fs";
    const load = (source) => HalbrandBrowserEngine.load(source);
    const file = fs.readFileSync(new URL(${JSON.stringify(address)}));
    const say = (promise) => promise.then((e) => e.version(), (e) => e.message).then(console.log);
    ${lines}`;
  const output = execFileSync(process.execPath, ["--input-type=module", "-e", script], {
    encoding: "utf8",
    cwd: fileURLToPath(new URL("..", import.meta.url)),
  });
  return output.trim().split("\n");
}

test("without a source, Node.js reads the file of the package", () => {
  assert.deepEqual(fresh("await say(load());"), [VERSION]);
});

test("without a source, a browser fetches the file next to the JavaScript", () => {
  const output = fresh(`
    globalThis.process = undefined;
    globalThis.fetch = async (address) => {
      console.log(String(address));
      return new Response(file);
    };
    await say(load());
    await say(load());`);
  assert.deepEqual(output, [address.href, VERSION, VERSION]);
});

const buffer = file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
const inside = new Uint8Array(file.length + 32);
inside.set(file, 16);
const elsewhere = vm.runInNewContext("new Uint8Array(length)", { length: file.length });
elsewhere.set(file);
for (const [name, source] of Object.entries({
  "an ArrayBuffer": () => buffer,
  "a Uint8Array inside a larger buffer": () => inside.subarray(16, 16 + file.length),
  "a DataView": () => new DataView(inside.buffer, 16, file.length),
  "bytes from another frame": () => elsewhere,
  "a buffer from another frame": () => elsewhere.buffer,
  "a text address": () => address.href,
  "a URL": () => address,
  "an object with an address": () => ({ href: address.href }),
  "the answer of fetch()": () => answer(file, { headers: { "content-type": "text/plain" } }),
  "a promise of that answer": () => Promise.resolve(answer(file)),
  "a compiled module": () => WebAssembly.compile(file),
})) {
  test(`load() takes ${name}`, async () => works(await load(source())));
}

test("load() fetches a web address that it was given", async (t) => {
  const fetch = t.mock.method(globalThis, "fetch", async () => answer(file));
  const web = "https://example.org/assets/engine-1a2b.wasm";
  for (const source of [web, new URL(web), { href: web }]) works(await load(source));
  assert.deepEqual(fetch.mock.calls.map((call) => call.arguments), [[web], [web], [web]]);
});

const something = /^Error: something else was loaded instead of halbrand_wasm_bg\.wasm; the README/;
const takes = /^TypeError: load\(\) takes the bytes or the address of halbrand_wasm_bg\.wasm, the answer/;
const unloadable = /^Error: halbrand_wasm_bg\.wasm could not be loaded; the README .* 'If load\(\) fails'$/;
const other = /^Error: this is not the halbrand_wasm_bg\.wasm of @halbrand\/browser \d+\.\d+\.\d+; use the file/;
for (const [name, source, expected] of [
  ["a web page", () => answer("<!doctype html>"), something],
  ["no bytes", () => new Uint8Array(0), something],
  ["an error of the server", () => answer("", { status: 404 }), /answered with status 404 instead of halbrand/],
  ["a damaged file", () => file.subarray(0, 5000), /^Error: halbrand_wasm_bg\.wasm is damaged$/],
  ["another WebAssembly file", () => Uint8Array.of(0, 0x61, 0x73, 0x6d, 1, 0, 0, 0), other],
  ["a file that is not there", () => new URL("missing.wasm", address), unloadable],
  ["an address that is none", () => "", unloadable],
  ["null", () => null, takes],
  ["a promise of nothing", () => Promise.resolve(undefined), takes],
  ["a number", () => 5, takes],
  ["an object", () => ({}), takes],
]) {
  test(`load() refuses ${name}, also after it worked`, async () => {
    works(await load());
    await assert.rejects(async () => load(source()), (error) => {
      assert.match(String(error), expected);
      return true;
    });
    works(await load());
  });
}

test("a file from another version of the package is refused", async () => {
  const old = Buffer.from(file);
  const at = old.lastIndexOf(VERSION);
  assert.equal(at, file.length - VERSION.length);
  old.write("0.0.1", at);
  await assert.rejects(load(old), new RegExp(`this is not the .* of @halbrand/browser ${VERSION}; use`));
  // The build before versions were written into the file.
  const [name] = WebAssembly.Module.customSections(await WebAssembly.compile(file), "halbrand-version");
  assert.equal(new TextDecoder().decode(name), VERSION);
  const unmarked = file.subarray(0, file.length - VERSION.length - "halbrand-version".length - 3);
  await assert.rejects(load(unmarked), /this is not the/);
});

test("a failed attempt does not spoil one at the same time, or a later one", () => {
  const output = fresh(`
    await Promise.all([say(load(new Uint8Array(9))), say(load(file)), say(load())]);
    await say(load());`);
  assert.deepEqual(output.map((line) => line.split(" ")[0]).sort(), [VERSION, VERSION, VERSION, "something"]);
});

test("whoever loads it at the same time or later gets the same engine", () => {
  const output = fresh(`
    const engines = await Promise.all([load(file), load(), load(file)]);
    engines.push(await load(), await load(file));
    console.log(new Set(engines).size);`);
  assert.deepEqual(output, ["1"]);
});

test("without WebAssembly, the error says so", () => {
  const [line] = fresh("delete globalThis.WebAssembly; await say(load());");
  assert.equal(line, "WebAssembly is switched off here, so features cannot be extracted");
});
