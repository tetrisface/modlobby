/**
 * The model the mirror publishes: a win chance, and the even split by it.
 *
 * LOS alone misses three things that tell who wins a lava game: a side's three
 * best count for more than the rest, whoever played lately wins more, and the
 * regular OpenSkill still says something. A side's strength in log-odds:
 *
 *     wTop * mu of its three best  +  wRest * mu of the other five
 *       + kAct * ln(1 + lava games in the past 7 days)  +  kOs * OpenSkill
 *
 * The split makes LOS, the three best, activity with OpenSkill, and the total
 * each even, not the total alone. That is what keeps a split fair when the
 * weights are off: a weight only matters where its ingredient is uneven.
 *
 * The weights are fitted on 8 against 8. Each person brings luck of their own,
 * which grows with the square root of a side and a gap does not, so for n
 * against n every weight counts for √(8 / n) as much. BAR's own games from
 * 2 against 2 to 8 against 8 follow that.
 */

import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { LavaModel } from '../../ipc/bindings/LavaModel'
import {
	ROOKIE_SPLIT_GAMES,
	ROOKIE_SPLIT_TOLERANCE,
	UNRATED_STATE,
} from './vendor/balancer'
import { losEffectiveRating, predictWinFromSums } from './vendor/lava'

/** The size of a side the weights are fitted on. */
const SIDE = 8
/** How many of a side's best carry the greater weight. */
const TOP = 3

/** One person, as the model counts them. */
export type Strength = {
	/** lavabalance's mu, less its newcomer handicap. */
	mu: number
	variance: number
	/** What activity and OpenSkill add, in log-odds. */
	form: number
	newcomer: boolean
}

/** `os` is the OpenSkill the room shows, `null` where it shows none. */
export function strengthOf(
	rating: LavaMember['rating'],
	os: number | null,
	model: LavaModel,
): Strength {
	const { mu, sigma, games, recent } = rating ?? { ...UNRATED_STATE, recent: 0 }
	return {
		mu: losEffectiveRating({ mu, sigma }, games).mu,
		variance: sigma * sigma,
		form: model.kAct * Math.log1p(recent) + model.kOs * (os ?? model.osUnknown),
		newcomer: games < ROOKIE_SPLIT_GAMES,
	}
}

const chance = (logOdds: number) => 1 / (1 + Math.exp(-logOdds))
const uneven = (logOdds: number) => Math.abs(chance(logOdds) - 0.5)

/** A side's sums. Its members come strongest first. */
function sumOf(side: Strength[]) {
	const sum = { top: 0, rest: 0, form: 0, variance: 0, newcomers: 0 }
	side.forEach((one, place) => {
		if (place < TOP) sum.top += one.mu
		else sum.rest += one.mu
		sum.form += one.form
		sum.variance += one.variance
		if (one.newcomer) sum.newcomers += 1
	})
	return sum
}

/** Both sides against each other: the chance, and how far from even it all is. */
function compare(a: Strength[], b: Strength[], model: LavaModel) {
	const [x, y] = [sumOf(a), sumOf(b)]
	const scale = Math.sqrt((2 * SIDE) / (a.length + b.length))
	const top = scale * (x.top - y.top)
	const rest = scale * (x.rest - y.rest)
	const form = scale * (x.form - y.form)
	const total = model.wTop * top + model.wRest * rest + form
	const los = predictWinFromSums(
		{ mu: x.top + x.rest, variance: x.variance, players: a.length },
		{ mu: y.top + y.rest, variance: y.variance, players: b.length },
	)
	return {
		chance: chance(total),
		worst: Math.max(
			Math.abs(los - 0.5),
			uneven((model.wTop - model.wRest) * top),
			uneven(form),
			uneven(total),
		),
		newcomerGap: Math.abs(x.newcomers - y.newcomers),
	}
}

const strongestFirst = (side: Strength[]) =>
	[...side].sort((a, b) => b.mu - a.mu)

/** P(side a wins). */
export function modelChance(
	a: Strength[],
	b: Strength[],
	model: LavaModel,
): number {
	return compare(strongestFirst(a), strongestFirst(b), model).chance
}

function bitsIn(mask: number): number {
	let count = 0
	for (let left = mask; left; left &= left - 1) count += 1
	return count
}

/** Every way to pick the first person's side, once each, as bits. */
const halvesOf = (people: number) =>
	Array.from(
		{ length: 1 << (people - 1) },
		(_, bits) => (bits << 1) | 1,
	).filter((mask) => Math.abs(2 * bitsIn(mask) - people) < 2)

/**
 * The most even split into sides as equal as they go. Among splits within
 * lavabalance's tolerance of the best, its own tie-break: newcomers spread
 * most evenly.
 */
export function evenSplit<T extends Strength>(
	people: T[],
	model: LavaModel,
): { a: T[]; b: T[]; chance: number } {
	const ranked = [...people].sort((a, b) => b.mu - a.mu)
	const splits = halvesOf(people.length).map((mask) => {
		const a = ranked.filter((_, i) => mask & (1 << i))
		const b = ranked.filter((_, i) => !(mask & (1 << i)))
		return { a, b, ...compare(a, b, model) }
	})
	const best = Math.min(...splits.map((split) => split.worst))
	return splits
		.filter((split) => split.worst <= best + ROOKIE_SPLIT_TOLERANCE)
		.reduce((kept, split) =>
			split.newcomerGap < kept.newcomerGap ||
			(split.newcomerGap === kept.newcomerGap && split.worst < kept.worst)
				? split
				: kept,
		)
}
