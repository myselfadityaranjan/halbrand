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

/** Ends with an error if Chrome takes too long. A test that waits for ever would not even say its name. */
function inTime(promise, what) {
  let timer;
  const late = new Promise((_, reject) => {
    timer = setTimeout(reject, PATIENCE_MS, new Error(`Chrome took too long to ${what}`));
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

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
  const closed = once(chrome, "exit");
  /** Ends Chrome if it is still there, and removes its files. */
  async function cleanUp() {
    chrome.kill("SIGKILL");
    await closed;
    // Its helpers can hold the other end for longer, and the tests would wait for them.
    chrome.stderr.destroy();
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  }
  const socket = await inTime(connect(chrome), "start").catch(async (error) => {
    await cleanUp();
    throw error;
  });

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
    const answer = new Promise((resolve, reject) => waiting.set(id, { resolve, reject }));
    return inTime(answer, `do ${method}`);
  }

  /** Opens a tab. */
  async function open(url) {
    const { targetId } = await call("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await call("Target.attachToTarget", { targetId, flatten: true });
    const send = (method, params) => call(method, params, sessionId);
    const next = (event) => inTime(once(events, `${sessionId} ${event}`), `reach ${event}`);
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
      const late = JSON.stringify(`this did not come true: ${expression}`);
      await run(`(async () => {
        const end = Date.now() + ${PATIENCE_MS / 2};
        while (!(${expression})) {
          if (Date.now() > end) throw new Error(${late});
          await new Promise((next) => setTimeout(next, 10));
        }
      })()`);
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
    call("Browser.close").catch(() => {});
    // The tests are over, so it does not matter if this takes too long.
    await inTime(closed, "close").catch(() => {});
    await cleanUp();
  }
  return { open, close };
}

async function connect(chrome) {
  const socket = new WebSocket(await debuggingAddress(chrome));
  await once(socket, "open");
  return socket;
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
