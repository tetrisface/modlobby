import { invoke } from '@tauri-apps/api/core'
import { createRoot } from 'solid-js'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import type { UserView } from '../ipc/bindings/UserView'
import { battleKey, type Row } from '../lib/battles'
import { emptyServer, setLobby } from './lobby'
import {
	RECHECK_EVERY,
	askAboutGame,
	noteRunning,
	noteToldStart,
	recheckGames,
	running,
	watchGames,
} from './running'
import { TEST_SERVER, onlySession } from './testing'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

const asked = vi.mocked(invoke)

const MINUTE = 60_000
/** The store outlives a test, so each test gets a day of its own. */
let day = new Date('2026-12-31T00:00:00Z').getTime()

const key = (id: number) => battleKey(TEST_SERVER, id)

const room = (id: number, title: string) =>
	({
		server: TEST_SERVER,
		key: key(id),
		battle: { id, title, founder: `host${id}` },
		running: true,
	}) as unknown as Row

const PVE = [room(1, 'Raptors PvE'), room(2, 'vs Scavengers')]
const PVP = [room(3, '8v8 All Welcome'), room(4, 'Duel'), room(5, 'Glitters')]
const ROOMS = [...PVP, ...PVE]

/** Puts every room's host online, as a bot unless `people` names its room. */
function hosts(people: number[] = []) {
	const users = Object.fromEntries(
		ROOMS.map(({ battle }) => [
			battle.founder,
			{ status: { inGame: true, bot: !people.includes(battle.id) } },
		]),
	) as unknown as Record<string, UserView>
	onlySession({ ...emptyServer(), users })
}

/** Which rooms' hosts were asked since the last look, by id. */
function questions(): number[] {
	const ids = asked.mock.calls.map(([, args]) =>
		Number((args as { founder: string }).founder.replace('host', '')),
	)
	asked.mockClear()
	return ids.sort((a, b) => a - b)
}

function nextRound(rooms = ROOMS): number[] {
	vi.advanceTimersByTime(RECHECK_EVERY)
	recheckGames(rooms)
	return questions()
}

describe('rechecking how long games have been going', () => {
	let visibility: DocumentVisibilityState

	beforeEach(() => {
		day += 24 * 60 * MINUTE
		vi.useFakeTimers()
		vi.setSystemTime(day)
		visibility = 'visible'
		Object.defineProperty(document, 'visibilityState', {
			configurable: true,
			get: () => visibility,
		})
		asked.mockReset()
		asked.mockResolvedValue(undefined)
		hosts()
		// Started a minute apart, so the longest running are 4, 3, 5 and 1, 2.
		const going = new Set<string>()
		for (const id of [4, 3, 5, 1, 2]) {
			noteRunning(going.add(key(id)), () => true)
			vi.advanceTimersByTime(MINUTE)
		}
	})

	afterEach(() => {
		noteRunning(new Set(), () => true)
		vi.useRealTimers()
	})

	test('asks the longest PvE and the longest PvP game, once a period', () => {
		expect(nextRound()).toEqual([1, 4])

		vi.advanceTimersByTime(RECHECK_EVERY - 1)
		recheckGames(ROOMS)
		expect(questions()).toEqual([])
	})

	test('games that really are the longest do not hold up the rest', () => {
		expect(nextRound()).toEqual([1, 4])
		noteToldStart(TEST_SERVER, 1, 90 * 60)
		noteToldStart(TEST_SERVER, 4, 80 * 60)

		expect(nextRound()).toEqual([2, 3])
		expect(nextRound()).toEqual([1, 5])
	})

	test('a room on its own is not asked two rounds running', () => {
		const alone = PVE.slice(0, 1)
		expect(nextRound(alone)).toEqual([1])
		expect(nextRound(alone)).toEqual([])
		expect(nextRound(alone)).toEqual([1])
	})

	test('a hidden window asks nobody, and asks once it is back', () => {
		visibility = 'hidden'
		expect(nextRound()).toEqual([])

		visibility = 'visible'
		recheckGames(ROOMS)
		expect(questions()).toEqual([1, 4])
	})

	test('a person who hosts is not sent the question', () => {
		hosts([1])
		expect(nextRound()).toEqual([2, 4])
		expect(nextRound()).toEqual([3])
	})

	test('a hover asks again once the last answer is old', () => {
		const hover = () => {
			askAboutGame(TEST_SERVER, key(1), 'host1')
			vi.advanceTimersByTime(MINUTE)
			return questions()
		}
		noteToldStart(TEST_SERVER, 1, 60)
		expect(hover()).toEqual([])

		vi.advanceTimersByTime(RECHECK_EVERY)
		expect(hover()).toEqual([1])
	})
})

describe('watching games start and end', () => {
	/** Room 1 as a login hands it over, with its game going. */
	const login = () =>
		onlySession({
			...emptyServer(),
			phase: 'ready',
			users: { host1: { status: { inGame: true } } } as unknown as Record<
				string,
				UserView
			>,
			battles: { 1: room(1, 'Raptors PvE').battle },
		})
	const setInGame = (inGame: boolean) =>
		setLobby('servers', TEST_SERVER, 'users', 'host1', 'status', {
			inGame,
		})
	let stop: () => void

	beforeEach(() => {
		day += 24 * 60 * MINUTE
		vi.useFakeTimers()
		vi.setSystemTime(day)
		login()
		stop = createRoot((dispose) => {
			watchGames()
			return dispose
		})
	})

	afterEach(() => {
		stop()
		noteRunning(new Set(), () => true)
		vi.useRealTimers()
	})

	test('a game that ends and restarts with no list open is timed afresh', () => {
		expect(running()[key(1)]).toEqual({ since: day, exact: false })

		vi.advanceTimersByTime(40 * MINUTE)
		setInGame(false)
		expect(running()[key(1)]).toBeUndefined()

		vi.advanceTimersByTime(5 * MINUTE)
		setInGame(true)
		expect(running()[key(1)]).toEqual({
			since: day + 45 * MINUTE,
			exact: true,
		})
	})

	test('a session that dropped gives only a floor once it is back', () => {
		onlySession(emptyServer())
		vi.advanceTimersByTime(MINUTE)
		login()
		expect(running()[key(1)]).toEqual({ since: day + MINUTE, exact: false })
	})
})
