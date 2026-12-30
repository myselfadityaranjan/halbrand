import type { InputMode } from "./types.js";

/** Listens to an event on the window, or on something else. */
export type Listen = <E extends Event>(
  type: string,
  handle: (event: E) => void,
  on?: EventTarget
) => void;

/** Something that the user did to the page. */
export interface Input {
  readonly mode: InputMode;
  /** The element that got it, and everything around that. */
  readonly around: readonly EventTarget[];
  /** Whether a finger or a button is still down. */
  down: boolean;
  /** When it happened, or when the finger or button was lifted. */
  at: number;
}

const POINTERS: Readonly<Record<string, InputMode>> = {
  mouse: "mouse_keyboard",
  touch: "touch",
  pen: "pen",
};
/** A scroll that starts later than this after the last input was not made by the user. */
const SCROLL_FOLLOWS_WITHIN_MS = 500;
/** How long a page may go on scrolling by itself after a finger was lifted. */
const LONGEST_GLIDE_MS = 5000;

export type UserInput = ReturnType<typeof followInput>;

/**
 * Follows what the user does, to tell with what kind of device an event was made. Browsers say it for
 * pointers only. For keys and scrolling it is the most likely answer.
 */
export function followInput(listen: Listen) {
  let pointer: InputMode = "mouse_keyboard";
  let pressed: readonly EventTarget[] = [];
  const nothing = (): Input => ({ mode: "mouse_keyboard", around: [], down: false, at: -Infinity });
  let last = nothing();
  /** What the user has set in motion, until it stops. */
  let glide: { target: EventTarget; input: Input } | null = null;

  function madeWith(event: Event): InputMode {
    if (!event.isTrusted) return "programmatic";
    const { pointerType } = event as PointerEvent;
    if (pointerType) return POINTERS[pointerType] ?? "unknown";
    return event.type === "keydown" ? keyboard(event as KeyboardEvent) : last.mode;
  }

  /** Only a real keyboard says where on it the key is. One on the screen is used with the pointer. */
  function keyboard({ code }: KeyboardEvent): InputMode {
    if (code && code !== "Unidentified") return "mouse_keyboard";
    return pointer === "pen" ? "unknown" : pointer;
  }

  /** With what the user scrolled this, or `programmatic` if a script did. */
  function scrolledWith(target: EventTarget): InputMode {
    const age = (input: Input) => (input.down ? 0 : performance.now() - input.at);
    if (last.around.includes(target) && age(last) <= SCROLL_FOLLOWS_WITHIN_MS) {
      glide = { target, input: last };
    }
    if (glide?.target !== target || age(glide.input) > LONGEST_GLIDE_MS) return "programmatic";
    return glide.input.mode;
  }

  const listenToUser = <E extends Event>(type: string, handle: (event: E) => void) =>
    listen<E>(type, (event) => event.isTrusted && handle(event));
  const goOn = (down: boolean) => {
    if (last.down) last.at = performance.now();
    last.down = down;
  };
  const begin = (mode: InputMode, around: readonly EventTarget[], down = false) => {
    goOn(false);
    last = { mode, around, down, at: performance.now() };
  };

  listenToUser("pointerdown", (event) => {
    pointer = madeWith(event);
    pressed = event.composedPath();
    begin(pointer, pressed, true);
  });
  listenToUser("wheel", (event) => {
    pointer = "mouse_keyboard";
    begin(pointer, event.composedPath());
  });
  listenToUser("keydown", (event) => {
    if (!(event instanceof KeyboardEvent)) return;
    // Keys scroll what has the focus, or else what was clicked last.
    begin(madeWith(event), [...event.composedPath(), ...pressed]);
  });
  for (const type of ["pointermove", "pointerup"]) {
    listenToUser<PointerEvent>(type, (event) => {
      pointer = madeWith(event);
      goOn(event.buttons > 0);
    });
  }
  // While something is dragged or a menu is open, the page does not get the release of the button.
  for (const type of ["drop", "dragend", "contextmenu"]) listenToUser(type, () => goOn(false));
  // When a finger starts to scroll, its pointer is cancelled, but the finger is still there.
  const lifted = (event: TouchEvent) => {
    if (event.isTrusted) goOn(event.touches.length > 0);
  };
  const listenForLift = (on?: EventTarget) => {
    for (const type of ["touchend", "touchcancel"]) listen(type, lifted, on);
  };
  listenForLift();
  // If the page takes out what the finger touched, only that still hears of the finger.
  listenToUser("touchstart", (event) => listenForLift(event.composedPath()[0]));
  // Nobody tells a hidden page what is released, and it can be shown again much later.
  listen("visibilitychange", () => {
    last = nothing();
    glide = null;
  });

  return {
    madeWith,
    scrolledWith,
    /** Call this when something has stopped scrolling. */
    stopped(target: EventTarget | null) {
      if (target === glide?.target) glide = null;
    },
    lastInput: () => last,
  };
}
