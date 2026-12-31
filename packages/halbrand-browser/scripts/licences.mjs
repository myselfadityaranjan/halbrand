import fs from "node:fs";
import path from "node:path";

const HEADER = `halbrand_wasm_bg.wasm contains code from the Rust packages below and from the Rust standard library
(https://www.rust-lang.org, MIT OR Apache-2.0). Where a licence offers a choice with Apache-2.0,
Halbrand uses the code under Apache-2.0. Its text is in the file LICENSE of this package.
`;

/**
 * The licences of all code in the WebAssembly file. `tree` is what `cargo tree` prints, a line such
 * as "itoa v1.0.19" for each package, and `packages` are those of `cargo metadata`.
 */
export function licences(tree, packages) {
  const inside = new Set(tree.split("\n").map((line) => line.split(" ").slice(0, 2).join(" ")));
  const used = packages
    // Those without a source are Halbrand's own.
    .filter((p) => p.source && inside.has(`${p.name} v${p.version}`))
    .sort((a, b) => (a.name < b.name ? -1 : 1));
  const sections = used.map((p) => {
    if (!p.license) throw new Error(`${p.name} does not say its licence`);
    const texts = licenceTexts(path.dirname(p.manifest_path), allowsApache(p.license));
    if (!allowsApache(p.license) && texts.length === 0) {
      throw new Error(`${p.name} comes without the text of its licence, ${p.license}`);
    }
    return [`${p.name} ${p.version} (${p.license})`, ...texts].join("\n\n");
  });
  return [HEADER, ...sections].join(`\n${"-".repeat(80)}\n`) + "\n";
}

function allowsApache(licence) {
  return licence.split(/ OR |\//).includes("Apache-2.0");
}

/** The texts that must go with the code. That of Apache-2.0 is in LICENSE already. */
function licenceTexts(folder, noticesOnly) {
  const wanted = noticesOnly ? /^notice/i : /^(licen[cs]e|copying|unlicense|notice)/i;
  return fs
    .readdirSync(folder)
    .filter((name) => wanted.test(name) && !/apache/i.test(name))
    .sort()
    .map((name) => fs.readFileSync(path.join(folder, name), "utf8").trim());
}
