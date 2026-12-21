// Vendored from lavabalance src/los/losGames.ts (commit 34c1f50, MIT, see
// ./LICENSE): only the two displayed-rating functions. The rating fold is
// lavabalance's to run, not ours.

import { rookieHandicap } from "./lava";

/** Displayed LOS — same as BAR's shown OS: max(mu − sigma, 0). */
export function losOf(mu: number, sigma: number): number {
  return Math.max(mu - sigma, 0);
}

/**
 * The LOS every page, API answer and bot message SHOWS: losOf over the
 * rookie-handicapped μ, i.e. max(μ − rookieHandicap(games) − σ, 0), where
 * `games` is the number of rated lava games behind this μ/σ (the state after a
 * player's game N has games = N). Equal to losOf once a player is past the
 * handicap window.
 */
export function shownLosOf(mu: number, sigma: number, games: number): number {
  return losOf(mu - rookieHandicap(games), sigma);
}
