/**
 * JSON turns NaN, Infinity and undefined into null without a word, and arithmetic turns null into 0.
 * So every number is checked where it enters.
 */
export function finite(name: string, value: number): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new RangeError(`${name} must be a finite number (got ${String(value)})`);
  }
  return value;
}

/** A time in milliseconds, which cannot be negative. */
export function time(name: string, value: number): number {
  if (finite(name, value) < 0 || value > Number.MAX_SAFE_INTEGER) {
    throw new RangeError(`${name} must be from 0 to ${Number.MAX_SAFE_INTEGER} (got ${value})`);
  }
  return value;
}
