import type { BrowserSessionCollector } from "./collector.js";
import type { Listen, UserInput } from "./input.js";

/** Records scrolling up and down, of the page and of every part of it, until the signal comes. */
export function recordScrolling(
  collector: BrowserSessionCollector,
  user: UserInput,
  listen: Listen,
  signal: AbortSignal
): void {
  /** Where everything that is not at its top was last. */
  const tops = new Map<Element, number>();
  /** How far this has moved since the last look at it. */
  const moved = (box: Element): number => {
    const top = box.scrollTop;
    const before = tops.get(box) ?? 0;
    if (top === 0) tops.delete(box);
    else tops.set(box, top);
    return top - before;
  };

  const scrolled = ({ target, timeStamp }: Event) => {
    const box = target === document ? document.scrollingElement : target;
    if (!(target && box instanceof Element)) return;
    const delta = moved(box);
    if (delta !== 0) collector.recordScroll(delta, timeStamp, user.scrolledWith(target));
  };

  // What the page takes out and puts back is at its top again, and no event says so.
  const removals = new MutationObserver((changes) => {
    const removed = changes.flatMap((change) => [...change.removedNodes]);
    for (const box of tops.keys()) if (isInside(box, removed)) moved(box);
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
      listen("scrollend", ({ target }) => user.stopped(target), on);
      removals.observe(root, { childList: true, subtree: true });
    }
    for (const box of root.querySelectorAll("*")) {
      if (isNew) moved(box);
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

/** Whether an element is in one of these nodes, also if it is in a web component there. */
function isInside(box: Element, nodes: readonly Node[]): boolean {
  if (nodes.some((node) => node.contains(box))) return true;
  const root = box.getRootNode();
  return root instanceof ShadowRoot && isInside(root.host, nodes);
}
