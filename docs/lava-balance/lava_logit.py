"""lava-logit-1: who wins an 8v8 lava game, and how to split sixteen players evenly.

    python lava_logit.py check                 the worked example: a port should give the same answers
    python lava_logit.py fetch  games.jsonl    download lavabalance's public game feed (about 70 requests, one a second)
    python lava_logit.py fit    games.jsonl    refit the constants and score every model on games it had not seen

Needs Python 3.10+ and numpy. Add `--until 2026-12-25` to `fit` to use the same games as the write-up.
The ratings, the feed and the idea of a per-map rating are lavabalance's: https://github.com/mabn/lavabalance
"""

from __future__ import annotations

import argparse
import json
import math
import sys
import time
import urllib.parse
import urllib.request
from collections import defaultdict, deque
from datetime import datetime, timezone
from itertools import combinations
from pathlib import Path

import numpy as np

# ---------------------------------------------------------------- the model

W_TOP, W_REST, K_ACT, K_OS = 0.041, 0.023, 0.10, 0.0125
OS_UNKNOWN = 18.3  # counted for a player whose OpenSkill is not known
NEW_PLAYER = {'mu': 25.0, 'sigma': 25 / 3, 'games': 0, 'recent': 0}  # never played a rated lava game


def effective_mu(mu: float, games: int) -> float:
    """lavabalance's newcomer handicap: a new player's rating is not trusted yet."""
    return mu - (13 * math.exp(-games / 25) if games < 35 else 0)


def ingredients(team: list[dict]) -> tuple[float, float, float]:
    """What a side brings: mu of its three best, mu of the other five, and activity with OpenSkill."""
    mu = sorted((effective_mu(p['mu'], p['games']) for p in team), reverse=True)
    form = sum(K_ACT * math.log(1 + p['recent']) + K_OS * (OS_UNKNOWN if p['os'] is None else p['os']) for p in team)
    return sum(mu[:3]), sum(mu[3:]), form


def seat(document: dict, user_id: int, os: float | None) -> dict:
    """A player from the published ratings document. OpenSkill is not in it: the lobby server knows that."""
    if user_id not in document['ids']:
        return {**NEW_PLAYER, 'os': os}
    row = document['ids'].index(user_id)
    return {'mu': document['mu'][row], 'sigma': document['sigma'][row], 'games': document['games'][row], 'recent': document['games7d'][row], 'os': os}


def logistic(x: float) -> float:
    return 1 / (1 + math.exp(-x))


def win_chance(a: list[dict], b: list[dict]) -> float:
    """The chance that side a beats side b, by lava-logit-1."""
    (top_a, rest_a, form_a), (top_b, rest_b, form_b) = ingredients(a), ingredients(b)
    return logistic(W_TOP * (top_a - top_b) + W_REST * (rest_a - rest_b) + form_a - form_b)


def los_chance(a: list[dict], b: list[dict]) -> float:
    """The same by lavabalance's rating alone (its los-4 formula)."""
    gap = sum(effective_mu(p['mu'], p['games']) for p in a) - sum(effective_mu(p['mu'], p['games']) for p in b)
    spread = math.sqrt(sum((25 / 6) ** 2 + p['sigma'] ** 2 for p in a + b))
    return 0.5 * (1 + math.erf(gap / spread / math.sqrt(2)))


def unevenness(a: list[dict], b: list[dict]) -> float:
    """How far a split is from even: the worst of rating, top three, activity with OpenSkill, and the total."""
    (top_a, _, form_a), (top_b, _, form_b) = ingredients(a), ingredients(b)
    parts = (los_chance(a, b), logistic((W_TOP - W_REST) * (top_a - top_b)), logistic(form_a - form_b), win_chance(a, b))
    return max(abs(p - 0.5) for p in parts)


def best_split(players: list[dict]) -> tuple[list[dict], list[dict]]:
    """Try all 6,435 splits. Of those within 2 points of the best, take the one that spreads newcomers evenest."""
    scored = []
    for mates in combinations(range(1, 16), 7):
        side = {0, *mates}
        a = [p for i, p in enumerate(players) if i in side]
        b = [p for i, p in enumerate(players) if i not in side]
        newcomers = abs(sum(p['games'] < 10 for p in a) - sum(p['games'] < 10 for p in b))
        scored.append((unevenness(a, b), newcomers, a, b))
    best = min(s[0] for s in scored)
    near = [s for s in scored if s[0] <= best + 0.02]
    _, _, a, b = min(near, key=lambda s: (s[1], s[0]))
    return a, b


# Sixteen made-up players: name, mu, sigma, rated lava games, of those in the past 7 days, OpenSkill.
EXAMPLE = [
    ('p0', 25.0, 8.333, 0, 0, 12.13),
    ('p1', 28.1, 6.932, 56, 6, 13.42),
    ('p2', 23.429, 7.67, 14, 0, -0.73),
    ('p3', 33.028, 4.357, 3, 3, 21.59),
    ('p4', 29.5, 3.641, 19, 7, 18.94),
    ('p5', 25.833, 6.348, 23, 23, None),
    ('p6', 32.396, 7.938, 2, 2, 10.74),
    ('p7', 38.947, 5.703, 216, 23, 22.14),
    ('p8', 40.056, 3.839, 96, 3, 12.25),
    ('p9', 30.801, 5.135, 80, 16, 11.55),
    ('p10', 25.519, 5.663, 3, 3, 35.79),
    ('p11', 26.558, 4.732, 7, 1, 17.39),
    ('p12', 17.221, 6.942, 4, 4, 23.16),
    ('p13', 20.63, 6.715, 9, 9, 35.0),
    ('p14', 25.417, 5.967, 105, 10, 21.49),
    ('p15', 18.066, 6.217, 129, 3, 24.5),
]


def check() -> None:
    players = [dict(zip(('name', 'mu', 'sigma', 'games', 'recent', 'os'), row)) for row in EXAMPLE]
    first, second = players[:8], players[8:]
    print(f'as listed, first eight against the rest: {win_chance(first, second):.6f} (by LOS alone {los_chance(first, second):.6f})')
    a, b = best_split(players)
    print('best split:', ' '.join(p['name'] for p in a), 'against', ' '.join(p['name'] for p in b))
    print(f'chance after it: {win_chance(a, b):.6f} (by LOS alone {los_chance(a, b):.6f})')


# ---------------------------------------------------------------- the data

FEED = 'https://lavabalance.fogofwar.dev/api/games'


def fetch(path: Path) -> None:
    """Newest first, back to the first game already in the file. One request a second: it is a hobby server."""
    held = {json.loads(line)['id'] for line in path.open()} if path.exists() else set()
    fresh, query, reached = [], {'limit': '100'}, False
    while query and not reached:
        request = urllib.request.Request(f'{FEED}?{urllib.parse.urlencode(query)}', headers={'User-Agent': 'lava-logit-replication/1'})
        with urllib.request.urlopen(request, timeout=60) as response:
            page = json.load(response)
        for game in page['games']:
            reached = reached or game['id'] in held
            if game['id'] not in held:
                fresh.append(keep(game))
        cursor = page.get('next')
        query = {'limit': '100', 'afterTime': cursor['afterTime'], 'afterId': cursor['afterId']} if cursor else None
        print(f'\r{len(fresh)} new games', end='', file=sys.stderr)
        time.sleep(1)
    with path.open('a') as out:
        out.writelines(json.dumps(game, separators=(',', ':')) + '\n' for game in reversed(fresh))
    print(f'\n{len(held) + len(fresh)} games in {path}', file=sys.stderr)


def keep(game: dict) -> dict:
    """Only what the model needs. Names are dropped here."""
    seat = ('userId', 'muBefore', 'sigmaBefore', 'gameNumber', 'barSkill')
    kept = {key: game.get(key) for key in ('id', 'startTime', 'winnerTeam', 'ignored', 'predictedWin')}
    return {**kept, 'teams': [[{key: p.get(key) for key in seat} for p in team] for team in game['teams']]}


def load(path: Path, until: str | None) -> dict[str, np.ndarray]:
    """One row a game, everything as it stood when the game began. Seat columns are [game, side, seat]."""
    games = [json.loads(line) for line in path.open()]
    games = [g for g in games if not g['ignored'] and g['predictedWin'] and (until is None or g['startTime'] < until)]
    games.sort(key=lambda g: (g['startTime'], g['id']))
    week = defaultdict(deque)
    rows = []
    for game in games:
        start = datetime.fromisoformat(game['startTime'].replace('Z', '+00:00')).timestamp()
        recent = []
        for p in game['teams'][0] + game['teams'][1]:
            played = week[p['userId']]
            while played and played[0] < start - 7 * 86400:
                played.popleft()
            recent.append(len(played))
            played.append(start)
        seats = game['teams'][0] + game['teams'][1]
        # A hidden profile has no rating in the feed, so its games cannot be scored. They still count as activity.
        if any(p['muBefore'] is None for p in seats) or game['winnerTeam'] not in (0, 1) or any(len(t) != 8 for t in game['teams']):
            continue
        prior = [p['gameNumber'] - 1 for p in seats]
        mu = [effective_mu(p['muBefore'], n) for p, n in zip(seats, prior)]
        os = [OS_UNKNOWN if p['barSkill'] is None else p['barSkill'] for p in seats]
        rows.append((start, mu, [p['sigmaBefore'] for p in seats], prior, np.log1p(recent), os, game['predictedWin'][0], game['winnerTeam'] == 0))
    print(f'{len(games)} rated games, {len(rows)} of them with every rating public')
    names = ('start', 'mu', 'sigma', 'prior', 'activity', 'os', 'los', 'won')
    data = {name: np.array(column, dtype=float) for name, column in zip(names, zip(*rows))}
    return {k: v.reshape(-1, 2, 8) if v.ndim == 2 else v for k, v in data.items()}


# ---------------------------------------------------------------- fitting and scoring


def gaps(d: dict[str, np.ndarray]) -> dict[str, np.ndarray]:
    """Side 0 minus side 1 in every ingredient."""
    ranked = -np.sort(-d['mu'], axis=2)
    sums = {
        'mu': d['mu'].sum(2), 'over': np.maximum(d['mu'] - 30, 0).sum(2), 'top': ranked[:, :, :3].sum(2), 'rest': ranked[:, :, 3:].sum(2),
        'activity': d['activity'].sum(2), 'os': d['os'].sum(2),
    }  # fmt: skip
    return {name: s[:, 0] - s[:, 1] for name, s in sums.items()}


def sigmoid(z: np.ndarray) -> np.ndarray:
    return 1 / (1 + np.exp(-z))


def fit(x: np.ndarray, won: np.ndarray) -> np.ndarray:
    """Logistic regression without intercept (swapping the sides must swap the chance), by Newton's method."""
    w = np.zeros(x.shape[1])
    for _ in range(30):
        p = sigmoid(x @ w)
        w = w + np.linalg.solve((x * (p * (1 - p))[:, None]).T @ x + 1e-9 * np.eye(len(w)), x.T @ (won - p))
    return w


def errors(x: np.ndarray, won: np.ndarray, w: np.ndarray, day: np.ndarray) -> np.ndarray:
    """Standard errors that treat a day, not a game, as the unit: games of one evening share players."""
    p = sigmoid(x @ w)
    bread = np.linalg.inv((x * (p * (1 - p))[:, None]).T @ x)
    _, index = np.unique(day, return_inverse=True)
    meat = np.zeros((index.max() + 1, x.shape[1]))
    np.add.at(meat, index, x * (won - p)[:, None])
    return np.sqrt(np.diag(bread @ meat.T @ meat @ bread))


def walk_forward(x: np.ndarray, d: dict[str, np.ndarray]) -> np.ndarray:
    """Each week from 1 March is forecast by a fit on the games before it, from 1 February on."""
    p = np.full(len(x), np.nan)
    for week in np.arange(ts('2026-03-01'), d['start'].max() + 1, 7 * 86400):
        now = (d['start'] >= week) & (d['start'] < week + 7 * 86400)
        past = (d['start'] >= ts('2026-02-01')) & (d['start'] < week)
        if now.any():
            p[now] = sigmoid(x[now] @ fit(x[past], d['won'][past]))
    return p


def ts(day: str) -> float:
    return datetime.fromisoformat(day).replace(tzinfo=timezone.utc).timestamp()


def log_loss(p: np.ndarray, won: np.ndarray) -> np.ndarray:
    p = np.clip(p, 1e-9, 1 - 1e-9)
    return -np.log(np.where(won == 1, p, 1 - p))


def mean_ci(values: np.ndarray, day: np.ndarray) -> tuple[float, float, float]:
    """The mean with a 95% interval, days as the unit."""
    _, index = np.unique(day, return_inverse=True)
    spread = 1.96 * math.sqrt((np.bincount(index, values - values.mean()) ** 2).sum()) / len(values)
    return values.mean(), values.mean() - spread, values.mean() + spread


def report(path: Path, until: str | None, out: Path | None) -> None:
    d = load(path, until)
    g, won, day = gaps(d), d['won'], d['start'] // 86400
    models = {
        'LOS as served': None,
        'LOS mu, refitted': ['mu'],
        '+ OpenSkill': ['mu', 'os'],
        '+ activity': ['mu', 'activity'],
        '+ both': ['mu', 'activity', 'os'],
        '+ top three (lava-logit-1)': ['top', 'rest', 'activity', 'os'],
        '+ flatter above 30': ['top', 'rest', 'activity', 'os', 'over'],
    }
    chosen = '+ top three (lava-logit-1)'
    forecasts = {name: d['los'] if cols is None else walk_forward(np.column_stack([g[c] for c in cols]), d) for name, cols in models.items()}
    scored = d['start'] >= ts('2026-03-01')
    bot = d['start'] >= ts('2026-09-04')
    even = np.abs(d['los'] - 0.5) <= 0.05
    base = log_loss(d['los'], won)
    coin = math.log(2)
    print(f'\nForecasts of games not yet seen: {scored.sum()} since 1 March, {bot.sum()} since the bot began on 4 September,')
    print(f'{(bot & even).sum()} of those called 45-55% by LOS ("even"). Intervals are 95%.')
    print('"Before bot": favourites that won in all lobbies from 1 March to 3 September, which no lava rating had evened out.')
    print('Log loss is against LOS, lower is better. "Over a coin" is the share of a coin flip\'s log loss removed since 4 September.\n')
    print(f'{"model":28s} {"favourite won, even games":26s} {"before bot":11s} {"over a coin":12s} {"log loss, 4 September on":26s} log loss, 1 March on')
    result = {'games': {'march': int(scored.sum()), 'bot': int(bot.sum()), 'even': int((bot & even).sum())}, 'ladder': [], 'calibration': [], 'counts': []}
    for name, p in forecasts.items():
        better = log_loss(p, won) - base
        hit = ((p >= 0.5) == (won == 1)).astype(float)
        cells = [mean_ci(better[scored], day[scored]), mean_ci(better[bot], day[bot]), mean_ci(hit[bot & even], day[bot & even])]
        text = [f'{m:+.4f} [{lo:+.4f}, {hi:+.4f}]' for m, lo, hi in cells[:2]]
        before = hit[scored & ~bot].mean()
        skill = 1 - log_loss(p, won)[bot].mean() / coin
        won_even = f'{cells[2][0]:.1%} [{cells[2][1]:.1%}, {cells[2][2]:.1%}]'
        print(f'{name:28s} {won_even:26s} {before:<11.1%} {skill:<12.1%} {text[1]:26s} {text[0]}')
        result['ladder'].append({'name': name, 'all': cells[0], 'bot': cells[1], 'even': cells[2], 'before': before, 'skill': skill})

    print('\nWhen a model gives its favourite X%, how often does that side win? (number of games)')
    wide, fine = (0.5, 0.6, 0.7, 0.8, 0.9, 1.01), (0.5, 0.55, 0.6, 0.65, 0.7, 0.75, 1.01)
    for title, name, games, edges in (
        ('LOS, all since 1 March', 'LOS as served', scored, wide),
        ('model, all since 1 March', chosen, scored, wide),
        ('model, "even" games', chosen, bot & even, fine),
    ):
        p = forecasts[name]
        sure, hit = np.maximum(p, 1 - p), ((p >= 0.5) == (won == 1)).astype(float)
        points = []
        for low, high in zip(edges, edges[1:]):
            here = games & (sure >= low) & (sure < high)
            points.append((sure[here].mean(), *mean_ci(hit[here], day[here]), int(here.sum())))
        print(f'{title:28s} ' + '  '.join(f'{said:.0%} -> {m:.0%} ({n})' for said, m, _, _, n in points))
        result['calibration'].append({'name': title, 'points': points})

    print('\nNo model at all: in "even" games, how often did the side with more of it win?')
    for name, column in (('OpenSkill', 'os'), ('activity', 'activity')):
        hit = ((g[column] > 0) == (won == 1)).astype(float)
        for era, first, last in (('4 September to 31 October', '2026-09-04', '2026-11-01'), ('from 1 November', '2026-11-01', '2100-01-01')):
            m = even & (d['start'] >= ts(first)) & (d['start'] < ts(last)) & (g[column] != 0)
            mean, low, high = mean_ci(hit[m], day[m])
            print(f'{name:12s} {era:28s} {mean:.1%} [{low:.1%}, {high:.1%}] of {m.sum()}')
            result['counts'].append({'name': name, 'era': era, 'won': (mean, low, high), 'games': int(m.sum())})

    x = np.column_stack([g[c] for c in models[chosen]])
    print('\nConstants, fitted on all games since 1 February')
    result['constants'] = {}
    for era, m in (('all', d['start'] >= ts('2026-02-01')), ('before the bot', (d['start'] >= ts('2026-02-01')) & ~bot), ('since the bot', bot)):
        w = fit(x[m], won[m])
        se = errors(x[m], won[m], w, day[m])
        print(f'{era:28s} ' + '   '.join(f'{n} {a:.4f} ±{s:.4f}' for n, a, s in zip(('wTop', 'wRest', 'kAct', 'kOs'), w, se)))
        result['constants'][era] = [w.tolist(), se.tolist()]

    result['splits'] = splits(d, x, bot)
    if out:
        out.write_text(json.dumps(result, indent=1, default=float))


def splits(d: dict[str, np.ndarray], x: np.ndarray, bot: np.ndarray) -> list[dict]:
    """For every game since the bot began, the split each rule would pick, judged by constants fitted on the other era."""
    since = d['start'] >= ts('2026-02-01')
    chooser, judge = fit(x[since & ~bot], d['won'][since & ~bot]), fit(x[bot], d['won'][bot])
    side = np.zeros((6435, 16), dtype=bool)
    side[:, 0] = True
    for row, mates in enumerate(combinations(range(1, 16), 7)):
        side[row, list(mates)] = True
    sign = np.where(side, 1.0, -1.0)
    cdf = np.vectorize(lambda z: 0.5 * (1 + math.erf(z / math.sqrt(2))), otypes=[float])
    off = {'as played': [], 'even by LOS (lavabalance)': [], 'even by every ingredient (lava-logit-1)': []}
    for g in np.flatnonzero(bot):
        mu, sigma, prior, act, os = (d[k][g].reshape(16) for k in ('mu', 'sigma', 'prior', 'activity', 'os'))
        order = np.argsort(-mu, kind='stable')
        ranked = side[:, order]
        top = (ranked & (np.cumsum(ranked, 1) <= 3)) @ mu[order] - (~ranked & (np.cumsum(~ranked, 1) <= 3)) @ mu[order]
        total = sign @ mu
        z = np.column_stack([top, total - top, sign @ act, sign @ os])
        by_los = np.abs(cdf(total / math.sqrt(16 * (25 / 6) ** 2 + (sigma**2).sum())) - 0.5)
        parts = [(chooser[0] - chooser[1]) * top, z[:, 2:] @ chooser[2:], z @ chooser]
        by_model = np.maximum.reduce([by_los, *(np.abs(sigmoid(part) - 0.5) for part in parts)])
        newcomers = np.abs(sign @ (prior < 10))
        judged = np.abs(sigmoid(z @ judge) - 0.5)
        for name, uneven in (('as played', None), ('even by LOS (lavabalance)', by_los), ('even by every ingredient (lava-logit-1)', by_model)):
            pick = 0
            if uneven is not None:
                near = uneven <= uneven.min() + 0.02
                pick = int(np.where(near & (newcomers == newcomers[near].min()), uneven, np.inf).argmin())
            off[name].append((judged[pick], by_los[pick]))
    print(f'\nThe same lobbies split three ways: {int(bot.sum())} games since 4 September, judged by constants fitted on that period')
    table = []
    for name, values in off.items():
        judged, by_los = np.array(values).T
        table.append({'name': name, 'favourite': 0.5 + judged.mean(), 'lopsided': (judged > 0.1).mean(), 'by_los': 0.5 + by_los.mean()})
        print(f'{name:42s} mean favourite {0.5 + judged.mean():.1%}   60:40 or worse {(judged > 0.1).mean():.0%}   by LOS {0.5 + by_los.mean():.1%}')
    return table


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('command', choices=('check', 'fetch', 'fit'))
    parser.add_argument('path', type=Path, nargs='?', default=Path('games.jsonl'))
    parser.add_argument('--until', help='leave out games from this day on, such as 2026-12-25')
    parser.add_argument('--json', type=Path, help='also write the results of `fit` to this file')
    options = parser.parse_args()
    if options.command == 'check':
        check()
    elif options.command == 'fetch':
        fetch(options.path)
    else:
        report(options.path, options.until, options.json)
