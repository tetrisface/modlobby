/**
 * lavabalance's split for the people seated in a room.
 *
 * The split is lavabalance's own (`./vendor/balancer`): every way to divide
 * the seats into two teams, the one whose win chance is closest to 50:50,
 * new players spread evenly among near-ties. modlobby cannot see parties, so
 * it balances as lavabalance does a room without them.
 *
 * Of the two ways to name the result's teams, the one that moves fewer people
 * is kept: a split that only swaps who is called team 1 is no split.
 */

import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { LavaRoom } from '../../ipc/bindings/LavaRoom'
import {
	type BalancePlayer,
	balanceTeams,
	type LosState,
	teamsWinProb,
} from './vendor/balancer'

/** Someone in a seat, on the ally team the room shows them on. */
export type Seated = { name: string; allyTeam: number }

export type LavaSplit =
	| {
			kind: 'split'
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

function stateOf(member: LavaMember | undefined): LosState | null {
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

	const players: BalancePlayer[] = seated.map((s) => ({
		name: s.name,
		rating: stateOf(byName.get(s.name)),
	}))
	const result = balanceTeams(players)
	const teamA = result.teamA.players.map((p) => p.name)
	const teamB = result.teamB.players.map((p) => p.name)

	const allyOf = new Map(seated.map((s) => [s.name, s.allyTeam]))
	const movesIf = (zero: string[], one: string[]) => [
		...zero.filter((name) => allyOf.get(name) !== 0),
		...one.filter((name) => allyOf.get(name) !== 1),
	]
	const keep = movesIf(teamA, teamB)
	const swap = movesIf(teamB, teamA)
	const swapped = swap.length < keep.length
	const teams: [string[], string[]] = swapped ? [teamB, teamA] : [teamA, teamB]
	const winChance = swapped ? 1 - result.winProbA : result.winProbA

	return {
		kind: 'split',
		teams,
		winChance,
		current: currentChance(seated, byName),
		moved: swapped ? swap : keep,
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
