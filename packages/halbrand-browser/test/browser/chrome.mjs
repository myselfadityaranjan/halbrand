/** Starts Chrome without a window and drives it through its debugging protocol. */
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PLACES = [
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
];
const PATIENCE_MS = 60_000;

export async function startChrome() {
  const program = process.env.CHROME ?? PLACES.find((place) => fs.existsSync(place));
  if (!program) throw new Error("Chrome was not found; set CHROME to its path");
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "halbrand-chrome-"));
  const chrome = spawn(
    program,
    [
      "--headless=new",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-networking",
      "--use-mock-keychain",
      // Lets a page move the mouse as a hand does, also between the processes of its frames.
      "--enable-gpu-benchmarking",
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] }
  );
  const socket = new WebSocket(await debuggingAddress(chrome));
  await once(socket, "open");

  let calls = 0;
  const waiting = new Map();
  const events = new EventTarget();
  socket.addEventListener("message", ({ data }) => {
    const { id, result, error, method, sessionId, params } = JSON.parse(data);
    if (!id) {
      events.dispatchEvent(new CustomEvent(`${sessionId} ${method}`, { detail: params }));
      return;
    }
    const { resolve, reject } = waiting.get(id);
    waiting.delete(id);
    if (error) reject(new Error(error.message));
    else resolve(result);
  });
  function call(method, params = {}, sessionId = undefined) {
    const id = ++calls;
    socket.send(JSON.stringify({ id, method, params, sessionId }));
    return new Promise((resolve, reject) => {
      waiting.set(id, { resolve, reject });
      // A test that waits for ever would not even say its name.
      setTimeout(reject, PATIENCE_MS, new Error(`Chrome took too long for ${method}`)).unref();
    });
  }

  /** Opens a tab. */
  async function open(url) {
    const { targetId } = await call("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await call("Target.attachToTarget", { targetId, flatten: true });
    const send = (method, params) => call(method, params, sessionId);
    const next = (event) => once(events, `${sessionId} ${event}`);
    await send("Page.enable");
    await send("Page.setLifecycleEventsEnabled", { enabled: true });

    /** The value of an expression in the page. Promises are waited for. */
    async function run(expression) {
      const { result, exceptionDetails: problem } = await send("Runtime.evaluate", {
        expression,
        awaitPromise: true,
        returnByValue: true,
        userGesture: true,
      });
      if (problem) throw new Error(problem.exception?.description ?? problem.text);
      return result.value;
    }
    async function until(expression) {
      await run(`new Promise((done) => {
        (function look() { (${expression}) ? done() : setTimeout(look, 10); })();
      })`);
    }
    async function visit(address) {
      const loaded = next("Page.loadEventFired");
      await send("Page.navigate", { url: address });
      await loaded;
    }
    async function back() {
      const { currentIndex, entries } = await send("Page.getNavigationHistory");
      const arrived = next("Page.frameNavigated");
      await send("Page.navigateToHistoryEntry", { entryId: entries[currentIndex - 1].id });
      await arrived;
    }
    await visit(url);
    return { send, run, until, visit, back };
  }

  async function close() {
    const closed = once(chrome, "exit");
    await call("Browser.close").catch(() => {});
    await closed;
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  }
  return { open, close };
}

async function debuggingAddress(chrome) {
  let output = "";
  for await (const part of chrome.stderr) {
    output += part;
    const address = output.match(/DevTools listening on (ws:\S+)/)?.[1];
    if (address) return address;
  }
  throw new Error(`Chrome did not start: ${output}`);
}
