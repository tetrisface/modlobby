import { describe, expect, it } from 'vitest'
import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { LavaRoom } from '../../ipc/bindings/LavaRoom'
import { BATTLE_LINE_LIMIT, commandSafe, forceLine } from './command'
import { isUnrated } from '../skill'
import { losOf, losStrength, losText, losTitle, teamLos } from './display'
import { lavaSplit, type Seated } from './split'
import { balanceTeams, UNRATED_LOS } from './vendor/balancer'

const rated = (
	name: string,
	mu: number,
	sigma = 4,
	games = 100,
): LavaMember => ({
	name,
	standing: 'rated',
	rating: { mu, sigma, games, recent: 0 },
})
const fresh = (name: string): LavaMember => ({
	name,
	standing: 'new',
	rating: null,
})
const hidden = (name: string): LavaMember => ({
	name,
	standing: 'private',
	rating: null,
})

const room = (members: LavaMember[], stale = false): LavaRoom => ({
	checkedAt: '2026-12-20T21:00:00Z',
	stale,
	model: null,
	members,
	started: null,
})

/** Sixteen rated players, the strong ones all seated on ally team 0. */
function stackedLobby(): { room: LavaRoom; seated: Seated[] } {
	const members = Array.from({ length: 16 }, (_, i) =>
		rated(`p${i}`, 15 + i * 2, 3 + (i % 3), 50 + i),
	)
	const seated = members.map((m, i) => ({
		name: m.name,
		allyTeam: i >= 8 ? 0 : 1,
	}))
	return { room: room(members), seated }
}

describe('what a row shows', () => {
	it('is the LOS lavabalance shows, handicap included', () => {
		// 35 lava games: the handicap is over, so LOS is mu - sigma.
		expect(losOf(rated('a', 40, 5, 35))).toBe(35)
		// A tenth game still carries 9.1 of the 13-point handicap.
		expect(losOf(rated('a', 25, 8, 10))).toBeCloseTo(
			25 - 13 * Math.exp(-10 / 25) - 8,
			9,
		)
		expect(losText(rated('a', 40.6, 5, 200))).toBe('(36)')
	})

	it('orders a roster by the figure, a newcomer after every figure, a hidden rating last', () => {
		const strong = losStrength(rated('a', 40, 5, 35))
		expect(strong).toEqual({ value: 35, sigma: null })
		const debut = losStrength(fresh('n'))
		// The roster puts whoever is too uncertain to state after the numbers.
		expect(strong && isUnrated(strong)).toBe(false)
		expect(debut && isUnrated(debut)).toBe(true)
		// And whoever has nothing after them.
		expect(losStrength(hidden('h'))).toBeNull()
		expect(losStrength(undefined)).toBeNull()
	})

	it('marks a newcomer and says nothing of a hidden rating', () => {
		expect(losText(fresh('n'))).toBe('(–)')
		expect(losText(hidden('h'))).toBeNull()
		expect(losText(undefined)).toBeNull()
		expect(losTitle(hidden('h'), '2026-12-20T21:00:00Z')).toBe('')
		expect(losTitle(fresh('n'), '2026-12-20T21:00:00Z')).toContain('newcomer')
		expect(losTitle(rated('a', 40, 5, 1), '2026-12-20T21:00:00Z')).toContain(
			'1 lava game ·',
		)
	})

	it('averages a team with newcomers counted as lavabalance counts them', () => {
		expect(teamLos([rated('a', 40, 5, 200), fresh('n')])).toBeCloseTo(
			(35 + UNRATED_LOS) / 2,
			9,
		)
		expect(teamLos([rated('a', 40, 5, 200), hidden('h')])).toBeNull()
		expect(teamLos([fresh('n'), undefined])).toBeNull()
	})
})

describe('the split', () => {
	it('is the vendored balancer’s, named so that the fewest people move', () => {
		const { room: lava, seated } = stackedLobby()
		const split = lavaSplit(lava, seated)
		if (split.kind !== 'split') throw new Error(split.reason)
		const direct = balanceTeams(
			seated.map((s) => {
				const m = lava.members.find((x) => x.name === s.name)!
				return { name: s.name, rating: m.rating }
			}),
		)
		const sides = [split.teams[0], split.teams[1]].map((t) => [...t].sort())
		const theirs = [direct.teamA, direct.teamB].map((t) =>
			t.players.map((p) => p.name).sort(),
		)
		expect(sides.sort()).toEqual(theirs.sort())
		expect(Math.abs(split.los.split - 0.5)).toBeLessThan(0.02)
		expect(split.los.now).toBeGreaterThan(0.9)
		const stay = split.teams[0].filter(
			(n) => seated.find((s) => s.name === n)!.allyTeam === 0,
		)
		expect(split.moved.length).toBe(
			16 -
				stay.length -
				split.teams[1].filter(
					(n) => seated.find((s) => s.name === n)!.allyTeam === 1,
				).length,
		)
		expect(split.moved.length).toBeLessThanOrEqual(8)
	})

	it('moves nobody in a room that is already the best split', () => {
		const { room: lava, seated } = stackedLobby()
		const first = lavaSplit(lava, seated)
		if (first.kind !== 'split') throw new Error(first.reason)
		const settled = seated.map((s) => ({
			name: s.name,
			allyTeam: first.teams[0].includes(s.name) ? 0 : 1,
		}))
		const again = lavaSplit(lava, settled)
		expect(again.kind === 'split' && again.moved).toEqual([])
	})

	/** Ally team 0 against 1, by the lava mu of who sits there. */
	const facing = (zero: number[], one: number[]) => {
		const members = [...zero, ...one].map((mu, i) => rated(`p${i}`, mu))
		const split = lavaSplit(
			room(members),
			members.map((m, i) => ({
				name: m.name,
				allyTeam: i < zero.length ? 0 : 1,
			})),
		)
		if (split.kind !== 'split') throw new Error(split.reason)
		return split
	}

	it('leaves teams alone that LOS has within a point of even', () => {
		// 50.9% as seated; the other way round p1 and p3 it is 49.8%.
		const split = facing([40, 20.15], [39.9, 20])
		expect(split.los.now).toBeCloseTo(0.509, 3)
		expect(split.moved).toEqual([])
		expect(split.los.split).toBe(split.los.now)
	})

	it('moves people for more than a point', () => {
		const split = facing([40, 20.3], [39.9, 20])
		expect(split.los.now).toBeCloseTo(0.514, 3)
		expect(split.moved).toHaveLength(2)
	})

	it('evens out the sides however even LOS has them', () => {
		const split = facing([60], [20, 20, 20])
		expect(split.los.now).toBeCloseTo(0.5, 6)
		expect(split.teams.map((side) => side.length)).toEqual([2, 2])
	})

	it('balances newcomers as debutants', () => {
		const members = [rated('a', 40), rated('b', 20), fresh('c'), fresh('d')]
		const split = lavaSplit(
			room(members),
			members.map((m) => ({ name: m.name, allyTeam: 0 })),
		)
		expect(split.kind).toBe('split')
	})

	it('refuses a room with a hidden rating, without naming whose', () => {
		const members = [
			rated('a', 40),
			hidden('secret'),
			rated('b', 20),
			rated('c', 30),
		]
		const split = lavaSplit(
			room(members),
			members.map((m, i) => ({ name: m.name, allyTeam: i % 2 })),
		)
		expect(split.kind).toBe('blocked')
		expect(split.kind === 'blocked' && split.reason).not.toContain('secret')
	})

	it('refuses old ratings and an empty room', () => {
		expect(lavaSplit(room([], true), []).kind).toBe('blocked')
		expect(
			lavaSplit(room([rated('a', 30)]), [{ name: 'a', allyTeam: 0 }]).kind,
		).toBe('blocked')
	})

	it('has no current chance when someone sits on a third team', () => {
		const members = [
			rated('a', 40),
			rated('b', 20),
			rated('c', 30),
			rated('d', 25),
		]
		const split = lavaSplit(
			room(members),
			members.map((m, i) => ({ name: m.name, allyTeam: i })),
		)
		expect(split.kind === 'split' && split.los.now).toBeNull()
	})
})

describe('the command', () => {
	it('is one !fb line, team 1 first', () => {
		expect(
			forceLine(
				[
					['a', 'b'],
					['c', 'd'],
				],
				false,
			),
		).toEqual({
			kind: 'line',
			line: '!fb (a,b)(c,d)',
		})
		expect(forceLine([['a'], ['c']], true)).toEqual({
			kind: 'line',
			line: '!cv fb (a)(c)',
		})
	})

	it('refuses a name that would change what the command says', () => {
		for (const name of ['a b', 'a,b', 'a)', '(a', 'a+b', '']) {
			expect(commandSafe(name)).toBe(false)
		}
		expect(commandSafe('[TAG]Player_1')).toBe(true)
		expect(forceLine([['a)(b'], ['c']], false).kind).toBe('none')
	})

	it('refuses a line the server would cut', () => {
		const long = (prefix: string) =>
			Array.from({ length: 8 }, (_, i) => `${prefix}${'x'.repeat(12)}${i}`)
		const fits = forceLine([long('a'), long('b')], false)
		expect(fits.kind === 'line' && fits.line.length).toBeLessThanOrEqual(
			BATTLE_LINE_LIMIT,
		)
		const tooLong = (prefix: string) =>
			Array.from({ length: 8 }, (_, i) => `${prefix}${'x'.repeat(20)}${i}`)
		expect(forceLine([tooLong('a'), tooLong('b')], false).kind).toBe('none')
	})
})
