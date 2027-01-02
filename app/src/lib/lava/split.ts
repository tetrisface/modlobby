/**
 * The most even split for the people seated in a room.
 *
 * The split is lavabalance's own (`./vendor/balancer`): every way to divide
 * the seats into two teams, the one whose win chance is closest to 50:50, new
 * players spread evenly among near-ties. modlobby cannot see parties, so it
 * balances as lavabalance does a room without them. Teams that LOS has within
 * a point of even as seated stay as they are.
 *
 * The mirror's model (`./model`) picks teams of its own beside that, and only
 * their win chance is stated. They are not the ones to apply: teams it made
 * even say nothing about whether it is right, and its test on new games is not
 * done.
 *
 * Of the two ways to name the result's teams, the one that moves fewer people
 * is kept: a split that only swaps who is called team 1 is no split.
 */

import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { LavaModel } from '../../ipc/bindings/LavaModel'
import type { LavaRoom } from '../../ipc/bindings/LavaRoom'
import type { LavaStart } from '../../ipc/bindings/LavaStart'
import { evenSplit, modelChance, strengthOf } from './model'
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
			/** The mirror's model on the teams it would pick, where it has any. */
			model: (Odds & { teams: [string[], string[]] }) | null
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

	return { kind: 'split', ...bestSplits(room, seated) }
}

/** The most people the model tries every split of: more would hold the page up. */
const MODEL_SEATS = 16

/** The best split by LOS, and how even it and the model's own best one are. */
function bestSplits({ members, model }: LavaStart, seated: Seated[]) {
	const byName = new Map(members.map((m) => [m.name, m]))
	const ratingOf = (name: string) => stateOf(byName.get(name))
	const los = losJudge(ratingOf)
	const now = seatedTeams(seated)
	const { teams, moved } = placed(
		evenEnough(now, los) ?? halvesByLos(seated, ratingOf),
		seated,
	)
	const byModel = (model: LavaModel) => {
		const { teams } = placed(halvesByModel(seated, ratingOf, model), seated)
		const judge = modelJudge(seated, ratingOf, model)
		return { teams, ...oddsOf(judge, teams, now) }
	}

	return {
		teams,
		los: oddsOf(los, teams, now),
		model: model && seated.length <= MODEL_SEATS ? byModel(model) : null,
		moved,
	}
}

/** Two halves as ally teams 0 and 1, whichever way moves fewer, and who moves. */
function placed([a, b]: Teams, seated: Seated[]) {
	const allyOf = new Map(seated.map((s) => [s.name, s.allyTeam]))
	const moves = ([zero, one]: Teams) => [
		...zero.filter((name) => allyOf.get(name) !== 0),
		...one.filter((name) => allyOf.get(name) !== 1),
	]
	const keep: Teams = [a, b]
	const swap: Teams = [b, a]
	const teams = moves(swap).length < moves(keep).length ? swap : keep
	return { teams, moved: moves(teams) }
}

/**
 * P(ally team 0 wins) for the running game, by the ratings it started with: on
 * its own teams and on the best split of the same people. `null` where those
 * are not two teams of known people.
 */
export function startedOdds(
	{ members, model }: LavaStart,
	seated: Seated[],
): { los: Odds; model: Odds | null } | null {
	const byName = new Map(members.map((m) => [m.name, m]))
	const known = seated.every(({ name }) =>
		['rated', 'new'].includes(byName.get(name)?.standing ?? ''),
	)
	if (!seatedTeams(seated) || !known) return null
	const rated = seated.every(({ os }) => os !== undefined)
	return bestSplits({ members, model: rated ? model : null }, seated)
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

/** How far from 50:50 is not worth moving people for. */
const EVEN_ENOUGH = 0.01

/** `teams`, where the sides are as equal as they go and `judge` has them even. */
function evenEnough(teams: Teams | null, judge: Judge): Teams | null {
	if (!teams || Math.abs(teams[0].length - teams[1].length) > 1) return null
	return Math.abs(judge(...teams) - 0.5) <= EVEN_ENOUGH ? teams : null
}

/** The teams as seated, where the room is two teams, ally 0 and ally 1. */
function seatedTeams(seated: Seated[]): Teams | null {
	const on = (ally: number) =>
		seated.filter((s) => s.allyTeam === ally).map((s) => s.name)
	const [zero, one] = [on(0), on(1)]
	const two = zero.length > 0 && one.length > 0
	return two && zero.length + one.length === seated.length ? [zero, one] : null
}
