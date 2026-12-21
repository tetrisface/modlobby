// Vendored from lavabalance src/lavaos/lava.ts (commit 34c1f50, MIT, see
// ./LICENSE): the rookie handicap and the win predictor, which together are
// contract `los-4` (crates/lava CONTRACT). The lava-game classifier lives in
// crates/lava/src/detect.rs; the eligibility rules are lavabalance's alone.
// Changes: `predictWin` reads its sums with `!` for noUncheckedIndexedAccess.

import { BETA, phiMajor, type Rating } from "./openskill";

/**
 * Rookie handicap: players in their first lava games perform well below the
 * rating the model assumes for them, and lava skill is uncorrelated with BAR
 * OS and BAR rank (hours played), so no seed helps. A flat lower starting mu
 * can NOT express this — OpenSkill is invariant under shifting every
 * player's mu equally — so instead a player's mu is temporarily discounted,
 * relative to the pool, wherever team strength is computed (rate() inputs
 * and predictWin) while they are new. The handicap is display- and
 * storage-invisible: the stored mu stays the undiscounted estimate.
 *
 * The curve: ROOKIE_MU_HANDICAP_START · e^(−priorGames / ROOKIE_MU_HANDICAP_DECAY)
 * for the first ROOKIE_MU_HANDICAP_GAMES games, then 0. 13 mu in a player's
 * first game, ~11.1 in their fifth, ~9.1 in their tenth, ~6.1 in their
 * twentieth, ~3.3 in their thirty-fifth.
 */
export const ROOKIE_MU_HANDICAP_START = 13;
export const ROOKIE_MU_HANDICAP_DECAY = 25;
export const ROOKIE_MU_HANDICAP_GAMES = 35;

export function rookieHandicap(priorGames: number): number {
  if (!(priorGames >= 0) || priorGames >= ROOKIE_MU_HANDICAP_GAMES) return 0;
  return ROOKIE_MU_HANDICAP_START * Math.exp(-priorGames / ROOKIE_MU_HANDICAP_DECAY);
}

/** The rating to feed into rate()/predictWin() for a player with this many
 * prior rated lava games. */
export function losEffectiveRating(r: Rating, priorGames: number): Rating {
  return { mu: r.mu - rookieHandicap(priorGames), sigma: r.sigma };
}

/** One team's summed effective rating: Σμ, Σσ² and how many players made it. */
export interface TeamSum {
  mu: number;
  variance: number;
  players: number;
}

/**
 * P(team a beats team b) — the LOS win predictor, from the two teams' sums.
 * `predictWin` below is the member-list form; the balancer calls this one
 * with group sums, so it must only ever consume the sums plus the player
 * count. See `predictWin` for what differs from the library and why.
 */
export function predictWinFromSums(a: TeamSum, b: TeamSum): number {
  return phiMajor(
    (a.mu - b.mu) / Math.sqrt((a.players + b.players) * BETA * BETA + a.variance + b.variance),
  );
}

/**
 * Win probability per team, in team order, over member ratings (already
 * rookie-handicapped by the caller). Two teams: [P(a), 1−P(a)]. More teams:
 * the library's pairwise average. This is THE win chance LOS shows and
 * balances with.
 *
 * Not the library's formula: openskill's predict_win adds β² once per TEAM;
 * this adds it once per PLAYER, (|a|+|b|)·β² = 16β² for an 8v8, which is
 * what independent per-player performance noise implies and calibrates far
 * better on 8v8 lava games (slope 0.93 against 0.80).
 */
export function predictWin(teams: Rating[][]): number[] {
  const sums: TeamSum[] = teams.map((t) => ({
    mu: t.reduce((s, r) => s + r.mu, 0),
    variance: t.reduce((s, r) => s + r.sigma * r.sigma, 0),
    players: t.length,
  }));
  const n = sums.length;
  const pairs = (n * (n - 1)) / 2;
  return sums.map((a, i) => {
    let sum = 0;
    for (let q = 0; q < n; q++) if (q !== i) sum += predictWinFromSums(a, sums[q]!);
    return sum / pairs;
  });
}
