import { createSignal } from 'solid-js'
import { reconcile } from 'solid-js/store'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { EngineStatus } from '../ipc/bindings/EngineStatus'
import type { GameRunningView } from '../ipc/bindings/GameRunningView'
import type { MyBattleView } from '../ipc/bindings/MyBattleView'
import type { Reel } from '../ipc/bindings/Reel'
import type { Settings } from '../ipc/bindings/Settings'
import type { SkirmishView } from '../ipc/bindings/SkirmishView'
import type { UserView } from '../ipc/bindings/UserView'
import type { VoteView } from '../ipc/bindings/VoteView'
import { emptyLobby, setLobby } from './lobby'
import { setSettingsSignal } from './settings'
import { TEST_SERVER, seedSession } from './testing'
import {
	filmBattles,
	filming,
	followGeneration,
	goesOn,
	pauseGeneration,
	pausedFor,
	watchPlay,
} from './wrapped'

const api = vi.hoisted(() => ({
	wrappedFootage: vi.fn(),
	wrappedFootageNeeds: vi.fn(),
	wrappedFootageSize: vi.fn(),
	wrappedFootageDelete: vi.fn(),
	wrappedFilm: vi.fn(),
	wrappedFilming: vi.fn(),
	noteGeneration: vi.fn(),
	notedGeneration: vi.fn(),
	wrappedFilmCancel: vi.fn(),
}))
vi.mock('../ipc/client', () => ({ api, describeError: String }))
vi.mock('@tauri-apps/api/core', () => ({ Channel: class {} }))

const reel = (whole: boolean): Reel => ({ battles: [], stages: [], whole })
/** Rust's answer to the filming under way: it was stopped. */
let stop = () => {}
/** Whether the skirmish is the page that is open. */
const [atSkirmish, setAtSkirmish] = createSignal(false)
let leave = () => {}

beforeEach(() => {
	vi.useFakeTimers()
	setAtSkirmish(false)
	api.wrappedFootage.mockResolvedValue(reel(false))
	api.wrappedFootageNeeds.mockResolvedValue(null)
	api.wrappedFilm.mockImplementation(
		() =>
			new Promise((_, reject) => {
				stop = () => reject({ code: 'stopped' })
			}),
	)
	api.wrappedFilmCancel.mockImplementation(async () => stop())
	leave = watchPlay(atSkirmish)
})
afterEach(async () => {
	leave()
	await pauseGeneration()
	vi.useRealTimers()
	vi.clearAllMocks()
	setSettingsSignal(null)
	setLobby(reconcile(emptyLobby()))
})

const films = () => api.wrappedFilm.mock.calls.length
const seconds = (n: number) => vi.advanceTimersByTimeAsync(n * 1000)
const engine = (status: EngineStatus) => setLobby('engine', status)
const RUNNING: EngineStatus = { state: 'running', pid: 7, replay: false }
const my = (intent: MyBattleView['intent']) =>
	({ id: 1, intent }) as MyBattleView
const stay = (intent: MyBattleView['intent'], server?: string) =>
	seedSession({ myBattle: my(intent) }, server)
/** We watch in a lobby where `by` called this vote. */
const vote = (command: string | null, by = 'alice') =>
	seedSession({
		me: 'me',
		myBattle: {
			...my('spectate'),
			vote: command === null ? null : ({ command, by } as VoteView),
		},
	})
/** We watch in a lobby whose game runs. */
const running = (game: Partial<GameRunningView> | null) =>
	seedSession({
		myBattle: my('spectate'),
		gameRunning: game as GameRunningView | null,
	})
const skirmish = (intent: MyBattleView['intent']) =>
	setLobby('skirmish', { my: my(intent) } as SkirmishView)

/** Paused for the player to play, as the question's yes does. */
async function pausedForPlay() {
	void filmBattles(1, [])
	await pauseGeneration()
	await pausedFor(() => {})
}

test.each<[string, () => unknown, () => unknown]>([
	['a game', () => engine(RUNNING), () => engine({ state: 'exited', code: 0 })],
	[
		'a replay',
		() => engine({ ...RUNNING, replay: true }),
		() => engine({ state: 'idle' }),
	],
	// The server's word, and a seat or a queue asked for, are all in the intent.
	['a seat', () => stay('play'), () => stay('spectate')],
	[
		'a seat in a lobby left',
		() => stay('ready'),
		() => seedSession({ myBattle: null }),
	],
	[
		'a seat on another server',
		() => stay('play', 'lan'),
		() => stay('spectate', 'lan'),
	],
	['a skirmish', () => skirmish('play'), () => skirmish('spectate')],
	[
		"a vote of ours to join on somebody's ID",
		() => vote('joinAs alice me', 'me'),
		() => vote(null),
	],
	[
		"a game joined on somebody's ID, Play not yet pressed",
		() => running({ playingWith: ['alice'] }),
		() => running(null),
	],
])(
	'%s holds what was paused for it, which goes on ten seconds after',
	async (_, play, done) => {
		setAtSkirmish(true)
		void filmBattles(1, [])
		await pauseGeneration()
		play()
		await pausedFor(() => {})
		await seconds(3600)
		expect(films()).toBe(1)

		done()
		await seconds(9)
		expect(films()).toBe(1)
		await seconds(1)
		expect(films()).toBe(2)
		expect(goesOn()).toBeNull()
		await seconds(3600)
		expect(films()).toBe(2)
	},
)

test('the ten seconds are in one go, and only play starts them anew', async () => {
	await pausedForPlay()
	await seconds(6)
	stay('play')
	await seconds(1)
	stay('spectate')
	await seconds(6)
	// Somebody else's doings are no play of ours.
	seedSession({ gameRunning: null, me: 'me' })
	stay('spectate')
	await seconds(3)
	expect(films()).toBe(1)
	await seconds(1)
	expect(films()).toBe(2)
})

test.each([
	['a vote of ours for something else', () => vote('bSet a 1', 'me')],
	['a vote of ours for somebody else', () => vote('joinAs alice bob', 'me')],
	["somebody else's vote to join", () => vote('joinAs carol', 'alice')],
	['a game we may only watch', () => running({ playingWith: null })],
])('%s holds nothing', async (_, happens) => {
	await pausedForPlay()
	happens()
	await seconds(10)
	expect(films()).toBe(2)
})

test('a skirmish seat holds nothing while another page is open', async () => {
	skirmish('play')
	await pausedForPlay()
	await seconds(10)
	expect(films()).toBe(2)
})

test("the control's own pause is not undone, also after one for play", async () => {
	await pausedForPlay()
	await seconds(10)
	await pauseGeneration()
	await seconds(3600)
	expect(films()).toBe(2)
})

test('it goes on once, when the player had it go on themselves', async () => {
	await pausedForPlay()
	void filmBattles(1, [])
	// The answer to the question may come after that.
	await pausedFor(() => {})
	await pauseGeneration()
	await seconds(3600)
	expect(films()).toBe(2)
})

test('nothing goes on where nothing is left to be done', async () => {
	void filmBattles(1, [])
	// It was finished as the question was answered.
	api.wrappedFootage.mockResolvedValue(reel(true))
	await pauseGeneration()
	await pausedFor(() => {})
	await seconds(3600)
	expect(films()).toBe(1)
})

/** Who is logged in to BAR. */
function logIn(account: number | null) {
	setSettingsSignal({
		servers: [{ builtin: 'bar', host: TEST_SERVER }],
	} as unknown as Settings)
	const users = { me: { userId: account } as UserView }
	seedSession({ me: account === null ? null : 'me', users })
}

test("what was paused for one account's play waits while another is logged in", async () => {
	logIn(1)
	await pausedForPlay()
	logIn(2)
	await seconds(3600)
	expect(films()).toBe(1)

	logIn(null)
	await seconds(10)
	expect(films()).toBe(2)
	expect(api.wrappedFilm.mock.lastCall![0]).toBe(1)
})

test('one account starting its generation pauses the other, once', async () => {
	logIn(1)
	void filmBattles(1, [])
	const { onmessage } = api.wrappedFilm.mock.lastCall![2]
	logIn(2)
	// Logged out of, the first goes on.
	await seconds(60)
	expect(filming()).toMatchObject({ phase: 'busy', account: 1 })

	void filmBattles(2, [])
	void filmBattles(2, [])
	await seconds(0)
	expect(films()).toBe(2)
	// A word on the first that was still under way.
	onmessage({ battle: 0, work: 'searching', share: 0.5 })
	await seconds(0)
	expect(filming()).toEqual({
		phase: 'busy',
		account: 2,
		engines: 0,
		progress: [],
	})
})

test('a page loaded again is told of the generation that goes on, as if it had begun it', async () => {
	const battle = { gameId: 'a', recording: null, won: true }
	api.wrappedFilming.mockResolvedValue({ account: 1, battles: [battle] })
	await followGeneration()
	const [account, battles, { onmessage }] = api.wrappedFilm.mock.lastCall!
	expect([account, battles]).toEqual([1, [battle]])
	onmessage({ battle: 0, work: 'searching', share: 0.5 })
	await seconds(0)
	expect(filming()).toMatchObject({
		phase: 'busy',
		account: 1,
		progress: [{ share: 0.5, from: 0.5 }],
	})

	// Paused for play here, it goes on like any other.
	await pauseGeneration()
	await pausedFor(() => {})
	await seconds(10)
	expect(films()).toBe(2)
})

test('as many engines are at work as battles are heard of at once', async () => {
	void filmBattles(1, [])
	const { onmessage } = api.wrappedFilm.mock.lastCall![2]
	const engines = async (battle: number, share: number) => {
		onmessage({ battle, work: 'searching', share })
		await seconds(0)
		const now = filming()
		return now.phase === 'busy' && now.engines
	}
	expect(await engines(0, 0.1)).toBe(1)
	expect(await engines(1, 0.1)).toBe(2)
	// One takes the third battle when it is done with its own.
	expect(await engines(0, 1)).toBe(2)
	expect(await engines(2, 0.1)).toBe(2)
})
