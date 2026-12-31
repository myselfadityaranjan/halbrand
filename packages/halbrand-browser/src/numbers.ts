/** Checks of what callers pass in. No error repeats text, because it could come from a page. */

/**
 * JSON turns NaN and Infinity into null without a word, and arithmetic turns null into 0. So every
 * number is checked where it enters.
 */
export function finite(name: string, value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new RangeError(`${name} must be a finite number (got ${shown(value)})`);
  }
  return value;
}

/** A time in milliseconds, which cannot be negative. */
export function time(name: string, value: unknown): number {
  return within(name, value, 0);
}

/** A distance in either direction. */
export function movement(name: string, value: unknown): number {
  return within(name, value, -Number.MAX_SAFE_INTEGER);
}

/** The limits are those of the Rust core, which would otherwise refuse the whole trial later. */
function within(name: string, value: unknown, lowest: number): number {
  const number = finite(name, value);
  if (number < lowest || number > Number.MAX_SAFE_INTEGER) {
    throw new RangeError(
      `${name} must be from ${lowest} to ${Number.MAX_SAFE_INTEGER} (got ${number})`
    );
  }
  return number;
}

export function wholeFromOne(name: string, value: unknown, highest = Infinity): number {
  if (!Number.isInteger(value) || (value as number) < 1 || (value as number) > highest) {
    const range = highest === Infinity ? "from 1" : `from 1 to ${highest}`;
    throw new RangeError(`${name} must be a whole number ${range} (got ${shown(value)})`);
  }
  return value as number;
}

/** The value if it is a number, and otherwise only what kind of thing it is. */
function shown(value: unknown): string {
  return typeof value === "number" || value === null ? String(value) : typeof value;
}

/** Refuses settings with a misspelled name or in the wrong place, which would have no effect. */
export function checkSettings(of: string, given: unknown, known: readonly string[]): void {
  if (typeof given !== "object" || given === null) {
    throw new TypeError(`the settings of ${of} must be an object with any of: ${known.join(", ")}`);
  }
  if (Object.keys(given).some((name) => !known.includes(name))) {
    throw new Error(`${of} was given an unknown setting; it knows only: ${known.join(", ")}`);
  }
}

/** Writes JSON for the Rust core. A number that JSON cannot hold is an error that names it. */
export function toJson(value: unknown): string {
  return JSON.stringify(value, (name, inner: unknown) =>
    typeof inner === "number" ? finite(/^\w+$/.test(name) ? name : "every number", inner) : inner
  );
}
