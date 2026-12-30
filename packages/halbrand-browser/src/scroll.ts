import type { BrowserSessionCollector } from "./collector.js";
import type { Listen, UserInput } from "./input.js";
import { distanceSince, lookAt, type Place } from "./place.js";

/** Records scrolling up and down, of the page and of every part of it, until the signal comes. */
export function recordScrolling(
  collector: BrowserSessionCollector,
  user: UserInput,
  listen: Listen,
  signal: AbortSignal
): void {
  /** Everything that has scrolled, or was not at its top when it was found. */
  const places = new Map<Element, Place>();
  const remember = (box: Element, step?: number) => {
    if (box.isConnected) places.set(box, lookAt(box, step, places.get(box)));
    else places.delete(box);
  };

  /** How far the wheel was turned since something scrolled. */
  let turned = 0;
  listen<WheelEvent>("wheel", ({ deltaY }) => (turned = deltaY));

  const scrolled = ({ target, timeStamp }: Event) => {
    const box = boxOf(target);
    if (!(target && box)) return;
    const before = places.get(box);
    const delta = before ? distanceSince(before, box, before.step || turned) : box.scrollTop;
    remember(box, delta);
    if (delta === 0) return;
    turned = 0;
    collector.recordScroll(delta, timeStamp, user.scrolledWith(target));
  };

  const stopped = ({ target }: Event) => {
    user.stopped(target);
    const box = boxOf(target);
    const place = box && places.get(box);
    if (place) place.step = 0;
  };

  // What the page takes out and puts back is at its top again, and no event says so.
  const removals = new MutationObserver((changes) => {
    const removed = changes.flatMap((change) => [...change.removedNodes]);
    for (const box of places.keys()) if (isInside(box, removed)) remember(box);
  });
  signal.addEventListener("abort", () => removals.disconnect());

  const known = new WeakSet<Node>();
  /** Scrolling in a web component is seen only from inside it. */
  const explore = (root: Document | ShadowRoot) => {
    const isNew = !known.has(root);
    if (isNew) {
      known.add(root);
      const on = root === document ? window : root;
      listen("scroll", scrolled, on);
      listen("scrollend", stopped, on);
      removals.observe(root, { childList: true, subtree: true });
    }
    for (const box of root.querySelectorAll("*")) {
      if (isNew && box.scrollTop !== 0) remember(box);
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

/** What scrolls when an event says that this does. */
function boxOf(target: EventTarget | null): Element | null {
  if (target === document) return document.scrollingElement;
  return target instanceof Element ? target : null;
}

/** Whether an element is in one of these nodes, also if it is in a web component there. */
function isInside(box: Element, nodes: readonly Node[]): boolean {
  if (nodes.some((node) => node.contains(box))) return true;
  const root = box.getRootNode();
  return root instanceof ShadowRoot && isInside(root.host, nodes);
}
