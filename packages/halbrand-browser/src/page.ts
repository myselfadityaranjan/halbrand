import type { BrowserSessionCollector } from "./collector.js";
import { followInput, type Listen } from "./input.js";
import { checkSettings } from "./numbers.js";

/** What `recordPage` records, by the names that the events get. */
export const PAGE_EVENTS = ["click", "key_press", "pointer_move", "scroll"] as const;

export type PageEvent = (typeof PAGE_EVENTS)[number];

export interface PageSettings {
  /** Which of them to record. All by default. */
  events?: readonly PageEvent[];
}

/** After a click on a label, the browser itself clicks the field that belongs to it. */
const LABEL_FOLLOWS_WITHIN_MS = 10;
/** The code of every key that goes to an input method, whichever key it is. */
const TAKEN_BY_INPUT_METHOD = 229;

let recording = false;

/**
 * Records clicks, key presses, pointer movement and scrolling up and down on this page, until you
 * call the function that it returns. Call it before your own scripts add listeners to `window`,
 * because those could hide events from it.
 *
 * It records when something happened, how far it moved and with what kind of device. It never records
 * which key was pressed, text, addresses, positions or what was clicked.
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
  /** Listens at the window, where an event arrives before an element of the page can stop it. */
  const listen: Listen = (type, handle, on = window) =>
    on.addEventListener(type, handle as (event: Event) => void, {
      capture: true,
      passive: true,
      signal: listeners.signal,
    });
  const user = followInput(listen);

  if (events.includes("click")) {
    let last = { at: -Infinity, input: user.lastInput(), field: undefined as unknown };
    listen("click", (event) => {
      const { isTrusted, timeStamp } = event;
      const path = event.composedPath();
      const input = user.lastInput();
      const isRepeated =
        timeStamp - last.at < LABEL_FOLLOWS_WITHIN_MS &&
        (isTrusted ? last.input === input : last.field === path[0]);
      const field = path.find((node) => node instanceof HTMLLabelElement)?.control;
      last = {
        at: isRepeated ? -Infinity : timeStamp,
        input,
        field: field === path[0] ? undefined : field,
      };
      if (!isRepeated) collector.recordClick(timeStamp, user.madeWith(event));
    });
  }

  if (events.includes("key_press")) {
    listen<KeyboardEvent>("keydown", (event) => {
      // A key that is held down repeats without being pressed again.
      if (event.repeat) return;
      // The first key of a composition comes before `isComposing` is set.
      const composing = event.isComposing || event.keyCode === TAKEN_BY_INPUT_METHOD;
      collector.recordKeyPress(event.timeStamp, user.madeWith(event), composing);
    });
  }

  /** Where each pointer was last. */
  const places = new Map<number, { x: number; y: number }>();
  if (events.includes("pointer_move")) {
    const move = (event: PointerEvent) => {
      const before = places.get(event.pointerId);
      const { clientX: x, clientY: y } = event;
      places.set(event.pointerId, { x, y });
      // Where a pointer appears is not a movement.
      if (!before || (x === before.x && y === before.y)) return;
      collector.recordPointerDelta(x - before.x, y - before.y, event.timeStamp, user.madeWith(event));
    };
    listen("pointerdown", move);
    listen("pointermove", move);
    // A finger was lifted, or the mouse left the page. It can come back somewhere else.
    listen<PointerEvent>("pointerout", (event) => {
      if (event.isTrusted && !event.relatedTarget) places.delete(event.pointerId);
    });
  }

  if (events.includes("scroll")) {
    const tops = new WeakMap<Element, number>();
    const scrolled = ({ target, timeStamp }: Event) => {
      const box = target === document ? document.scrollingElement : target;
      if (!(target && box instanceof Element)) return;
      const delta = box.scrollTop - (tops.get(box) ?? 0);
      if (delta === 0) return;
      tops.set(box, box.scrollTop);
      collector.recordScroll(delta, timeStamp, user.scrolledWith(target));
    };
    const known = new WeakSet<Node>();
    /** Scrolling in a web component is seen only from inside it. */
    const explore = (root: Document | ShadowRoot) => {
      const isNew = !known.has(root);
      if (isNew) {
        known.add(root);
        const on = root === document ? window : root;
        listen("scroll", scrolled, on);
        listen("scrollend", ({ target }) => user.stopped(target), on);
      }
      for (const box of root.querySelectorAll("*")) {
        if (isNew && box.scrollTop !== 0) tops.set(box, box.scrollTop);
        if (box.shadowRoot) explore(box.shadowRoot);
      }
    };
    explore(document);
    listen("load", () => explore(document));
    // Components that the page adds later are found when the user gets to them.
    for (const type of ["pointermove", "pointerdown", "wheel", "keydown"]) {
      listen(type, (event) => {
        for (const node of event.composedPath()) {
          if (node instanceof ShadowRoot && !known.has(node)) explore(node);
        }
      });
    }
  }

  // The browser can keep a page while the user visits another one, and show it again.
  listen<PageTransitionEvent>("pageshow", (event) => {
    if (!event.persisted) return;
    collector.recordPrivacyBoundary();
    places.clear();
  });

  return () => {
    if (listeners.signal.aborted) return;
    listeners.abort();
    recording = false;
    // Whatever is recorded later does not follow directly on what was recorded here.
    collector.recordPrivacyBoundary();
  };
}
