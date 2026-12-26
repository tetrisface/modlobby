import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { createRoot, createSignal } from 'solid-js'
import { afterEach, describe, expect, test, vi } from 'vitest'
import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { GameSeatView } from '../../ipc/bindings/GameSeatView'
import type { LavaRoom } from '../../ipc/bindings/LavaRoom'
import type { UserView } from '../../ipc/bindings/UserView'
import { markOf } from '../../lib/lava/display'
import { createLavaRoom, LAVA_REFRESH_MS } from '../../lib/lava/room'
import { type LavaSplit, lavaSplit } from '../../lib/lava/split'
import { PlayerRow, WatcherRow } from '../../components/PlayerRow'
import type { Skill } from '../../lib/skill'
import { LAVABALANCE_BOT, lavaAction, LavaPanel } from './LavaPanel'
import { type RoomModel, RoomProvider } from './model'
import { WatcherCard } from './Watchers'

const member = (name: string, mu: number): LavaMember => ({
	name,
	standing: 'rated',
	rating: { mu, sigma: 4, games: 100, recent: 0 },
})

/** Four players, the two strong ones together on ally team 0. */
const lava: LavaRoom = {
	checkedAt: '2026-12-20T21:00:00Z',
	stale: false,
	model: null,
	members: [member('a', 45), member('b', 44), member('c', 20), member('d', 19)],
	started: null,
}
const stacked = [
	{ name: 'a', allyTeam: 0 },
	{ name: 'b', allyTeam: 0 },
	{ name: 'c', allyTeam: 1 },
	{ name: 'd', allyTeam: 1 },
]

type Fake = {
	boss?: string | null
	autoBalance?: string | null
	me?: string
	running?: boolean
	members?: string[]
	spads?: boolean
	/** Who the running game started with. */
	seats?: GameSeatView[] | null
}

function fakeRoom(over: Fake = {}): RoomModel {
	return {
		caps: { spads: over.spads ?? true, runs: false },
		my: () => ({
			boss: over.boss ?? null,
			autoBalance: over.autoBalance ?? 'off',
			gameRoster: over.running ? { seats: over.seats ?? null } : null,
		}),
		me: () => over.me ?? 'a',
		running: () => (over.running ? { vacated: [] } : null),
		battle: () => ({ members: over.members ?? ['a', 'b', 'c', 'd'] }),
	} as unknown as RoomModel
}

const split = (): LavaSplit => lavaSplit(lava, stacked)

describe('what the balance button does', () => {
	test('a boss applies the split in one line', () => {
		const action = lavaAction(fakeRoom({ boss: 'a' }), split())
		expect(action.kind).toBe('send')
		expect(action.kind === 'send' && action.label).toBe('Apply')
		expect(action.kind === 'send' && action.lines).toHaveLength(1)
		expect(action.kind === 'send' && action.lines[0]).toMatch(/^!fb \(/)
	})

	test('a boss in a self-balancing room turns that off first', () => {
		const action = lavaAction(
			fakeRoom({ boss: 'a', autoBalance: 'on' }),
			split(),
		)
		expect(action.kind === 'send' && action.lines).toEqual([
			'!set autoBalance off',
			expect.stringMatching(/^!fb /),
		])
	})

	test('anyone else calls a vote', () => {
		const action = lavaAction(fakeRoom(), split())
		expect(action.kind === 'send' && action.label).toBe('Call a vote')
		expect(action.kind === 'send' && action.lines[0]).toMatch(/^!cv fb \(/)
	})

	test('nobody but a boss can when the room balances itself', () => {
		expect(
			lavaAction(fakeRoom({ autoBalance: 'advanced' }), split()).kind,
		).toBe('none')
	})

	test('the lavabalance bot bossing the room is left to balance it', () => {
		const action = lavaAction(
			fakeRoom({
				boss: LAVABALANCE_BOT,
				members: ['a', 'b', 'c', 'd', LAVABALANCE_BOT],
			}),
			split(),
		)
		expect(action.kind === 'none' && action.reason).toContain('.balance')
	})

	test('nothing while a game runs, or when nothing would move', () => {
		expect(
			lavaAction(fakeRoom({ boss: 'a', running: true }), split()).kind,
		).toBe('none')
		const settled = split()
		if (settled.kind !== 'split') throw new Error('expected a split')
		const even = lavaSplit(
			lava,
			stacked.map((s) => ({
				...s,
				allyTeam: settled.teams[0].includes(s.name) ? 0 : 1,
			})),
		)
		expect(lavaAction(fakeRoom({ boss: 'a' }), even)).toEqual({
			kind: 'none',
			reason: 'The teams are already the most even split.',
		})
	})

	test('a room that hears nobody gets no button', () => {
		expect(lavaAction(fakeRoom({ spads: false }), split()).kind).toBe('none')
	})
})

describe('the panel', () => {
	const names = Array.from({ length: 16 }, (_, i) => `p${i}`)
	const model = {
		wTop: 0.041,
		wRest: 0.023,
		kAct: 0.1,
		kOs: 0.0125,
		osUnknown: 18.3,
	}
	/** Sixteen equals to LOS; the first eight hold OS 40, and sit on team 1. */
	function panel(
		origin: Skill['origin'],
		published: LavaRoom['model'],
		onTeam1 = 8,
		game: Pick<Fake, 'running' | 'seats'> = {},
		started: LavaRoom['started'] = null,
	) {
		const room = {
			...fakeRoom({ members: names, ...game }),
			users: () =>
				Object.fromEntries(
					names.map((name, i) => [
						name,
						{ battleStatus: { player: true, allyTeam: i < onTeam1 ? 0 : 1 } },
					]),
				),
		} as unknown as RoomModel
		const { container } = render(() => (
			<RoomProvider value={room}>
				<LavaPanel
					lava={{
						...lava,
						model: published,
						members: names.map((name) => member(name, 30)),
						started,
					}}
					skillOf={(name) => ({
						value: names.indexOf(name) < 8 ? 40 : 0,
						origin,
						sigma: 2,
					})}
				/>
			</RoomProvider>
		))
		fireEvent.click(container.querySelector('.lava-open')!)
		return container
	}
	const opened = (...how: Parameters<typeof panel>) =>
		panel(...how).querySelector('.lava-odds')!.textContent
	afterEach(() => {
		cleanup()
		vi.restoreAllMocks()
	})

	test('the teams are copied as one line of names', () => {
		// As a browser reads the selection: every name is a box, so a line.
		vi.spyOn(window, 'getSelection').mockReturnValue({
			toString: () => 'Team 1\np0 (31)\n[x]p1 (–)\n\nTeam 2\np8\np9 (-3)\n',
		} as Selection)
		const setData = vi.fn()
		const who = panel('plugin', model).querySelector('.lava-who')!
		// False is the browser's own copy called off.
		expect(fireEvent.copy(who, { clipboardData: { setData } })).toBe(false)
		expect(setData).toHaveBeenCalledWith(
			'text/plain',
			'Team 1 p0 [x]p1 Team 2 p8 p9',
		)
	})

	test('states the chance by LOS and by the model, told apart by name', () => {
		expect(opened('plugin', model)).toBe(
			'Team 1 wins, current teams → this split: LOS 50.0% → 50.0% · LOS+OS 98.2% → 50.0% · 8 change side',
		)
	})

	test('takes no OpenSkill from a figure guessed from rank', () => {
		expect(opened('rank', model)).toContain('LOS+OS 50.0% → 50.0%')
	})

	test('states LOS alone without a model', () => {
		expect(opened('plugin', null)).toMatch(
			/^Team 1 wins, current teams → this split: LOS 50\.0% → 50\.0% · \d+ change side$/,
		)
	})

	test('says so where the current teams cannot be counted', () => {
		// The model counts eight against eight only; LOS counts nine against seven.
		expect(opened('plugin', model, 9)).toContain('· LOS+OS n/a → 50.0% ·')
		cleanup()
		// Everybody on one side is no two teams to anybody.
		expect(opened('plugin', model, 16)).toContain(
			'Team 1 wins with this split: LOS 50.0% · LOS+OS 50.0% ·',
		)
	})

	describe('while a game runs', () => {
		/** The game's own sixteen: none of them is still in the room. */
		const starters = Array.from({ length: 16 }, (_, i) => `s${i}`)
		const seatsOf = (skill: string | null): GameSeatView[] =>
			starters.map((name, i) => ({
				name,
				allyTeam: i < 8 ? 0 : 1,
				userId: i,
				skill,
			}))
		/** Team 1 started 2 lava mu a head ahead. */
		const start = (members = starters): LavaRoom['started'] => ({
			model,
			members: members.map((name) =>
				member(name, starters.indexOf(name) < 8 ? 32 : 30),
			),
		})
		const lines = (
			seats: GameSeatView[] | null,
			started: LavaRoom['started'],
			onTeam1 = 8,
		) =>
			Array.from(
				panel(
					'plugin',
					model,
					onTeam1,
					{ running: true, seats },
					started,
				).querySelectorAll('.lava-odds'),
				(line) => line.textContent,
			)

		test('states the game by who started it, and the next by who sits', () => {
			expect(lines(seatsOf('[20]'), start())).toEqual([
				'This game, as started: Team 1 wins LOS 75.6% · LOS+OS 61.7%',
				'Next game, current teams → this split: Team 1 wins LOS 50.0% → 50.0% · LOS+OS 98.2% → 50.0% · 8 change side',
			])
		})

		test('states the game where no split can be made for the next', () => {
			const { container } = render(() => (
				<RoomProvider
					value={
						{
							...fakeRoom({ running: true, seats: seatsOf('[20]') }),
							users: () => ({}),
						} as unknown as RoomModel
					}
				>
					<LavaPanel
						lava={{ ...lava, started: start() }}
						skillOf={() => null}
					/>
				</RoomProvider>
			))
			fireEvent.click(container.querySelector('.lava-open')!)
			expect(container.querySelector('.lava-split')!.textContent).toBe(
				'This game, as started: Team 1 wins LOS 75.6% · LOS+OS 61.7%Nobody to balance yet.',
			)
		})

		test('says nothing of a game it cannot count', () => {
			const next = [expect.stringMatching(/^Next game, current teams/)]
			// Joined mid-game, the host not heard yet.
			expect(lines(null, null)).toEqual(next)
			cleanup()
			// Somebody whose account nobody named.
			expect(lines(seatsOf('[20]'), start(starters.slice(1)))).toEqual(next)
			cleanup()
			// Somebody who hides their rating.
			const hidden = start()!
			hidden.members[0] = { name: 's0', standing: 'private', rating: null }
			expect(lines(seatsOf('[20]'), hidden)).toEqual(next)
			cleanup()
			// Everybody on one side.
			const together = seatsOf('[20]').map((s) => ({ ...s, allyTeam: 0 }))
			expect(lines(together, start())).toEqual(next)
		})

		test('leaves LOS+OS out where a starter’s OpenSkill is not known', () => {
			expect(lines(seatsOf(null), start())[0]).toBe(
				'This game, as started: Team 1 wins LOS 75.6%',
			)
			cleanup()
			// Known to have none is what the model has a figure for.
			expect(lines(seatsOf('(20)'), start())[0]).toContain('LOS+OS 61.7%')
		})

		test('names the next game where the current teams cannot be counted', () => {
			expect(lines(null, null, 16)).toEqual([
				expect.stringMatching(/^Next game, with this split: Team 1 wins LOS /),
			])
		})
	})
})

const user = (name: string): UserView => ({
	name,
	country: 'SE',
	userId: 1,
	lobbyClient: 'modlobby',
	status: { inGame: false, away: false, rank: 0, moderator: false, bot: false },
	battleStatus: {
		ready: true,
		team: 0,
		allyTeam: 0,
		player: true,
		handicap: 0,
		sync: 'synced',
		side: 0,
	},
	battleId: 1,
})

describe('the mark beside the regular rating', () => {
	afterEach(cleanup)
	const skill = { value: 23.4, origin: 'plugin' as const, sigma: 0.9 }

	test('a lava room shows LOS after the rating', () => {
		const mark = markOf(member('a', 45), lava.checkedAt)
		const { container } = render(() => (
			<PlayerRow user={user('a')} skill={skill} lava={mark} me={false} />
		))
		expect(container.querySelector('.skill-pair .skill')?.textContent).toBe(
			'23',
		)
		expect(container.querySelector('.los')?.textContent).toBe('41')
		expect(container.querySelector('.los')?.getAttribute('title')).toContain(
			'(LOS) 41.0',
		)
	})

	test('a hidden rating shows nothing but keeps the column', () => {
		const { container } = render(() => (
			<WatcherRow user={user('h')} skill={skill} lava={null} me={false} />
		))
		expect(container.querySelector('.skill-pair')).not.toBeNull()
		expect(container.querySelector('.los')).toBeNull()
	})

	test('any other room is drawn as before', () => {
		const { container } = render(() => (
			<PlayerRow user={user('a')} skill={skill} me={false} />
		))
		expect(container.querySelector('.skill-pair')).toBeNull()
		expect(container.querySelector('.skill')?.textContent).toBe('23')
	})

	test('a card names its rating columns once, in a lava room alone', () => {
		const mark = markOf(member('a', 45), lava.checkedAt)
		const [inLava, setInLava] = createSignal(true)
		const { container } = render(() => (
			<WatcherCard
				kind='spectators'
				users={[user('a'), user('b')]}
				count={2}
				spread={false}
				onToggle={() => {}}
				skillOf={() => skill}
				lavaOf={() => (inLava() ? mark : undefined)}
				me={null}
				isFriend={() => false}
				boss={null}
			/>
		))
		expect(container.querySelectorAll('.los[title*="41.0"]')).toHaveLength(2)
		expect(container.querySelectorAll('[href="#stat-volcano"]')).toHaveLength(1)
		setInLava(false)
		expect(container.querySelector('.rating-head')).toBeNull()
	})
})

describe('the room’s ratings', () => {
	test('asked when the room changes and once a minute, newest answer kept', async () => {
		vi.useFakeTimers()
		const ask = vi.fn(async () => lava)
		const [key, setKey] = createSignal('a|b')
		const read = createRoot((dispose) => {
			const lava = createLavaRoom(key, ask)
			return { lava, dispose }
		})
		await vi.waitFor(() => expect(read.lava()).toEqual(lava))
		setKey('a|b|c')
		await Promise.resolve()
		expect(ask).toHaveBeenCalledTimes(2)
		vi.advanceTimersByTime(LAVA_REFRESH_MS)
		expect(ask).toHaveBeenCalledTimes(3)
		read.dispose()
		vi.advanceTimersByTime(LAVA_REFRESH_MS)
		expect(ask).toHaveBeenCalledTimes(3)
		vi.useRealTimers()
	})

	test('a failed ask shows nothing rather than an old room', async () => {
		const ask = vi.fn(async (): Promise<LavaRoom | null> => {
			throw new Error('down')
		})
		const read = createRoot((dispose) => ({
			lava: createLavaRoom(() => 'x', ask),
			dispose,
		}))
		await vi.waitFor(() => expect(ask).toHaveBeenCalled())
		expect(read.lava()).toBeNull()
		read.dispose()
	})
})
