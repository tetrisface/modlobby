// Vendored from lavabalance src/lavaos/openskill.ts (commit 34c1f50, MIT, see
// ./LICENSE): only the constants and the normal CDF the balancer needs. The
// rating update (`rate`) is lavabalance's to run, not ours.
//
// Port of BAR's OpenSkill rating, faithful to the code Teiserver actually runs:
//   github.com/beyond-all-reason/openskill.ex        (PlackettLuce model)
//   teiserver lib/teiserver/game/libs/match_rating_lib.ex  (how matches feed it)
//   teiserver lib/teiserver/battle/libs/balance_lib.ex     (displayed values)

export interface Rating {
  mu: number;
  sigma: number;
}

export const MU = 25;
export const Z = 3;
export const SIGMA = MU / Z; // 8.333...
export const BETA = SIGMA / 2; // 4.1666...

/** Standard normal CDF via the Numerical-Recipes erfc approximation
 * (|error| < 1.2e-7 — well below display precision). */
export function phiMajor(x: number): number {
  const z = Math.abs(x) / Math.SQRT2;
  const t = 1 / (1 + 0.5 * z);
  const erfc =
    t *
    Math.exp(
      -z * z -
        1.26551223 +
        t *
          (1.00002368 +
            t *
              (0.37409196 +
                t *
                  (0.09678418 +
                    t *
                      (-0.18628806 +
                        t *
                          (0.27886807 +
                            t *
                              (-1.13520398 +
                                t * (1.48851587 + t * (-0.82215223 + t * 0.17087277)))))))),
    );
  const cdf = 1 - erfc / 2;
  return x >= 0 ? cdf : 1 - cdf;
}
