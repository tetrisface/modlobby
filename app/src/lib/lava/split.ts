/**
 * The most even split for the people seated in a room.
 *
 * With eight against eight and a model from the mirror, it evens out more than
 * LOS (`./model`). Otherwise the split is lavabalance's own
 * (`./vendor/balancer`): every way to divide the seats into two teams, the one
 * whose win chance is closest to 50:50, new players spread evenly among
 * near-ties. modlobby cannot see parties, so it balances as lavabalance does a
 * room without them.
 *
 * Of the two ways to name the result's teams, the one that moves fewer people
 * is kept: a split that only swaps who is called team 1 is no split.
 */

import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { LavaModel } from '../../ipc/bindings/LavaModel'
import type { LavaRoom } from '../../ipc/bindings/LavaRoom'
import type { LavaStart } from '../../ipc/bindings/LavaStart'
import { evenSplit, modelChance, SIDE, strengthOf } from './model'
import {
	type BalancePlayer,
	balanceTeams,
	teamsWinProb,
} from './vendor/balancer'

/**
 * Someone in a seat, on the ally team the room shows them on. `os` is the
 * OpenSkill the room shows for them: `null` where it shows none, absent where
 * we cannot tell.
 */
export type Seated = { name: string; allyTeam: number; os?: number | null }

/** P(ally team 0 wins), by one way of counting. */
export type Odds = {
	/** After the split. */
	split: number
	/** As seated now, or `null` where the seats are not two teams it can count. */
	now: number | null
}

export type LavaSplit =
	| {
			kind: 'split'
			/** Names for ally team 0, then ally team 1. */
			teams: [string[], string[]]
			los: Odds
			/** By the mirror's model, which then made the split. */
			model: Odds | null
			/** Who changes side. */
			moved: string[]
	  }
	| { kind: 'blocked'; reason: string }

function stateOf(member: LavaMember | undefined): LavaMember['rating'] {
	if (member?.standing !== 'rated' || !member.rating) return null
	return member.rating
}

export function lavaSplit(room: LavaRoom, seated: Seated[]): LavaSplit {
	if (room.stale) {
		return {
			kind: 'blocked',
			reason:
				'The lavabalance ratings here are hours old, so a split would be a guess.',
		}
	}
	if (seated.length < 2) {
		return { kind: 'blocked', reason: 'Nobody to balance yet.' }
	}
	const byName = new Map(room.members.map((m) => [m.name, m]))
	if (seated.some((s) => byName.get(s.name)?.standing === 'private')) {
		// Nobody is named: which player hides their rating is theirs to say.
		return {
			kind: 'blocked',
			reason:
				'Somebody seated hides their lavabalance rating, so no split would be fair.',
		}
	}

	const ratingOf = (name: string) => stateOf(byName.get(name))
	const model = seated.length === 2 * SIDE ? room.model : null
	const [teamA, teamB] = model
		? halvesByModel(seated, ratingOf, model)
		: halvesByLos(seated, ratingOf)

	const allyOf = new Map(seated.map((s) => [s.name, s.allyTeam]))
	const movesIf = (zero: string[], one: string[]) => [
		...zero.filter((name) => allyOf.get(name) !== 0),
		...one.filter((name) => allyOf.get(name) !== 1),
	]
	const keep = movesIf(teamA, teamB)
	const swap = movesIf(teamB, teamA)
	const swapped = swap.length < keep.length
	const teams: [string[], string[]] = swapped ? [teamB, teamA] : [teamA, teamB]
	const now = seatedTeams(seated)
	const full = now?.every((side) => side.length === SIDE) ? now : null

	return {
		kind: 'split',
		teams,
		los: oddsOf(losJudge(ratingOf), teams, now),
		model: model && oddsOf(modelJudge(seated, ratingOf, model), teams, full),
		moved: swapped ? swap : keep,
	}
}

/**
 * P(ally team 0 wins) for the running game, by the teams and the ratings it
 * started with. `null` where those are not two teams of known people.
 */
export function startedOdds(
	{ members, model }: LavaStart,
	seated: Seated[],
): { los: number; model: number | null } | null {
	const byName = new Map(members.map((m) => [m.name, m]))
	const teams = seatedTeams(seated)
	const known = seated.every(({ name }) =>
		['rated', 'new'].includes(byName.get(name)?.standing ?? ''),
	)
	if (!teams || !known) return null
	const ratingOf = (name: string) => stateOf(byName.get(name))
	const full = teams.every((side) => side.length === SIDE)
	const rated = seated.every(({ os }) => os !== undefined)
	return {
		los: losJudge(ratingOf)(...teams),
		model:
			model && full && rated
				? modelJudge(seated, ratingOf, model)(...teams)
				: null,
	}
}

type Teams = [string[], string[]]
type RatingOf = (name: string) => LavaMember['rating']
/** P(the first side wins), from the names on both. */
type Judge = (zero: string[], one: string[]) => number

const oddsOf = (judge: Judge, split: Teams, now: Teams | null): Odds => ({
	split: judge(...split),
	now: now && judge(...now),
})

const losJudge =
	(ratingOf: RatingOf): Judge =>
	(zero, one) =>
		teamsWinProb(zero.map(ratingOf), one.map(ratingOf))

function modelJudge(
	seated: Seated[],
	ratingOf: RatingOf,
	model: LavaModel,
): Judge {
	const people = strengthsOf(seated, ratingOf, model)
	const side = (names: string[]) => people.filter((p) => names.includes(p.name))
	return (zero, one) => modelChance(side(zero), side(one), model)
}

const strengthsOf = (seated: Seated[], ratingOf: RatingOf, model: LavaModel) =>
	seated.map(({ name, os }) => ({
		name,
		...strengthOf(ratingOf(name), os ?? null, model),
	}))

function halvesByModel(
	seated: Seated[],
	ratingOf: RatingOf,
	model: LavaModel,
): Teams {
	const { a, b } = evenSplit(strengthsOf(seated, ratingOf, model), model)
	return [a.map((p) => p.name), b.map((p) => p.name)]
}

function halvesByLos(seated: Seated[], ratingOf: RatingOf): Teams {
	const players: BalancePlayer[] = seated.map(({ name }) => ({
		name,
		rating: ratingOf(name),
	}))
	const { teamA, teamB } = balanceTeams(players)
	return [teamA.players.map((p) => p.name), teamB.players.map((p) => p.name)]
}

/** The teams as seated, where the room is two teams, ally 0 and ally 1. */
function seatedTeams(seated: Seated[]): Teams | null {
	const on = (ally: number) =>
		seated.filter((s) => s.allyTeam === ally).map((s) => s.name)
	const [zero, one] = [on(0), on(1)]
	const two = zero.length > 0 && one.length > 0
	return two && zero.length + one.length === seated.length ? [zero, one] : null
}
