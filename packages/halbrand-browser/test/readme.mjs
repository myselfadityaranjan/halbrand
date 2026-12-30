/** The examples of the README, so that tests can run them as they are. */
import fs from "node:fs";

export const readme = fs.readFileSync(new URL("../README.md", import.meta.url), "utf8");

/** The JavaScript examples under a heading. */
export function examples(heading) {
  const section = readme.split(/^## /m).find((part) => part.startsWith(`${heading}\n`));
  if (!section) throw new Error(`the README has no heading '${heading}'`);
  return [...section.matchAll(/^( *)```js\n(.*?)^ *```$/gms)].map(([, , code]) => code);
}

/** The server of the README, with a function that gives what its last example computes. */
export async function exampleServer() {
  const [receive] = examples("2. Receive it on the server");
  const [extract] = examples("3. Extract features");
  const code = `${receive}
    export function result() {
      const console = { log() {} };
      ${extract}
      return { observations, lost, table: tables[0] };
    }`;
  return run(code);
}

let files = 0;
/** Runs code from a file in this folder, where the name of the package means this package. */
export async function run(code) {
  const file = new URL(`./example-${process.pid}-${files++}.mjs`, import.meta.url);
  fs.writeFileSync(file, code);
  try {
    return await import(file);
  } finally {
    fs.unlinkSync(file);
  }
}
