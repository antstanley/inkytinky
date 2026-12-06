/**
 * Tiger Style assertion primitives matching Rust `assert!` and exhaustive union matching.
 */

/** Crashes immediately on programmer invariant violation. */
export function invariant(condition: unknown, message: string): asserts condition {
  if (!condition) {
    throw new Error(`Invariant violation: ${message}`);
  }
}

/** Enforces compile-time and runtime exhaustiveness over discriminated unions. */
export function assertNever(value: never): never {
  throw new Error(`Unexpected union variant: ${String(value)}`);
}
