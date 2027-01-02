import { describe, expect, it } from 'vitest'
import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { LavaModel } from '../../ipc/bindings/LavaModel'
import type { LavaRoom } from '../../ipc/bindings/LavaRoom'
// Made-up lobbies, solved by the study's own Python that fitted and judged the weights.
import reference from './model.reference.json'
import { type LavaSplit, lavaSplit, type Seated } from './split'

const MODEL: LavaModel = reference.model

type Player = {
	name: string
	rating: LavaMember['rating']
	os: number | null
}

const settled = (over: Partial<Player> & { mu?: number }): Player => ({
	name: over.name ?? '',
	rating: over.rating ?? {
		mu: over.mu ?? 30,
		sigma: 4,
		games: 200,
		recent: 0,
	},
	os: 20,
})

const roomOf = (players: Player[], model: LavaModel | null): LavaRoom => ({
	checkedAt: '2026-12-24T21:00:00Z',
	stale: false,
	model,
	members: players.map((p) => ({
		name: p.name,
		standing: p.rating ? 'rated' : 'new',
		rating: p.rating,
	})),
	started: null,
})

/** The first half on ally team 0, the rest on 1. */
const seat = (players: Player[]): Seated[] =>
	players.map((p, i) => ({
		name: p.name,
		allyTeam: i < players.length / 2 ? 0 : 1,
		os: p.os,
	}))

function splitOf(players: Player[], model: LavaModel | null = MODEL) {
	const split: LavaSplit = lavaSplit(roomOf(players, model), seat(players))
	if (split.kind !== 'split') throw new Error(split.reason)
	return split
}

const sixteen = (make: (i: number) => Partial<Player> & { mu?: number }) =>
	Array.from({ length: 16 }, (_, i) => settled({ name: `p${i}`, ...make(i) }))

/** How many of `names` sit on ally team 0. */
const onZero = (split: ReturnType<typeof splitOf>, names: string[]) =>
	split.model!.teams[0].filter((name) => names.includes(name)).length

describe('the split by the published model', () => {
	it.each(reference.lobbies.map((lobby, i) => [i, lobby] as const))(
		'is the studied one for made-up lobby %i',
		(_, lobby) => {
			const split = splitOf(lobby.players)
			const { teams } = split.model!
			const [withP0, chance] = teams[0].includes('p0')
				? [teams[0], split.model!.split]
				: [teams[1], 1 - split.model!.split]
			expect([...withP0].sort()).toEqual([...lobby.withP0].sort())
			expect(chance).toBeCloseTo(lobby.chance, 6)
			expect(split.model!.now).toBeCloseTo(lobby.seatedChance, 6)
		},
	)

	it('shares out who has played lately, which LOS does not see', () => {
		const active = (i: number) => i < 8
		const players = sixteen((i) => ({
			rating: { mu: 30, sigma: 4, games: 200, recent: active(i) ? 30 : 0 },
		}))
		const split = splitOf(players)
		expect(
			onZero(
				split,
				players.slice(0, 8).map((p) => p.name),
			),
		).toBe(4)
		// All sixteen are rated the same, so LOS calls the seats even.
		expect(split.los.now).toBeCloseTo(0.5, 6)
		expect(split.model!.now).toBeGreaterThan(0.9)
	})

	it('does not answer three stars on one side with depth on the other', () => {
		// 3 x 45 + 5 x 20 is the sum of 8 x 29.4: even by LOS as seated.
		const players = sixteen((i) => ({ mu: i < 3 ? 45 : i < 8 ? 20 : 29.375 }))
		const stars = onZero(splitOf(players), ['p0', 'p1', 'p2'])
		expect([1, 2]).toContain(stars)
	})

	it('is the same split once people sit that way', () => {
		const [lobby] = reference.lobbies
		const first = splitOf(lobby!.players)
		const again = lavaSplit(
			roomOf(lobby!.players, MODEL),
			lobby!.players.map((p) => ({
				name: p.name,
				allyTeam: first.model!.teams[0].includes(p.name) ? 0 : 1,
				os: p.os,
			})),
		)
		const sorted = (split: LavaSplit) =>
			split.kind === 'split' && split.model!.teams.map((t) => [...t].sort())
		expect(sorted(again)).toEqual(sorted(first))
	})
})

describe('the model in games of another size', () => {
	/** P(team 1 wins) as seated, `zero` people against the rest. */
	const seated = (players: Player[], zero: number) => {
		const split = lavaSplit(
			roomOf(players, MODEL),
			players.map(({ name, os }, i) => ({
				name,
				allyTeam: i < zero ? 0 : 1,
				os,
			})),
		)
		return split.kind === 'split' ? split.model?.now : undefined
	}

	it('counts a point for √(8 / n) as much', () => {
		const eight = sixteen((i) => ({ mu: i < 4 ? 31 : 30 })).slice(0, 8)
		// (3 x 0.041 + 0.023) x √2 in log-odds.
		expect(seated(eight, 4)).toBeCloseTo(0.551436, 6)
	})

	it('goes by the mean size where the sides are not equal', () => {
		// One more person of mu 30 and OS 20: 0.94 x √(16 / 15) in log-odds.
		const fifteen = sixteen(() => ({})).slice(0, 15)
		expect(seated(fifteen, 7)).toBeCloseTo(0.2747155, 6)
	})

	it.each([
		[12, [6, 6]],
		[15, [7, 8]],
	])('splits %i people into sides as equal as they go', (people, sides) => {
		const players = reference.lobbies[0]!.players.slice(0, people)
		const { teams } = splitOf(players).model!
		expect(teams.map((side) => side.length).sort()).toEqual(sides)
	})

	it('is left out where there are too many ways to split', () => {
		const crowd = Array.from({ length: 18 }, (_, i) =>
			settled({ name: `p${i}` }),
		)
		expect(splitOf(crowd).model).toBeNull()
	})
})

describe('the teams to apply', () => {
	const { players } = reference.lobbies[0]!

	it('are LOS’s, whatever the model would pick', () => {
		const split = splitOf(players)
		expect(split.teams).toEqual(splitOf(players, null).teams)
		expect(split.teams).not.toEqual(split.model!.teams)
	})

	it('come alone where the mirror publishes no model', () => {
		expect(splitOf(players, null).model).toBeNull()
	})
})
