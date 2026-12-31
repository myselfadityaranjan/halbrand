/** How far down in a part to look for something. In one place there can be a gap between two rows. */
const LOOK_AT = [1 / 2, 1 / 3, 2 / 3];

/** What was seen of a part of the page when it scrolled last. */
export interface Place {
  readonly top: number;
  readonly height: number;
  readonly atEnd: boolean;
  /** Something in view, and how far below the upper edge it was. */
  readonly seen: { readonly element: WeakRef<Element>; readonly y: number } | null;
  /** How far the part moved then, or 0 once it has stopped. */
  step: number;
}

export function lookAt(box: Element, step = 0, before?: Place): Place {
  const { scrollTop: top, scrollHeight: height, clientHeight } = box;
  const atEnd = top + clientHeight >= height - 1;
  return { top, height, atEnd, seen: inView(box, before?.seen?.element.deref()), step };
}

/**
 * How far a part has scrolled since then, without what only keeps its content in place. If something
 * is added above, the browser or the page scrolls by its height, and the user goes on seeing the same.
 *
 * `expected` is about how far the user scrolls at this moment, or 0 if they do not.
 */
export function distanceSince(before: Place, box: Element, expected: number): number {
  const delta = box.scrollTop - before.top;
  const growth = box.scrollHeight - before.height;
  if (growth === 0 || wasAddedBelow(box, before, delta)) return delta;
  const rest = delta - growth;
  // Browsers round the height.
  if (expected === 0) return Math.abs(rest) <= 1 ? 0 : delta;
  return Math.abs(rest - expected) < Math.abs(delta - expected) ? rest : delta;
}

/** Then what is in view has moved as far as the scrollbar. */
function wasAddedBelow(box: Element, { seen, atEnd }: Place, delta: number): boolean {
  const element = seen?.element.deref();
  // Without anything to go by: a page that adds something at the end usually follows it.
  if (!seen || !element?.isConnected) return atEnd;
  return Math.abs(seen.y - yOf(element, box) - delta) <= 1;
}

/** Something that begins in view. Finding it is slow on a long page, so it is kept while it is there. */
function inView(box: Element, known?: Element): Place["seen"] {
  const begins = (element: Element | null | undefined) => {
    const y = element?.isConnected ? yOf(element, box) : -1;
    return element && y >= 0 && y < box.clientHeight ? { element: new WeakRef(element), y } : null;
  };
  let seen = begins(known);
  for (const part of LOOK_AT) seen ??= begins(elementAt(box, part));
  return seen;
}

function elementAt(box: Element, part: number): Element | null {
  const x = isPage(box) ? 0 : box.getBoundingClientRect().left;
  const root = box.getRootNode() as Document | ShadowRoot;
  return root.elementFromPoint(x + box.clientWidth / 2, upperEdge(box) + box.clientHeight * part);
}

const isPage = (box: Element) => box === document.scrollingElement;
const upperEdge = (box: Element) => (isPage(box) ? 0 : box.getBoundingClientRect().top);
const yOf = (element: Element, box: Element) =>
  element.getBoundingClientRect().top - upperEdge(box);
