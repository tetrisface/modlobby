import type { BattleStages } from '../../ipc/bindings/BattleStages'
import type { FootageProgress } from '../../ipc/bindings/FootageProgress'

/**
 * How long each stage takes, in seconds. Measured on the owner's PC in
 * December 2026: another PC differs, so a stage under way is held to its own
 * speed instead.
 */
const SPEED = {
	/** A search plays the whole battle, in this part of its length, */
	search: 1 / 4,
	/** and in this much more of that for each engine that searches beside it. */
	beside: 1 / 4,
	/** A film run plays it again to reach its shots, */
	reach: 9 / 40,
	/** and then takes this long for each. */
	shot: 20,
}
/** The most shots a battle gets, while the searches have not said how many. */
const shotsOf = (place: number) => (place === 0 ? 5 : 1)

/** The work heard of on a battle. */
export type Working = FootageProgress & {
	/** How long it has gone on, in seconds. */
	since: number
	/** The battle's shots that were here when it began. */
	had: number
	/** How much of it was done when it was first heard of, from 0 to 1. */
	from: number
}

/** One of a battle's two stages. */
export type BattleStage = {
	state: 'waits' | 'busy' | 'done' | 'failed'
	/** How much of it is done, from 0 to 1. */
	share: number
	/** How long the rest takes, in seconds. */
	left: number
}

const DONE: BattleStage = { state: 'done', share: 1, left: 0 }
const FAILED: BattleStage = { state: 'failed', share: 0, left: 0 }

/** `kept` and `whole` are seconds of work: what is here, and what is to do. */
const waits = (kept: number, whole: number): BattleStage => ({
	state: 'waits',
	share: kept > 0 ? kept / (kept + whole) : 0,
	left: whole,
})

/**
 * The same with `made` of the `whole` done since `work` began, `before` of it
 * unheard of.
 */
function busy(
	work: Working,
	kept: number,
	made: number,
	whole: number,
	before: number,
): BattleStage {
	const rest = 1 - made / whole
	// By what was measured at first, and more and more by its own speed.
	const since = made > 0 ? before + work.since : 0
	return {
		state: 'busy',
		share: (kept + made) / (kept + whole),
		left: rest * (since + rest * whole),
	}
}

/**
 * Both stages of the battle at `place` in the film, `seconds` long. `work` is
 * what is being done on it now, and `searching` how many engines search side by
 * side.
 */
export function stagesOf(
	place: number,
	seconds: number,
	{ searched, planned, filmed }: BattleStages,
	work?: Working,
	searching = 1,
): { search: BattleStage; film: BattleStage } {
	const ended = work?.share === 1
	const missing = Math.max(0, (planned ?? shotsOf(place)) - filmed)
	const reach = SPEED.reach * seconds
	const rest = missing > 0 ? reach + SPEED.shot * missing : 0
	const film = waits(SPEED.shot * filmed, rest)
	if (!searched) {
		if (ended) return { search: FAILED, film: FAILED }
		const slower = 1 + SPEED.beside * (searching - 1)
		const search = SPEED.search * slower * seconds
		const made = work?.work === 'searching' ? search * work.share : 0
		return {
			search: work
				? busy(work, 0, made, search, search * work.from)
				: waits(0, search),
			film,
		}
	}
	// With a search that failed nobody says how many shots there are to be.
	const over = planned === null ? ended && work.work === 'filming' : !missing
	if (over) return { search: DONE, film: DONE }
	if (!work || work.work === 'searching') return { search: DONE, film }
	if (ended)
		return { search: DONE, film: { ...film, state: 'failed', left: 0 } }
	const shots = SPEED.shot * (filmed - work.had)
	const reached = work.work === 'filming' ? reach * work.share : 0
	return {
		search: DONE,
		film: busy(
			work,
			SPEED.shot * work.had,
			shots + reached,
			shots + reach + SPEED.shot * missing,
			reach * work.from,
		),
	}
}

/**
 * How long all of it takes from here, in seconds. `engines` search side by
 * side, each going on with the next battle when it is done with one. The films
 * are made after that, one by one.
 */
export function timeLeft(
	battles: readonly { search: BattleStage; film: BattleStage }[],
	engines: number,
): number {
	const searches = battles.map(({ search }) => search)
	const under = searches.filter(({ state }) => state === 'busy')
	const next = searches.filter(({ state }) => state !== 'busy')
	/** When each engine is free, the first of them first. */
	const free = [...under, ...next].reduce(
		([first = 0, ...others], { left }) =>
			[...others, first + left].sort((a, b) => a - b),
		Array<number>(engines).fill(0),
	)
	const films = battles.reduce((seconds, { film }) => seconds + film.left, 0)
	return Math.max(...free) + films
}

/** How much of all of it is done, from 0 to 1. A longer battle is more of it. */
export function doneOf(
	battles: readonly {
		seconds: number
		search: BattleStage
		film: BattleStage
	}[],
): number {
	const all = battles.reduce((sum, { seconds }) => sum + 2 * seconds, 0)
	const done = battles.reduce(
		(sum, { seconds, search, film }) =>
			sum + seconds * (search.share + film.share),
		0,
	)
	return all > 0 ? done / all : 0
}

const QUARTERS = ['', '¼', '½', '¾']

/** A length of time as a person would say it: "about 1½ hours". */
export function about(seconds: number): string {
	const minutes = 5 * Math.round(seconds / 300)
	if (minutes <= 5) return 'a few minutes'
	if (minutes < 60) return `about ${minutes} minutes`
	const quarters = Math.round(seconds / 900)
	if (quarters === 4) return 'about an hour'
	return `about ${Math.floor(quarters / 4)}${QUARTERS[quarters % 4]} hours`
}
