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
import { evenSplit, modelChance, SIDE, strengthOf } from './model'
import {
	type BalancePlayer,
	balanceTeams,
	teamsWinProb,
} from './vendor/balancer'

/**
 * Someone in a seat, on the ally team the room shows them on. `os` is the
 * OpenSkill the room shows for them, absent where it shows none.
 */
export type Seated = { name: string; allyTeam: number; os?: number | null }

export type LavaSplit =
	| {
			kind: 'split'
			/** What was evened out: LOS alone, or all the mirror's model counts. */
			by: 'los' | 'model'
			/** Names for ally team 0, then ally team 1. */
			teams: [string[], string[]]
			/** P(ally team 0 wins) after the split. */
			winChance: number
			/** P(ally team 0 wins) as seated now, where everyone is on 0 or 1. */
			current: number | null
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

	const { by, teamA, teamB, winProbA, current } =
		room.model && seated.length === 2 * SIDE
			? byModel(seated, byName, room.model)
			: byLos(seated, byName)

	const allyOf = new Map(seated.map((s) => [s.name, s.allyTeam]))
	const movesIf = (zero: string[], one: string[]) => [
		...zero.filter((name) => allyOf.get(name) !== 0),
		...one.filter((name) => allyOf.get(name) !== 1),
	]
	const keep = movesIf(teamA, teamB)
	const swap = movesIf(teamB, teamA)
	const swapped = swap.length < keep.length
	const teams: [string[], string[]] = swapped ? [teamB, teamA] : [teamA, teamB]
	const winChance = swapped ? 1 - winProbA : winProbA

	return {
		kind: 'split',
		by,
		teams,
		winChance,
		current,
		moved: swapped ? swap : keep,
	}
}

type Halves = {
	by: 'los' | 'model'
	teamA: string[]
	teamB: string[]
	winProbA: number
	current: number | null
}

function byModel(
	seated: Seated[],
	byName: Map<string, LavaMember>,
	model: LavaModel,
): Halves {
	const people = seated.map((s) => ({
		...s,
		...strengthOf(stateOf(byName.get(s.name)), s.os ?? null, model),
	}))
	const { a, b, chance } = evenSplit(people, model)
	const side = (ally: number) => people.filter((p) => p.allyTeam === ally)
	const full = side(0).length === SIDE && side(1).length === SIDE
	return {
		by: 'model',
		teamA: a.map((p) => p.name),
		teamB: b.map((p) => p.name),
		winProbA: chance,
		current: full ? modelChance(side(0), side(1), model) : null,
	}
}

function byLos(seated: Seated[], byName: Map<string, LavaMember>): Halves {
	const players: BalancePlayer[] = seated.map((s) => ({
		name: s.name,
		rating: stateOf(byName.get(s.name)),
	}))
	const { teamA, teamB, winProbA } = balanceTeams(players)
	return {
		by: 'los',
		teamA: teamA.players.map((p) => p.name),
		teamB: teamB.players.map((p) => p.name),
		winProbA,
		current: currentChance(seated, byName),
	}
}

/** The win chance as seated, where the room is two teams, ally 0 and ally 1. */
function currentChance(
	seated: Seated[],
	byName: Map<string, LavaMember>,
): number | null {
	if (seated.some((s) => s.allyTeam !== 0 && s.allyTeam !== 1)) return null
	const side = (ally: number) =>
		seated
			.filter((s) => s.allyTeam === ally)
			.map((s) => stateOf(byName.get(s.name)))
	const zero = side(0)
	const one = side(1)
	if (zero.length === 0 || one.length === 0) return null
	return teamsWinProb(zero, one)
}
