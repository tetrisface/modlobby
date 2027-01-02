import { cleanup, render } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { reconcile } from 'solid-js/store'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import type { BattleView } from '../ipc/bindings/BattleView'
import type { BotView } from '../ipc/bindings/BotView'
import type { GameRosterView } from '../ipc/bindings/GameRosterView'
import type { Score } from '../ipc/bindings/Score'
import type { SizeScore } from '../ipc/bindings/SizeScore'
import type { UserView } from '../ipc/bindings/UserView'
import type { Settings } from '../ipc/bindings/Settings'
import { age } from '../lib/age'
import { TWEAKS_PENDING_HELP } from '../lib/pve'
import { STAGGER_CAP, STAGGER_STEP } from '../lib/stagger'
import { emptyLobby, emptyServer, setLobby } from '../store/lobby'
import { TEST_SERVER, onlySession } from '../store/testing'
import { listed, watchListedScores } from '../store/listed'
import { setSettingsSignal } from '../store/settings'
import {
	AT_MOST_EVERY,
	DOTS_AFTER,
	PveScore,
	QUIET_FOR,
	TWEAKS_AGAIN,
} from './PveScore'
import { RoomProvider } from './room/model'
import { onlineRoom } from './room/online'

/** The panel over the online room these tests set up in the mirrored state. */
function panel() {
	return (
		<RoomProvider value={onlineRoom()}>
			<PveScore />
		</RoomProvider>
	)
}

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
// The leaderboard follows engine downloads for its Watch.
vi.mock('@tauri-apps/api/event', () => ({
	listen: vi.fn(async () => () => {}),
}))

/** A promise answered from the test, standing in for a slow service. */
function deferred<T>() {
	let resolve!: (value: T) => void
	let reject!: (reason: unknown) => void
	const promise = new Promise<T>((yes, no) => {
		resolve = yes
		reject = no
	})
	return { promise, resolve, reject }
}

/** Lets an awaited answer reach the component and the DOM. */
async function settle() {
	for (let turn = 0; turn < 8; turn++) await Promise.resolve()
}

function bot(ai: string, handicap = 0): BotView {
	return {
		name: ai,
		owner: 'host',
		status: {
			ready: true,
			team: 1,
			allyTeam: 1,
			player: true,
			handicap,
			sync: 'bot',
			side: 0,
		},
		teamColour: 0,
		ai,
		options: {},
	}
}

function room(bots: BotView[]): BattleView {
	return {
		id: 7,
		founder: 'host',
		ip: '',
		port: 0,
		maxPlayers: 16,
		passworded: false,
		locked: false,
		mapHash: '',
		mapName: 'Comet Catcher Remake 1.8',
		engineName: 'spring',
		engineVersion: '',
		title: 'raptors',
		gameName: 'BAR',
		members: ['host', 'me'],
		spectatorCount: 0,
		playerCount: 1,
		layout: null,
		bots,
		startRects: [],
		queue: [],
	}
}

function user(
	name: string,
	held: { player?: boolean; rank?: number; bot?: boolean } = {},
): UserView {
	return {
		name,
		country: '??',
		userId: null,
		lobbyClient: 'modlobby',
		status: {
			inGame: false,
			away: false,
			rank: held.rank ?? 0,
			moderator: false,
			bot: held.bot ?? false,
		},
		battleStatus: {
			ready: false,
			team: 0,
			allyTeam: 0,
			player: held.player ?? false,
			handicap: 0,
			sync: 'synced',
			side: 0,
		},
		battleId: 7,
	}
}

/**
 * A room where this client asks first: the host is a bot and holds no
 * place, so nothing waits. `others` puts people ahead of us.
 */
function enter(
	bots: BotView[],
	others: UserView[] = [],
	over: {
		title?: string
		settled?: boolean
		gameRoster?: GameRosterView | null
	} = {},
) {
	const next = emptyServer()
	next.me = 'me'
	next.battles[7] = room(bots)
	next.battles[7].title = over.title ?? next.battles[7].title
	next.battles[7].members = ['host', 'me', ...others.map((held) => held.name)]
	next.users.host = user('host', { bot: true })
	next.users.me = user('me', { player: true })
	for (const held of others) next.users[held.name] = held
	next.myBattle = {
		boss: null,
		autoBalance: 'off',
		preset: null,
		id: 7,
		gameHash: '',
		scriptTags: { 'game/modoptions/raptor_endless': '0' },
		vote: null,
		history: [],
		intent: 'spectate',
		readyOnItsWay: null,
		seatOnItsWay: null,
		heldUntilMs: null,
		settled: over.settled ?? true,
		gameRoster: over.gameRoster ?? null,
		welcome: [],
	}
	onlySession(next)
}

/** A member whose battle status has not come yet: neither seated nor watching. */
function unseated(name: string): UserView {
	return { ...user(name), battleStatus: null }
}

/** Who a game started with, the way Rust keeps it for the length of the game. */
function startedWith(bots: BotView[]): GameRosterView {
	return {
		bots,
		playerCount: 1,
		seatHandicaps: [0],
		guessed: false,
		seats: null,
	}
}

/** Into another room as the wire has it: the room first, its AIs after. */
function hop(id: number) {
	setLobby('servers', TEST_SERVER, 'battles', id, { ...room([]), id })
	setLobby('servers', TEST_SERVER, 'myBattle', 'id', id)
}

const scored: Score = {
	challenge: 21.5,
	full: null,
	sizes: [],
	// The room `enter` sets up: this client the one player, unhandicapped.
	seated: 1,
	handicap: 0,
	percentile: 88,
	winChance: 0.31,
	evidenceGames: 4200,
	confidence: {
		level: 'low',
		plusMinusPoints: 14.4,
		reasons: [{ kind: 'rare_option', detail: 'critters=2.00', games: 36 }],
	},
	bestEffort: false,
	tweaksPending: false,
	dataUntil: '2026-06-20T22:46:17Z',
	dataSince: '2025-01-02T03:04:05Z',
	aiType: 'Raptors',
	aiFamily: 'RaptorsAI',
	histogram: [
		{ lowerBound: 0, upperBound: 17, games: 100, wins: 90 },
		{ lowerBound: 17, upperBound: 34, games: 300, wins: 30 },
	],
	totalGames: 400,
	matched: {
		status: 'exact',
		method: '',
		similarity: null,
		differenceCount: 0,
		hiddenDifferences: 0,
		diffs: [],
	},
	degradation: null,
	completeness: null,
	players: [
		{
			playerId: 1,
			playerName: 'me',
			setupExperience: { clears: 2, maxDefeated: 50 },
			accomplishments: {
				participation: { gamesPlayed: 10, victories: 4, distinctMapsPlayed: 3 },
				encounters: {
					raptorQueensDefeated: 8,
					scavengerBossesDefeated: 0,
					barbarianAisDefeated: 0,
				},
				personalBests: {
					maxQueensOneVictory: 5,
					maxBossesOneVictory: 0,
					maxBarbarianAisOneVictory: 0,
				},
				challenges: {
					challenge20Clears: 1,
					challenge25Clears: 0,
					challenge30Clears: 0,
					highestChallengeCleared: 24.8,
					clearHistogram: [1, 1],
					playHistogram: [2, 3],
					bestClears: [],
				},
			},
			awards: { mostKilled: { raptors: 2, scavengers: 0, barbarians: 0 } },
		},
	],
	unresolvedPlayers: ['newbie'],
	setup: { source: 'exact', encounterCount: 20 },
	settingHash: 'abc',
	contractHash: 'def',
}

const asked = vi.mocked(invoke)

/** One team size's figures, as the service's table carries them. */
function full(
	players: number,
	challenge: number,
	winChance: number,
	percentile: number,
): SizeScore {
	return { players, challenge, winChance, percentile, uncertain: false }
}

describe('PveScore', () => {
	beforeEach(() => {
		// Date too: the pace between asks is measured on the clock.
		vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] })
		asked.mockReset()
		// happy-dom ships no `localStorage`; the panel's remembered toggles get
		// an empty one per test, so one test's clicks are not the next's defaults.
		const held = new Map<string, string>()
		Object.defineProperty(window, 'localStorage', {
			value: {
				getItem: (key: string) => held.get(key) ?? null,
				setItem: (key: string, value: string) => void held.set(key, value),
			},
			configurable: true,
		})
	})
	afterEach(() => {
		// Without globals, nothing unmounts the last test's panel for us, and a
		// panel left behind would ask about this test's room too.
		cleanup()
		vi.useRealTimers()
		setLobby(reconcile(emptyLobby()))
		// The answers outlive a test; a look with the setting off drops them.
		pveStats(false)
		watchListedScores()()
		setSettingsSignal(null)
		Reflect.deleteProperty(window, 'localStorage')
	})

	/** The settings file with the one field this panel reads set. */
	function pveStats(on: boolean) {
		setSettingsSignal({ play: { pveStats: on } } as unknown as Settings)
	}

	test('every figure shows dots in its own slot while the service is asked', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)

		expect(asked).toHaveBeenCalledWith('pve_score')
		const slots = container.querySelectorAll('.pve-figure b')
		expect(slots).toHaveLength(3)
		// Still ones: the panel is looked at for minutes, and a cycle there is noise.
		for (const slot of slots)
			expect(slot.querySelector('.thinking.still')).not.toBeNull()
		// The labels stay put around them, and nothing claims anything yet.
		expect(container.textContent).toContain('Challenge')
		expect(container.textContent).toContain('Win')
		expect(container.textContent).not.toContain('unplaced')
		expect(container.textContent).not.toContain('—')
	})

	test('while asking the icon waits with still dots, like the figures', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([bot('RaptorsAI')])
		const { getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		const button = getByLabelText('Open PvE stats')
		expect(
			button.querySelector('.pve-miniature .thinking.still'),
		).not.toBeNull()
		expect(button.querySelector('.pve-miniature rect')).toBeNull()
	})

	test('a failed ask leaves the icon as bars at zero, with no tick', async () => {
		asked.mockRejectedValue({ code: 'pve', message: 'pve stats answered 504' })
		const quiet = vi.spyOn(console, 'warn').mockImplementation(() => {})
		enter([bot('RaptorsAI')])
		const { getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		const button = getByLabelText('Open PvE stats')
		const bars = button.querySelectorAll('.pve-miniature rect')
		expect(bars).toHaveLength(9)
		const heights = new Set([...bars].map((bar) => bar.getAttribute('height')))
		expect(heights.size).toBe(1)
		expect(button.querySelector('.pve-miniature .at')).toBeNull()
		quiet.mockRestore()
	})

	test('the dots are there before the ask goes out, not a verdict', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		// Someone outranks us, so our ask waits its turn.
		enter([bot('BARb')], [user('boss', { player: true, rank: 8 })])
		const { container } = render(panel)
		expect(asked).not.toHaveBeenCalled()
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)
		expect(container.textContent).not.toContain('unplaced')

		vi.advanceTimersByTime(STAGGER_STEP)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('a room still filling shows each figure now–full, the full team unmuted', async () => {
		asked.mockResolvedValue({
			...scored,
			challenge: 18.4,
			full: full(8, 21.5, 0.45, 95),
		})
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const [challenge, win, harder] = [
			...container.querySelectorAll('.pve-figure b'),
		] as [HTMLElement, HTMLElement, HTMLElement]
		expect(challenge.textContent).toBe('18.4\u201321.5/34')
		expect(challenge.querySelector('.challenge-now')?.textContent).toBe('18.4')
		const tip = (figure: HTMLElement) =>
			figure.closest('.pve-stat')?.getAttribute('title') ?? ''
		expect(tip(challenge)).toContain(
			'As seated now (1): 18.4\nWith all 8 seats taken: 21.5',
		)
		// Win and "Harder than" follow the same seats, as the service scores them.
		expect(win.textContent).toBe('31%\u201345%')
		expect(win.querySelector('.challenge-now')?.textContent).toBe('31%')
		expect(tip(win)).toContain(
			'As seated now (1): 31%\nWith all 8 seats taken: 45%',
		)
		expect(harder.textContent).toBe('88%\u201395%')
		expect(tip(harder)).toContain('With all 8 seats taken: 95%')
	})

	test('a full room, or one the service gave no full figure, shows one', async () => {
		asked.mockResolvedValue({ ...scored, full: full(8, 21.5, 0.31, 88) })
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const slots = [...container.querySelectorAll('.pve-figure b')]
		expect(slots.map((slot) => slot.textContent)).toEqual([
			'21.5/34',
			'31%',
			'88%',
		])
		expect(container.querySelector('.challenge-now')).toBeNull()
	})

	/** A room asked about with one player and four seats, its table filled in. */
	const filling: Score = {
		...scored,
		full: full(4, 12.0, 0.6471, 30),
		sizes: [
			full(1, 21.5, 0.31, 88),
			full(2, 17.0, 0.5, 60),
			full(3, 14.2, 0.5824, 45),
			full(4, 12.0, 0.6471, 30),
		],
	}

	/** Another player takes a seat in the room `enter` set up. */
	function joins(name: string, handicap = 0, allyTeam = 0) {
		const seated = user(name, { player: true })
		seated.battleStatus = {
			ready: false,
			team: 0,
			allyTeam,
			player: true,
			handicap,
			sync: 'synced',
			side: 0,
		}
		setLobby('servers', TEST_SERVER, 'users', name, seated)
		setLobby('servers', TEST_SERVER, 'battles', 7, 'members', (members) => [
			...members,
			name,
		])
		setLobby(
			'servers',
			TEST_SERVER,
			'battles',
			7,
			'playerCount',
			(count) => count + 1,
		)
	}

	test('a player joining shows that many players’ figures at once', async () => {
		asked.mockResolvedValueOnce(filling)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(container.querySelector('.pve-figure b')?.textContent).toBe(
			'21.5\u201312.0/34',
		)

		joins('friend')
		// The table already answers for two players.
		const slots = () =>
			[...container.querySelectorAll('.pve-figure b')].map(
				(slot) => slot.textContent,
			)
		expect(slots()).toEqual([
			'17.0\u201312.0/34',
			'50%\u201365%',
			'60%\u201330%',
		])
		// Only the full panel's records care who arrived, and it is shut.
		vi.advanceTimersByTime(ANY_ASK)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)
		expect(slots()[0]).toBe('17.0\u201312.0/34')
	})

	/** The table of records on show in the full panel, not the sizer's copies. */
	function recordRow(container: HTMLElement, name: string) {
		return [...container.querySelectorAll('.pve-scroll > table tbody tr')].find(
			(row) => row.querySelector('.pve-name')?.textContent === name,
		)
	}

	/** The answer with a record for `name` beside this client's. */
	function withRecord(score: Score, name: string): Score {
		const theirs = score.players
			.slice(0, 1)
			.map((mine) => ({ ...mine, playerId: 2, playerName: name }))
		return { ...score, players: [...score.players, ...theirs] }
	}

	test('an arrival while the panel is open waits in a row of dots for its record', async () => {
		asked.mockResolvedValueOnce(filling)
		enter([bot('RaptorsAI')])
		const { container, getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		;(getByLabelText('Open PvE stats') as HTMLButtonElement).click()
		// Opening asks nothing new: the answer has everyone here.
		vi.advanceTimersByTime(ANY_ASK)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)

		const out = deferred<Score>()
		asked.mockReturnValueOnce(out.promise)
		joins('friend')
		expect(recordRow(container, 'friend')?.querySelector('.thinking')).not.toBe(
			null,
		)
		vi.advanceTimersByTime(ANY_ASK)
		expect(asked).toHaveBeenCalledTimes(2)

		out.resolve(withRecord(filling, 'friend'))
		await settle()
		expect(recordRow(container, 'friend')?.querySelector('.thinking')).toBe(
			null,
		)
	})

	test('an arrival while the panel is shut is asked about when it opens', async () => {
		asked.mockResolvedValueOnce(filling)
		enter([bot('RaptorsAI')])
		const { container, getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		joins('friend')
		vi.advanceTimersByTime(ANY_ASK)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)

		asked.mockReturnValueOnce(deferred<Score>().promise)
		;(getByLabelText('Open PvE stats') as HTMLButtonElement).click()
		// Their row is there at once, waiting; the room has been still, so the
		// ask goes without one.
		expect(recordRow(container, 'friend')?.querySelector('.thinking')).not.toBe(
			null,
		)
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(2)
	})

	test('someone leaving takes their row before any answer says so', async () => {
		asked.mockResolvedValue(withRecord(scored, 'friend'))
		enter([bot('RaptorsAI')], [unseated('friend')])
		const { container, getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		;(getByLabelText('Open PvE stats') as HTMLButtonElement).click()
		expect(recordRow(container, 'friend')).toBeDefined()

		asked.mockReturnValueOnce(deferred<Score>().promise)
		setLobby('servers', TEST_SERVER, 'battles', 7, 'members', ['host', 'me'])
		expect(recordRow(container, 'friend')).toBeUndefined()
		// The open panel's records are still owed an answer that agrees.
		vi.advanceTimersByTime(ANY_ASK)
		expect(asked).toHaveBeenCalledTimes(2)
	})

	test('a waiting row stops waiting when the ask for it fails', async () => {
		asked.mockResolvedValueOnce(filling)
		enter([bot('RaptorsAI')])
		const { container, getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		;(getByLabelText('Open PvE stats') as HTMLButtonElement).click()

		asked.mockRejectedValueOnce({ code: 'pve', message: 'busy' })
		const quiet = vi.spyOn(console, 'warn').mockImplementation(() => {})
		joins('friend')
		vi.advanceTimersByTime(ANY_ASK)
		await settle()
		expect(recordRow(container, 'friend')).toBeDefined()
		expect(recordRow(container, 'friend')?.querySelector('.thinking')).toBe(
			null,
		)
		quiet.mockRestore()
	})

	test('a newcomer at another handicap waits for the service', async () => {
		asked.mockResolvedValueOnce(filling)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		asked.mockReturnValueOnce(deferred<Score>().promise)
		// The table assumed everyone at the seated average, which this is not.
		joins('strong', 20)
		expect(container.querySelector('.pve-figure b')?.textContent).toBe(
			'21.5\u201312.0/34',
		)
		vi.advanceTimersByTime(QUIET_FOR + 1)
		vi.advanceTimersByTime(DOTS_AFTER)
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)
	})

	test('a player moving to another ally team asks again, and the table does not answer', async () => {
		asked.mockResolvedValueOnce(filling)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		asked.mockReturnValueOnce(deferred<Score>().promise)
		setLobby(
			'servers',
			TEST_SERVER,
			'users',
			'me',
			'battleStatus',
			'allyTeam',
			2,
		)
		vi.advanceTimersByTime(QUIET_FOR + 1)
		// Nobody arrived or left, but the start boxes the room plays may have.
		expect(asked).toHaveBeenCalledTimes(2)
		vi.advanceTimersByTime(DOTS_AFTER)
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)
	})

	test('the host redrawing a start box or changing the seat count asks again', async () => {
		asked.mockResolvedValue(filling)
		enter([bot('RaptorsAI')])
		render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)

		setLobby('servers', TEST_SERVER, 'battles', 7, 'startRects', [
			{ allyTeam: 0, left: 0, top: 0, right: 50, bottom: 200 },
		])
		vi.advanceTimersByTime(QUIET_FOR + 1)
		await settle()
		expect(asked).toHaveBeenCalledTimes(2)

		setLobby('servers', TEST_SERVER, 'battles', 7, 'layout', {
			teams: 2,
			teamSize: 8,
		})
		vi.advanceTimersByTime(AT_MOST_EVERY + QUIET_FOR + 1)
		await settle()
		expect(asked).toHaveBeenCalledTimes(3)

		setLobby('servers', TEST_SERVER, 'battles', 7, 'maxPlayers', 10)
		vi.advanceTimersByTime(AT_MOST_EVERY + QUIET_FOR + 1)
		await settle()
		expect(asked).toHaveBeenCalledTimes(4)
	})

	/** A spectator already in the room takes a seat: the server says so, then the host recounts. */
	function takesSeat(name: string, players: number) {
		setLobby(
			'servers',
			TEST_SERVER,
			'users',
			name,
			'battleStatus',
			'player',
			true,
		)
		setLobby('servers', TEST_SERVER, 'battles', 7, 'playerCount', players)
	}

	/** Long enough for any ask the room is owed to have gone out. */
	const ANY_ASK = QUIET_FOR + AT_MOST_EVERY + STAGGER_CAP

	test('a spectator taking a seat is shown from the table and not asked about', async () => {
		asked.mockResolvedValue(filling)
		enter([bot('RaptorsAI')], [user('friend')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)

		takesSeat('friend', 2)
		expect(container.querySelector('.pve-figure b')?.textContent).toBe(
			'17.0–12.0/34',
		)
		// Nobody arrived, and the answer holds every head count to the seat count.
		vi.advanceTimersByTime(ANY_ASK)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('a seat taken moves the figures before the host recounts the room', async () => {
		asked.mockResolvedValue(filling)
		enter([bot('RaptorsAI')], [user('friend')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		// The seat alone: the host's spectator count has yet to follow it.
		setLobby(
			'servers',
			TEST_SERVER,
			'users',
			'friend',
			'battleStatus',
			'player',
			true,
		)
		expect(container.querySelector('.pve-figure b')?.textContent).toBe(
			'17.0–12.0/34',
		)
	})

	test('a change after a quiet spell is asked about at once', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)

		// Still for the whole quiet already: that wait is done, not owed again.
		vi.advanceTimersByTime(QUIET_FOR)
		setLobby(
			'servers',
			TEST_SERVER,
			'myBattle',
			'scriptTags',
			'game/modoptions/raptor_endless',
			'1',
		)
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(2)
	})

	test('a seat taken while the room is asked about adds no ask', async () => {
		asked.mockResolvedValueOnce(filling)
		enter([bot('RaptorsAI')], [user('friend')])
		render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const out = deferred<Score>()
		asked.mockReturnValueOnce(out.promise).mockResolvedValue(filling)
		vi.advanceTimersByTime(QUIET_FOR)
		setLobby(
			'servers',
			TEST_SERVER,
			'myBattle',
			'scriptTags',
			'game/modoptions/raptor_endless',
			'1',
		)
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(2)

		takesSeat('friend', 2)
		out.resolve(filling)
		await settle()
		vi.advanceTimersByTime(ANY_ASK)
		await settle()
		// The answer on its way covers two players as it covers one.
		expect(asked).toHaveBeenCalledTimes(2)
	})

	test('a room changed back while it is asked about is asked again after', async () => {
		asked.mockResolvedValueOnce(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const out = deferred<Score>()
		asked.mockReturnValueOnce(out.promise).mockResolvedValue(scored)
		const endless = (value: string) =>
			setLobby(
				'servers',
				TEST_SERVER,
				'myBattle',
				'scriptTags',
				'game/modoptions/raptor_endless',
				value,
			)
		vi.advanceTimersByTime(QUIET_FOR)
		endless('1')
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(2)

		// Back to what the held answer was for, but the one on its way is not.
		endless('0')
		out.resolve({ ...scored, challenge: 5 })
		await settle()
		vi.advanceTimersByTime(ANY_ASK)
		await settle()
		expect(asked).toHaveBeenCalledTimes(3)
		expect(container.textContent).toContain('21.5/34')
	})

	test('a size the model barely saw is called an uncertain projection', async () => {
		asked.mockResolvedValue({
			...scored,
			full: { ...full(20, 14.9, 0.5618, 40), uncertain: true },
		})
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const chip = [...container.querySelectorAll('.chip')].find(
			(held) => held.textContent === 'uncertain projection',
		)
		expect(chip?.getAttribute('title')).toContain('20 players')
	})

	test('a difficulty the host names is asked about, and an assumed one is said', async () => {
		asked.mockResolvedValue({
			...scored,
			aiType: 'Barbarian',
			completeness: {
				providedHashColumns: 9,
				defaultedHashColumns: 0,
				missingHashColumns: 0,
				totalHashColumns: 9,
				unknownSettingCount: 0,
				derivedHashColumnNames: [],
				assumedAiProfile: 'hard',
			},
		})
		enter([bot('BARb')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		const chips = () =>
			[...container.querySelectorAll('.chip')].map((held) => held.textContent)
		expect(chips()).toContain('hard assumed')
		expect(asked).toHaveBeenCalledTimes(1)

		asked.mockResolvedValue({ ...scored, aiType: 'Barbarian' })
		enter([{ ...bot('BARb'), options: { profile: 'easy' } }])
		vi.advanceTimersByTime(ANY_ASK)
		await settle()
		expect(asked).toHaveBeenCalledTimes(2)
		expect(chips()).not.toContain('hard assumed')
	})

	/** Lets `wait` pass, the ask it leads to go out, and its answer arrive. */
	async function later(wait: number) {
		vi.advanceTimersByTime(wait)
		// A timer set while the clock moves runs a millisecond later at the soonest.
		vi.advanceTimersByTime(1)
		await settle()
	}
	/** The dots that say the figures leave the room's tweaks out. */
	const notCounted = (container: HTMLElement) =>
		container.querySelector(`.thinking[title="${TWEAKS_PENDING_HELP}"]`)

	test('figures without the room’s tweaks say so, and are asked for again until they count them', async () => {
		asked.mockResolvedValueOnce({
			...scored,
			winChance: 0.22,
			tweaksPending: true,
		})
		asked.mockResolvedValue({ ...scored, winChance: 0.28 })
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		await later(0)
		expect(container.textContent).toContain('22%')
		expect(notCounted(container)).not.toBeNull()

		await later(TWEAKS_AGAIN[0]! - 10)
		expect(asked).toHaveBeenCalledTimes(1)
		await later(10)
		expect(asked).toHaveBeenCalledTimes(2)
		expect(container.textContent).toContain('28%')
		expect(notCounted(container)).toBeNull()

		// Nothing is missing from them any more, so nothing more is asked.
		await later(10 * 60_000)
		expect(asked).toHaveBeenCalledTimes(2)
	})

	test('tweaks the service never reads are asked about a few times, not forever', async () => {
		asked.mockResolvedValue({ ...scored, tweaksPending: true })
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		await later(0)
		for (const wait of TWEAKS_AGAIN) await later(wait)
		expect(asked).toHaveBeenCalledTimes(1 + TWEAKS_AGAIN.length)
		await later(10 * 60_000)
		expect(asked).toHaveBeenCalledTimes(1 + TWEAKS_AGAIN.length)
		expect(notCounted(container)).not.toBeNull()
	})

	test('asking about the tweaks in vain keeps the figures already there', async () => {
		const quiet = vi.spyOn(console, 'warn').mockImplementation(() => {})
		asked.mockResolvedValueOnce({
			...scored,
			winChance: 0.22,
			tweaksPending: true,
		})
		asked.mockRejectedValueOnce({ code: 'pve', message: 'pve stats is busy' })
		asked.mockResolvedValue({ ...scored, winChance: 0.28 })
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		await later(0)
		await later(TWEAKS_AGAIN[0]!)
		expect(asked).toHaveBeenCalledTimes(2)
		expect(container.textContent).toContain('22%')
		expect(container.textContent).not.toContain('unavailable')

		await later(TWEAKS_AGAIN[1]!)
		expect(container.textContent).toContain('28%')
		quiet.mockRestore()
	})

	test('bonus changes meanwhile use up none of the asks about the tweaks', async () => {
		let bonus = 0
		asked.mockImplementation(async () => ({
			...scored,
			handicap: bonus,
			tweaksPending: true,
		}))
		enter([bot('RaptorsAI')])
		render(panel)
		await later(0)
		for (const _ of TWEAKS_AGAIN) {
			await later(QUIET_FOR)
			bonus += 5
			setLobby(
				'servers',
				TEST_SERVER,
				'users',
				'me',
				'battleStatus',
				(status) => ({ ...status!, handicap: bonus }),
			)
			await later(0)
		}
		const before = 1 + TWEAKS_AGAIN.length
		expect(asked).toHaveBeenCalledTimes(before)

		for (const wait of TWEAKS_AGAIN) await later(wait)
		expect(asked).toHaveBeenCalledTimes(before + TWEAKS_AGAIN.length)
	})

	test('a panel taken down asks nothing more about the tweaks', async () => {
		asked.mockResolvedValue({ ...scored, tweaksPending: true })
		enter([bot('RaptorsAI')])
		const { unmount } = render(panel)
		await later(0)
		unmount()
		await later(10 * 60_000)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('the numbers land in their slots', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const slots = [...container.querySelectorAll('.pve-figure b')].map(
			(slot) => slot.textContent,
		)
		expect(slots).toEqual(['21.5/34', '31%', '88%'])
		expect(container.querySelector('.thinking')).toBeNull()
		// How fresh the service's data is rides along as each tooltip's last line.
		const ago = age('2026-06-20T22:46:17Z')
		for (const stat of container.querySelectorAll('.pve-stat'))
			expect(
				stat.getAttribute('title')?.endsWith(`\nData updated ${ago}`),
			).toBe(true)
	})

	test('the PvE row keeps a compact label/value layout', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		expect(container.querySelectorAll('.pve-stat')).toHaveLength(3)
		expect(container.querySelectorAll('.pve-label')).toHaveLength(3)
		expect(container.textContent).toContain('Challenge')
		expect(container.textContent).toContain('Win')
		expect(container.textContent).toContain('Harder than')
	})

	test('the chart button opens the full panel with the histogram and each record', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')], [unseated('newbie')])
		const { container, getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		// The row's label is the way in; the panel is not drawn until asked for.
		expect(container.textContent).not.toContain('Confidence')
		const button = getByLabelText('Open PvE stats') as HTMLButtonElement
		// Its icon is the histogram in little: the two bins merge into one bar,
		// with the tick where the setup sits.
		expect(button.querySelectorAll('.pve-miniature rect')).toHaveLength(1)
		expect(button.querySelector('.pve-miniature .at')).not.toBeNull()
		button.click()

		const sheet = container.querySelector('.pve-stats')!
		expect(sheet.textContent).toContain('Confidence')
		expect(sheet.textContent).toContain('Low ±14')
		expect(sheet.querySelectorAll('.pve-bar')).toHaveLength(2)
		expect(sheet.querySelector('.pve-bar.current')).not.toBeNull()
		expect(sheet.textContent).toContain('your best 24.8')
		expect(sheet.textContent).toContain('from 2025-01-02 up to')
		// The table on show, not the sizer's unseen copies.
		const shown = () => sheet.querySelector('.pve-scroll > table')
		// Known players first, then the name the service did not know, and the
		// own row marked.
		const names = [...shown()!.querySelectorAll('tbody .pve-name')].map(
			(td) => td.textContent,
		)
		expect(names).toEqual(['me', 'newbie'])
		expect(shown()!.querySelector('tr.own .pve-name')?.textContent).toBe('me')
		// The default tab sorts by Max here; the figure lands in that column.
		expect(
			shown()!.querySelector('th[aria-sort="descending"]')?.textContent,
		).toContain('Max here')
		expect(shown()!.querySelector('tr.own')?.textContent).toContain('50')
		// The sizer lays out every record tab with everyone in it, so the table
		// area is as big as the biggest needs before any tab is opened. Nobody
		// is watching, so there is no spectators' group to make room for.
		const sized = [...sheet.querySelectorAll('.pve-sizer table')]
		expect(sized).toHaveLength(4)
		for (const table of sized) {
			expect(
				[...table.querySelectorAll('tbody .pve-name')].map(
					(td) => td.textContent,
				),
			).toEqual(['me', 'newbie'])
			expect(table.querySelector('.pve-group')).toBeNull()
		}
		expect(shown()!.querySelector('.pve-group')).toBeNull()
		// The widget's Diagnostics is a fifth view in the same box.
		const diagnostics = [...sheet.querySelectorAll('[role=tab]')].find((held) =>
			held.textContent?.includes('Diagnostics'),
		) as HTMLButtonElement
		diagnostics.click()
		expect(sheet.querySelector('.pve-diag')?.textContent).toContain(
			'exact setting',
		)
		expect(shown()).toBeNull()
		expect(sheet.querySelectorAll('.pve-sizer table')).toHaveLength(4)

		;(
			sheet.querySelector('header button:last-child') as HTMLButtonElement
		).click()
		expect(container.querySelector('.pve-stats')).toBeNull()
	})

	test('Leaderboard, before Spectators, lays the hardest clears over the panel', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		;(getByLabelText('Open PvE stats') as HTMLButtonElement).click()
		const sheet = document.querySelector('.pve-stats')!
		expect(
			[...sheet.querySelectorAll('header button')].map((button) =>
				button.textContent?.trim(),
			),
		).toEqual(['Leaderboard', 'Spectators', 'Close'])
		expect(
			[...sheet.querySelectorAll('[role=tab]')].map((tab) => tab.textContent),
		).not.toContain('Hardest clears')

		const board = sheet.querySelector('header button') as HTMLButtonElement
		board.click()

		expect(board.classList.contains('on')).toBe(true)
		expect(asked).toHaveBeenCalledWith('pve_hardest_clears', {
			mode: 'Raptors',
		})
		// Over the panel, which stays laid out beneath so the card keeps its size.
		expect(sheet.querySelector('.pve-under.board > .pve-board')).not.toBeNull()
		expect(sheet.querySelector('.pve-under .pve-summary')).not.toBeNull()
		board.click()
		expect(sheet.querySelector('.pve-board')).toBeNull()
	})

	test('the spectators toggle is remembered the next time the panel is drawn', async () => {
		asked.mockResolvedValue({
			...scored,
			unresolvedPlayers: [...scored.unresolvedPlayers, 'zoe'],
		})
		enter([bot('RaptorsAI')], [user('zoe')])
		const first = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		;(first.getByLabelText('Open PvE stats') as HTMLButtonElement).click()
		const toggle = () =>
			[...document.querySelectorAll('.pve-stats button')].find(
				(button) => button.textContent?.trim() === 'Spectators',
			) as HTMLButtonElement
		toggle().click()
		expect(toggle().classList.contains('on')).toBe(true)
		cleanup()

		// A fresh panel, as after a restart: the stored choice is all that is left.
		const second = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		;(second.getByLabelText('Open PvE stats') as HTMLButtonElement).click()
		expect(toggle().classList.contains('on')).toBe(true)
		expect(
			document.querySelector('.pve-scroll > table .pve-group')?.textContent,
		).toBe('Spectators')
	})

	test('with nobody watching the toggle stays and the empty group does not', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		;(getByLabelText('Open PvE stats') as HTMLButtonElement).click()
		const toggle = [...document.querySelectorAll('.pve-stats button')].find(
			(button) => button.textContent?.trim() === 'Spectators',
		) as HTMLButtonElement
		if (!toggle.classList.contains('on')) toggle.click()
		expect(document.querySelector('.pve-scroll > table .pve-group')).toBeNull()
		expect(document.querySelector('.pve-stats')?.textContent).not.toContain(
			'No spectator records',
		)
	})

	test('the panel heads with the figures the row does, the full team unmuted', async () => {
		asked.mockResolvedValue({
			...scored,
			challenge: 24.9,
			winChance: 0.27,
			percentile: 48,
			seated: 10,
			full: full(12, 23.4, 0.31, 42),
		})
		enter([bot('RaptorsAI')])
		const { getByLabelText } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		;(getByLabelText('Open PvE stats') as HTMLButtonElement).click()

		const tiles = new Map(
			[...document.querySelectorAll('.pve-summary .pve-metric')].map((tile) => [
				tile.querySelector('.pve-label')?.textContent,
				tile.querySelector('.pve-figure') as HTMLElement,
			]),
		)
		expect(tiles.get('Challenge')?.textContent).toBe('24.9\u201323.4')
		expect(
			tiles.get('Challenge')?.querySelector('.challenge-now')?.textContent,
		).toBe('24.9')
		expect(tiles.get('Win chance')?.textContent).toBe('27%\u201331%')
		// One name for one figure: the row's.
		expect(tiles.get('Harder than')?.textContent).toBe('48%\u201342%')
		expect(tiles.has('Difficulty percentile')).toBe(false)
		expect(
			tiles.get('Challenge')?.closest('[title]')?.getAttribute('title'),
		).toContain(
			'The muted figure is the room with the 10 seated now; the other, with all 12 seats taken.',
		)
		// The chart and its caption speak for the full team.
		expect(document.querySelector('.pve-caption')?.textContent).toMatch(
			/^Challenge 23\.4 — harder than 42%/,
		)
	})

	test('a figure in the row opens the panel too', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const win = [...container.querySelectorAll('.pve-stat')].find((stat) =>
			stat.textContent?.includes('Win'),
		) as HTMLElement
		win.click()
		expect(container.querySelector('.pve-stats')).not.toBeNull()
	})

	test('a setup the service cannot place gets the same blank as any other missing figure', async () => {
		asked.mockResolvedValue({
			...scored,
			challenge: null,
			percentile: null,
			dataUntil: null,
		})
		enter([bot('BARb')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const slots = [...container.querySelectorAll('.pve-figure b')].map(
			(slot) => slot.textContent,
		)
		expect(slots).toEqual(['—', '31%', '—'])
		// No date from the service, no second line.
		for (const stat of container.querySelectorAll('.pve-stat'))
			expect(stat.getAttribute('title')).not.toContain('\n')
		expect(container.textContent).not.toContain('unplaced')
	})

	test('an endless room is unscored, and the chip says it has no win condition', async () => {
		asked.mockResolvedValue({
			...scored,
			challenge: null,
			percentile: null,
			winChance: null,
			evidenceGames: null,
			matched: { ...scored.matched, status: 'not_found' },
			degradation: {
				reason: 'endless_mode',
				unknownSettingCount: 0,
				unknownSettingNames: [],
				unsupportedSettingNames: [],
				unknownAiNames: [],
			},
		})
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const slots = [...container.querySelectorAll('.pve-figure b')].map(
			(slot) => slot.textContent,
		)
		expect(slots).toEqual(['—', '—', '—'])
		const chip = [...container.querySelectorAll('.chip')].find(
			(held) => held.textContent?.trim() === 'unscored',
		)
		expect(chip?.getAttribute('title')).toMatch(
			/^No win chance or challenge: endless mode has no win condition/,
		)
	})

	test('a change during a slow first ask is asked about once, afterwards', async () => {
		// The first ask is a cold start: the service is still thinking.
		const cold = deferred<Score>()
		asked.mockReturnValueOnce(cold.promise).mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		render(panel)
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(1)

		// Two settings change while it is out; each settles on its own.
		setLobby(
			'servers',
			TEST_SERVER,
			'myBattle',
			'scriptTags',
			'game/modoptions/raptor_endless',
			'1',
		)
		vi.advanceTimersByTime(QUIET_FOR)
		setLobby(
			'servers',
			TEST_SERVER,
			'myBattle',
			'scriptTags',
			'game/modoptions/raptor_graceperiod',
			'5',
		)
		vi.advanceTimersByTime(QUIET_FOR)
		// Nothing goes out alongside a question still being answered.
		expect(asked).toHaveBeenCalledTimes(1)

		cold.resolve({ ...scored, challenge: 5 })
		await settle()
		vi.advanceTimersByTime(0)
		// One follow-up covers both changes: Rust reads the room afresh.
		expect(asked).toHaveBeenCalledTimes(2)
	})

	test('a room that stops changing is asked about again after it settles', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('ScavengersAI')])
		render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)

		setLobby(
			'servers',
			TEST_SERVER,
			'myBattle',
			'scriptTags',
			'game/modoptions/scav_endless',
			'1',
		)
		vi.advanceTimersByTime(QUIET_FOR - 1)
		expect(asked).toHaveBeenCalledTimes(1)
		vi.advanceTimersByTime(1)
		// The settle timer hands over to the pace's own zero-length timer, which
		// fake timers push one millisecond out when it is set inside a timer.
		vi.advanceTimersByTime(1)
		expect(asked).toHaveBeenCalledTimes(2)
	})

	test('a room its title calls PvE has the row before its AIs have arrived', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([], [], { title: 'Coop vs Raptors', settled: false })
		const { container } = render(panel)
		vi.advanceTimersByTime(QUIET_FOR)
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)
		// Rust reads the room's AIs, so there is nothing to ask about yet.
		expect(asked).not.toHaveBeenCalled()
	})

	test('the row the title drew is the one the AIs keep', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([], [], { title: 'Coop vs Raptors', settled: false })
		const { container } = render(panel)
		const row = container.querySelector('.pve-score')
		expect(row).not.toBeNull()

		setLobby('servers', TEST_SERVER, 'battles', 7, 'bots', [bot('RaptorsAI')])
		setLobby('servers', TEST_SERVER, 'myBattle', 'settled', true)
		expect(container.querySelector('.pve-score')).toBe(row)
		vi.advanceTimersByTime(QUIET_FOR + STAGGER_STEP)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('a title with no AI behind it gives the row up when the replay ends', () => {
		enter([], [], { title: 'Coop vs Raptors', settled: false })
		const { container } = render(panel)
		expect(container.querySelector('.pve-score')).not.toBeNull()

		setLobby('servers', TEST_SERVER, 'myBattle', 'settled', true)
		expect(container.querySelector('.pve-score')).toBeNull()
	})

	test('a one-team room still waiting on its AI is asked about on its title', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([], [], { title: '[Mod] NuttyB CE Raptors [Normal] | Coop' })
		setLobby('servers', TEST_SERVER, 'battles', 7, 'layout', {
			teams: 1,
			teamSize: 12,
		})
		const { container } = render(panel)
		expect(container.querySelector('.pve-score')).not.toBeNull()
		vi.advanceTimersByTime(QUIET_FOR + STAGGER_STEP)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('once a room has said its piece the title says nothing', () => {
		enter([], [], { title: 'Coop vs Raptors' })
		const { container } = render(panel)
		expect(container.querySelector('.pve-score')).toBeNull()
	})

	test('a title that does not say waits for the AIs', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([], [], { title: 'Mods 3', settled: false })
		const { container } = render(panel)
		expect(container.querySelector('.pve-score')).toBeNull()

		setLobby('servers', TEST_SERVER, 'battles', 7, 'bots', [bot('RaptorsAI')])
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)
	})

	test('a game whose AIs left the room keeps its row and goes on asking', async () => {
		asked.mockResolvedValue(scored)
		const raptors = bot('RaptorsAI')
		enter([raptors], [], { gameRoster: startedWith([raptors]) })
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)
		const row = container.querySelector('.pve-score')

		setLobby('servers', TEST_SERVER, 'battles', 7, 'bots', [])
		expect(container.querySelector('.pve-score')).toBe(row)

		vi.advanceTimersByTime(QUIET_FOR + STAGGER_STEP)
		expect(asked).toHaveBeenCalledTimes(2)
	})

	test('an opponent read off the title at the end of the replay keeps the row and is asked about', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([], [], { title: 'Coop vs Raptors', settled: false })
		const { container } = render(panel)
		const row = container.querySelector('.pve-score')
		expect(row).not.toBeNull()

		setLobby('servers', TEST_SERVER, 'myBattle', {
			settled: true,
			gameRoster: {
				...startedWith([bot('Raptors')]),
				guessed: true,
			},
		})
		expect(container.querySelector('.pve-score')).toBe(row)
		vi.advanceTimersByTime(QUIET_FOR + STAGGER_STEP)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('the end of the game takes a row only its roster was holding up', async () => {
		asked.mockResolvedValue(scored)
		enter([], [], { gameRoster: startedWith([bot('RaptorsAI')]) })
		const { container } = render(panel)
		expect(container.querySelector('.pve-score')).not.toBeNull()

		setLobby('servers', TEST_SERVER, 'myBattle', 'gameRoster', null)
		expect(container.querySelector('.pve-score')).toBeNull()
	})

	test('AIs leaving a room with no game take the row with them', async () => {
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(container.querySelector('.pve-score')).not.toBeNull()

		setLobby('servers', TEST_SERVER, 'battles', 7, 'bots', [])
		expect(container.querySelector('.pve-score')).toBeNull()
		vi.advanceTimersByTime(QUIET_FOR + STAGGER_STEP)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('a re-ask answered soon leaves the figures on screen', async () => {
		asked.mockResolvedValueOnce(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const again = deferred<Score>()
		asked.mockReturnValueOnce(again.promise)
		setLobby(
			'servers',
			TEST_SERVER,
			'myBattle',
			'scriptTags',
			'game/modoptions/raptor_endless',
			'1',
		)
		vi.advanceTimersByTime(QUIET_FOR)
		// The settle timer hands over to the pace's own zero-length one.
		vi.advanceTimersByTime(1)
		expect(asked).toHaveBeenCalledTimes(2)
		vi.advanceTimersByTime(DOTS_AFTER - 1)
		expect(container.querySelector('.pve-figure .thinking')).toBeNull()
		expect(container.textContent).toContain('21.5/34')

		again.resolve({ ...scored, challenge: 5 })
		await settle()
		vi.advanceTimersByTime(DOTS_AFTER)
		expect(container.querySelector('.pve-figure .thinking')).toBeNull()
		expect(container.textContent).toContain('5.0/34')
	})

	test('a re-ask that takes its time says so', async () => {
		asked.mockResolvedValueOnce(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		asked.mockReturnValueOnce(deferred<Score>().promise)
		setLobby(
			'servers',
			TEST_SERVER,
			'myBattle',
			'scriptTags',
			'game/modoptions/raptor_endless',
			'1',
		)
		vi.advanceTimersByTime(QUIET_FOR)
		// The settle timer hands over to the pace's own zero-length one.
		vi.advanceTimersByTime(1)
		expect(asked).toHaveBeenCalledTimes(2)
		vi.advanceTimersByTime(DOTS_AFTER)
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)
	})

	test('a room entered from one Rust declined waits with dots', async () => {
		asked.mockResolvedValueOnce(null)
		asked.mockReturnValue(deferred<Score>().promise)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(container.querySelector('.pve-score')).toBeNull()

		hop(8)
		setLobby('servers', TEST_SERVER, 'battles', 8, 'bots', [bot('RaptorsAI')])
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)
	})

	test('a room entered from another waits with dots, not the last one’s numbers', async () => {
		asked.mockResolvedValueOnce(scored)
		asked.mockReturnValue(deferred<Score>().promise)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(container.textContent).toContain('21.5/34')

		hop(8)
		setLobby('servers', TEST_SERVER, 'battles', 8, 'bots', [bot('RaptorsAI')])
		expect(container.textContent).not.toContain('21.5/34')
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)
	})

	test('an answer about the room just left is not this room’s', async () => {
		const leaving = deferred<Score | null>()
		asked.mockReturnValueOnce(leaving.promise).mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(1)

		hop(8)
		setLobby('servers', TEST_SERVER, 'battles', 8, 'bots', [bot('RaptorsAI')])
		vi.advanceTimersByTime(QUIET_FOR)
		// Answered from between rooms, where Rust has none to read.
		leaving.resolve(null)
		await settle()
		expect(container.querySelectorAll('.pve-figure b .thinking')).toHaveLength(
			3,
		)

		// The follow-up is this room's, and lands.
		vi.advanceTimersByTime(0)
		await settle()
		expect(asked).toHaveBeenCalledTimes(2)
		expect(container.textContent).toContain('21.5/34')
	})

	/** One team against the AI, which is when the title alone is asked about. */
	function oneTeam() {
		setLobby('servers', TEST_SERVER, 'battles', 7, 'layout', {
			teams: 1,
			teamSize: 12,
		})
	}

	test('a room still arriving is asked about once it has, and then at once', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([], [], { title: 'NuttyB Raptors | Coop', settled: false })
		oneTeam()
		render(panel)
		vi.advanceTimersByTime(QUIET_FOR)
		expect(asked).not.toHaveBeenCalled()

		setLobby('servers', TEST_SERVER, 'battles', 7, 'bots', [bot('RaptorsAI')])
		setLobby('servers', TEST_SERVER, 'myBattle', 'settled', true)
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	/** Scores the room, leaves it, and comes back to it still arriving. */
	async function scoreAndRejoin(answer: Score) {
		asked.mockResolvedValueOnce(answer)
		enter([bot('RaptorsAI')])
		render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)
		cleanup()

		enter([bot('RaptorsAI')], [], { settled: false })
		setLobby('servers', TEST_SERVER, 'myBattle', 'scriptTags', reconcile({}))
	}

	/** The rest of the join: the room's settings, then the server's last word. */
	function arrive(endless: string) {
		setLobby('servers', TEST_SERVER, 'myBattle', 'scriptTags', {
			'game/modoptions/raptor_endless': endless,
		})
		setLobby('servers', TEST_SERVER, 'myBattle', 'settled', true)
		vi.advanceTimersByTime(QUIET_FOR + STAGGER_CAP)
	}

	test('a room rejoined as it was shows its figures at once and asks nothing', async () => {
		await scoreAndRejoin(scored)
		const { container } = render(panel)
		expect(container.textContent).toContain('21.5/34')

		arrive('0')
		expect(container.textContent).toContain('21.5/34')
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('a room rejoined with another setup is asked about again', async () => {
		await scoreAndRejoin(scored)
		asked.mockResolvedValueOnce({ ...scored, challenge: 5 })
		const { container } = render(panel)
		arrive('1')
		await settle()
		expect(asked).toHaveBeenCalledTimes(2)
		expect(container.textContent).toContain('5.0/34')
	})

	test('a room rejoined before its tweaks counted is asked about again', async () => {
		await scoreAndRejoin({ ...scored, tweaksPending: true })
		asked.mockResolvedValueOnce({ ...scored, challenge: 30 })
		const { container } = render(panel)
		expect(container.textContent).toContain('21.5/34')
		arrive('0')
		await settle()
		expect(asked).toHaveBeenCalledTimes(2)
		expect(container.textContent).toContain('30.0/34')
	})

	test('a room that moved map since it was scored starts without figures', async () => {
		await scoreAndRejoin(scored)
		setLobby('servers', TEST_SERVER, 'battles', 7, 'mapName', 'Supreme Isthmus')
		const { container } = render(panel)
		expect(container.textContent).not.toContain('21.5/34')
	})

	test('the battle list has the answer as soon as the room does', async () => {
		asked.mockResolvedValueOnce({ ...scored, full: full(8, 12, 0.6, 40) })
		enter([bot('RaptorsAI')])
		render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(listed()[`${TEST_SERVER}/7`]).toMatchObject({
			challenge: 21.5,
			fullChallenge: 12,
			players: 1,
		})
	})

	/** Two people with a seat and a higher rank, who ask before this client. */
	const ahead = () => [
		user('ann', { player: true, rank: 7 }),
		user('bo', { player: true, rank: 6 }),
	]

	test('on arriving the room is asked about at once, whoever is ahead', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([bot('RaptorsAI')], ahead(), { settled: false })
		render(panel)
		setLobby('servers', TEST_SERVER, 'myBattle', 'settled', true)
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('an AI added to a room long arrived in is asked about in turn', () => {
		asked.mockReturnValue(deferred<Score>().promise)
		enter([], ahead())
		render(panel)
		vi.advanceTimersByTime(QUIET_FOR)

		setLobby('servers', TEST_SERVER, 'battles', 7, 'bots', [bot('RaptorsAI')])
		vi.advanceTimersByTime(2 * STAGGER_STEP - 1)
		expect(asked).not.toHaveBeenCalled()
		vi.advanceTimersByTime(1)
		expect(asked).toHaveBeenCalledTimes(1)
	})

	test('an answer that lands after leaving is still the battle list’s', async () => {
		const slow = deferred<Score>()
		asked.mockReturnValueOnce(slow.promise)
		enter([bot('RaptorsAI')])
		render(panel)
		vi.advanceTimersByTime(0)
		expect(asked).toHaveBeenCalledTimes(1)

		cleanup()
		setLobby('servers', TEST_SERVER, 'myBattle', null)
		slow.resolve(scored)
		await settle()
		expect(listed()[`${TEST_SERVER}/7`]?.challenge).toBe(21.5)
	})

	test('a failure is said rather than hidden', async () => {
		asked.mockRejectedValue({ code: 'pve', message: 'pve stats answered 504' })
		const quiet = vi.spyOn(console, 'warn').mockImplementation(() => {})
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()

		const said = container.querySelector('[title="pve stats answered 504"]')
		expect(said?.textContent).toBe('unavailable')
		quiet.mockRestore()
	})

	test('a room without a PvE opponent asks nothing and shows nothing', () => {
		enter([])
		const { container } = render(panel)
		expect(asked).not.toHaveBeenCalled()
		expect(container.querySelector('.pve-score')).toBeNull()
	})

	test('an AI with no BARb in its name is asked about, an idle slot is not', () => {
		// The service names families from its replays, so Apex rooms were never
		// asked while this read `barb` off the AI names.
		asked.mockReturnValue(deferred<Score>().promise)
		enter([bot('Apex'), bot('Apex')])
		render(panel)
		vi.advanceTimersByTime(STAGGER_STEP)
		expect(asked).toHaveBeenCalledTimes(1)

		cleanup()
		asked.mockReset()
		enter([bot('NullAI')])
		render(panel)
		vi.advanceTimersByTime(QUIET_FOR + STAGGER_STEP)
		expect(asked).not.toHaveBeenCalled()
	})

	test('a room the setting turns off shows nothing', async () => {
		asked.mockResolvedValue(null)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		await settle()
		expect(container.querySelector('.pve-score')).toBeNull()
	})

	test('with the setting off nothing is asked and nothing is drawn', () => {
		pveStats(false)
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(STAGGER_STEP)
		expect(asked).not.toHaveBeenCalled()
		expect(container.querySelector('.pve-score')).toBeNull()
	})

	test('turning the setting on in a room asks once', async () => {
		pveStats(false)
		asked.mockResolvedValue(scored)
		enter([bot('RaptorsAI')])
		const { container } = render(panel)
		vi.advanceTimersByTime(0)
		expect(asked).not.toHaveBeenCalled()

		pveStats(true)
		vi.advanceTimersByTime(0)
		await settle()
		expect(asked).toHaveBeenCalledTimes(1)
		expect(container.querySelector('.pve-score')).not.toBeNull()
	})
})
