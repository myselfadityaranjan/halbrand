import type { BrowserSessionCollector } from "./collector.js";
import { checkSettings } from "./numbers.js";
import type { InputMode } from "./types.js";

/** What `recordPage` records, by the names that the events get. */
export const PAGE_EVENTS = ["click", "key_press", "pointer_move", "scroll"] as const;

export type PageEvent = (typeof PAGE_EVENTS)[number];

export interface PageSettings {
  /** Which of them to record. All by default. */
  events?: readonly PageEvent[];
}

const POINTERS: Readonly<Record<string, InputMode>> = {
  mouse: "mouse_keyboard",
  touch: "touch",
  pen: "pen",
};
/** A scroll that starts later than this after the last input was not made by the user. */
const SCROLL_FOLLOWS_WITHIN_MS = 500;
/** After a click on a label, the browser itself clicks the field that belongs to it. */
const LABEL_FOLLOWS_WITHIN_MS = 10;

let recording = false;

/**
 * Records clicks, key presses, pointer movement and scrolling up and down on this page, until you
 * call the function that it returns.
 *
 * It records when something happened, how far it moved and with what kind of device. It never looks at
 * keys, text, addresses or what was clicked, and does not record positions.
 */
export function recordPage(
  collector: BrowserSessionCollector,
  settings: PageSettings = {}
): () => void {
  checkSettings("recordPage", settings, ["events"]);
  const { events = PAGE_EVENTS } = settings;
  if (!Array.isArray(events) || events.some((name) => !PAGE_EVENTS.includes(name))) {
    throw new Error(`events must be a list with any of: ${PAGE_EVENTS.join(", ")}`);
  }
  if (typeof document === "undefined") {
    throw new Error("recordPage() works on a page; elsewhere, call the collector's own methods");
  }
  if (recording) {
    throw new Error(
      "this page is being recorded already; call the function that the first recordPage() returned"
    );
  }
  recording = true;

  const listeners = new AbortController();
  /** Listens before the page does, so that no handler can hide an event. */
  const listen = <E extends Event>(type: string, handle: (event: E) => void) =>
    addEventListener(type, handle as (event: Event) => void, {
      capture: true,
      passive: true,
      signal: listeners.signal,
    });

  // What the user last touched the page with. A key press does not say where it came from, and
  // after a touch it is most likely from a keyboard on the screen.
  let device: InputMode = "mouse_keyboard";
  let lastInput = -Infinity;
  let lastClick = -Infinity;
  const noteInput = (event: Event) => {
    if (!event.isTrusted) return;
    if (event.type === "wheel") device = "mouse_keyboard";
    if (event.type === "pointerdown" || event.type === "keydown") lastClick = -Infinity;
    const { pointerType, buttons } = event as PointerEvent;
    if (pointerType) device = POINTERS[pointerType] ?? "unknown";
    // Moving a mouse without pressing a button does not scroll.
    if (event.type !== "pointermove" || buttons > 0) lastInput = performance.now();
  };
  for (const type of ["pointerdown", "pointermove", "touchmove", "wheel", "keydown"]) {
    listen(type, noteInput);
  }

  const madeWith = (event: Event): InputMode => {
    if (!event.isTrusted) return "programmatic";
    const { pointerType } = event as PointerEvent;
    return pointerType ? (POINTERS[pointerType] ?? "unknown") : device;
  };

  if (events.includes("click")) {
    listen("click", (event) => {
      const { isTrusted, timeStamp } = event;
      if (isTrusted && timeStamp - lastClick < LABEL_FOLLOWS_WITHIN_MS) return;
      if (isTrusted) lastClick = timeStamp;
      collector.recordClick(timeStamp, madeWith(event));
    });
  }

  if (events.includes("key_press")) {
    listen<KeyboardEvent>("keydown", (event) => {
      // A key that is held down repeats without being pressed again.
      if (event.repeat) return;
      collector.recordKeyPress(event.timeStamp, madeWith(event), event.isComposing);
    });
  }

  if (events.includes("pointer_move")) {
    let last = { id: NaN, x: 0, y: 0 };
    const move = (event: PointerEvent) => {
      const { id, x, y } = last;
      last = { id: event.pointerId, x: event.clientX, y: event.clientY };
      // Every touch is a new pointer. Where it starts is not a movement.
      if (id !== last.id) return;
      const [dx, dy] = [last.x - x, last.y - y];
      if (dx !== 0 || dy !== 0) {
        collector.recordPointerDelta(dx, dy, event.timeStamp, madeWith(event));
      }
    };
    listen("pointerdown", move);
    listen("pointermove", move);
  }

  if (events.includes("scroll")) {
    const tops = new WeakMap<Element, number>();
    for (const box of document.querySelectorAll("*")) {
      if (box.scrollTop !== 0) tops.set(box, box.scrollTop);
    }
    listen("scroll", (event) => {
      const box = event.target === document ? document.scrollingElement : event.target;
      if (!(box instanceof Element)) return;
      const delta = box.scrollTop - (tops.get(box) ?? 0);
      if (delta === 0) return;
      tops.set(box, box.scrollTop);
      const now = performance.now();
      const byUser = now - lastInput <= SCROLL_FOLLOWS_WITHIN_MS;
      // A page goes on scrolling for a while after the finger or the wheel has stopped.
      if (byUser) lastInput = now;
      collector.recordScroll(delta, event.timeStamp, byUser ? device : "programmatic");
    });
  }

  // The browser can keep a page while the user visits another one, and show it again.
  listen<PageTransitionEvent>("pageshow", (event) => {
    if (event.persisted) collector.recordPrivacyBoundary();
  });

  return () => {
    if (listeners.signal.aborted) return;
    listeners.abort();
    recording = false;
    // Whatever is recorded later does not follow directly on what was recorded here.
    collector.recordPrivacyBoundary();
  };
}
