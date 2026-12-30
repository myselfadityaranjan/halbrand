// Compiles crates/halbrand-wasm and writes ./pkg. Needs cargo and wasm-bindgen on the PATH.
import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repository = fileURLToPath(new URL("../../..", import.meta.url));
const pkg = fileURLToPath(new URL("../pkg", import.meta.url));

function run(command, args, stdout = "inherit") {
  return execFileSync(command, args, {
    cwd: repository,
    encoding: "utf8",
    maxBuffer: 2 ** 26,
    stdio: ["ignore", stdout, "inherit"],
  });
}

const target = "wasm32-unknown-unknown";
run("cargo", ["build", "--locked", "--profile=browser", "-p", "halbrand-wasm", "--target", target]);
// Ask cargo where it builds, because CARGO_TARGET_DIR and cargo's own settings can move it.
const metadata = run("cargo", ["metadata", "--no-deps", "--format-version=1"], "pipe");
const built = path.join(JSON.parse(metadata).target_directory, target, "browser");
const file = path.join(built, "halbrand_wasm.wasm");
// The names of the Rust functions are a third of the file, and only a debugger reads them.
run("wasm-bindgen", ["--target", "web", "--remove-name-section", "--out-dir", pkg, file]);
