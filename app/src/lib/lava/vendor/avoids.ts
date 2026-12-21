// Vendored from lavabalance src/avoids.ts (commit 34c1f50, MIT, see
// ./LICENSE): only what the balancer imports. Avoid lists themselves live on
// lavabalance; modlobby passes none.

/** A pair to keep on opposite teams. */
export interface AvoidPair {
  a: string;
  b: string;
}

/** The comparison key for a lobby name: trimmed and lowercased. */
export function avoidKey(raw: string): string {
  return raw.trim().toLowerCase();
}
