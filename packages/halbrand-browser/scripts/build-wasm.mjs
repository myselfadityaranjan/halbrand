// Compiles crates/halbrand-wasm and writes ./pkg. Needs cargo and wasm-bindgen on the PATH.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { licences } from "./licences.mjs";

const repository = fileURLToPath(new URL("../../..", import.meta.url));
const pkg = fileURLToPath(new URL("../pkg", import.meta.url));
const { version } = JSON.parse(fs.readFileSync(new URL("../package.json", import.meta.url), "utf8"));
const target = "wasm32-unknown-unknown";

// Rust writes the paths of source files into its error messages. Without this, the package would
// show the folders of whoever built it. The last rule that fits counts.
const folders = [
  [os.homedir(), "/home"],
  [process.env.CARGO_HOME ?? path.join(os.homedir(), ".cargo"), "/cargo"],
  [path.resolve(repository), "/halbrand"],
];
const flags = folders.map(([from, to]) => `--remap-path-prefix=${from}=${to}`);

function run(command, args, stdout = "inherit") {
  return execFileSync(command, args, {
    cwd: repository,
    encoding: "utf8",
    env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") },
    maxBuffer: 2 ** 26,
    stdio: ["ignore", stdout, "inherit"],
  });
}

run("cargo", ["build", "--locked", "--profile=browser", "-p", "halbrand-wasm", "--target", target]);
// Ask cargo where it builds, because CARGO_TARGET_DIR and cargo's own settings can move it.
const metadata = JSON.parse(
  run("cargo", ["metadata", "--locked", "--format-version=1", "--filter-platform", target], "pipe")
);
const built = path.join(metadata.target_directory, target, "browser", "halbrand_wasm.wasm");
fs.rmSync(pkg, { recursive: true, force: true });
// The names of the Rust functions are a third of the file, and only a debugger reads them.
run("wasm-bindgen", ["--target", "web", "--remove-name-section", "--out-dir", pkg, built]);

// Both halves say which version they are, so that load() can refuse a file from another one.
fs.appendFileSync(path.join(pkg, "halbrand_wasm_bg.wasm"), section("halbrand-version", version));
fs.writeFileSync(path.join(pkg, "version.js"), `export const VERSION = "${version}";\n`);
fs.writeFileSync(path.join(pkg, "version.d.ts"), "export declare const VERSION: string;\n");

const tree = ["tree", "--locked", "-p", "halbrand-wasm", "--target", target];
const names = run("cargo", [...tree, "-e", "normal,no-proc-macro", "--prefix=none"], "pipe");
fs.writeFileSync(path.join(pkg, "THIRD-PARTY-LICENCES.txt"), licences(names, metadata.packages));

/** A custom section of a WebAssembly file: 0, the length, the length of the name, name and text. */
function section(name, text) {
  const content = Buffer.from(`${String.fromCharCode(name.length)}${name}${text}`);
  // A length takes one byte only below 128.
  if (content.length > 127) throw new Error(`the section ${name} is too long`);
  return Buffer.concat([Buffer.of(0, content.length), content]);
}
