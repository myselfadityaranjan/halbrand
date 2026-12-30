import type { BrowserSessionCollector } from "./collector.js";
import { followInput, type Listen, type UserInput } from "./input.js";
import { checkSettings } from "./numbers.js";
import { recordScrolling } from "./scroll.js";

/** What `recordPage` records, by the names that the events get. */
export const PAGE_EVENTS = ["click", "key_press", "pointer_move", "scroll"] as const;

export type PageEvent = (typeof PAGE_EVENTS)[number];

export interface PageSettings {
  /** Which of them to record. All by default. */
  events?: readonly PageEvent[];
}

const ECHO_FOLLOWS_WITHIN_MS = 10;
/** The code of every key that goes to an input method, whichever key it is. */
const TAKEN_BY_INPUT_METHOD = 229;
/** What the mouse does in one of these is hidden from the page around it. */
const FRAMES = "iframe, object, embed";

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
    const isEcho = echoesOfLabels(user);
    listen("click", (event) => {
      if (!isEcho(event)) collector.recordClick(event.timeStamp, user.madeWith(event));
    });
  }

  if (events.includes("key_press")) {
    listen("keydown", (event) => {
      // A browser that fills in a form sends events of another kind, and nobody pressed a key.
      if (!(event instanceof KeyboardEvent)) return;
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
    const forget = (event: PointerEvent) => event.isTrusted && places.delete(event.pointerId);
    const isOnFrame = (event: Event) => (event.composedPath()[0] as Element).matches?.(FRAMES);
    listen("pointerdown", move);
    // The first movement in a frame can reach the page around it, but none after that.
    listen<PointerEvent>("pointermove", (event) => !isOnFrame(event) && move(event));
    listen<PointerEvent>("pointerover", (event) => isOnFrame(event) && forget(event));
    // A finger was lifted, or the mouse left the page. It can come back somewhere else.
    listen<PointerEvent>("pointerout", (event) => !event.relatedTarget && forget(event));
  }

  if (events.includes("scroll")) recordScrolling(collector, user, listen, listeners.signal);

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

/**
 * After a click on a label, the browser itself clicks the field that belongs to it. The function that
 * this returns says whether a click is only such an echo.
 */
function echoesOfLabels(user: UserInput): (click: Event) => boolean {
  /** When the user made a click with this input, or when the label of this field was clicked. */
  const clicked = new WeakMap<object, number>();
  return (click) => {
    const { isTrusted, timeStamp } = click;
    const path = click.composedPath();
    const field = path[0] as EventTarget;
    // A closed web component hides the label. But one input of the user makes one click.
    const cause = isTrusted ? user.lastInput() : field;
    const isEcho = timeStamp - (clicked.get(cause) ?? -Infinity) < ECHO_FOLLOWS_WITHIN_MS;
    clicked.delete(field);
    if (isTrusted) clicked.set(cause, timeStamp);
    const labelled = path.find((node) => node instanceof HTMLLabelElement)?.control;
    if (labelled && labelled !== field) clicked.set(labelled, timeStamp);
    return isEcho;
  };
}
