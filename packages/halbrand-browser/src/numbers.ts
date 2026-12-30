/**
 * JSON turns NaN and Infinity into null without a word, and arithmetic turns null into 0. So every
 * number is checked where it enters.
 */
export function finite(name: string, value: number): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new RangeError(`${name} must be a finite number (got ${String(value)})`);
  }
  return value;
}

/** A time in milliseconds, which cannot be negative. */
export function time(name: string, value: number): number {
  return within(name, value, 0);
}

/** A distance in either direction. */
export function movement(name: string, value: number): number {
  return within(name, value, -Number.MAX_SAFE_INTEGER);
}

/** The limits are those of the Rust core, which would otherwise refuse the whole trial later. */
function within(name: string, value: number, lowest: number): number {
  if (finite(name, value) < lowest || value > Number.MAX_SAFE_INTEGER) {
    throw new RangeError(
      `${name} must be from ${lowest} to ${Number.MAX_SAFE_INTEGER} (got ${value})`
    );
  }
  return value;
}

/** Writes JSON for the Rust core. A number that JSON cannot hold is an error that names it. */
export function toJson(value: unknown): string {
  return JSON.stringify(value, (name, inner: unknown) =>
    typeof inner === "number" ? finite(name, inner) : inner
  );
}
