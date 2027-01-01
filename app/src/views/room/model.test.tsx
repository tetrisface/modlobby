import { MemoryRouter, Route } from '@solidjs/router'
import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { createSignal } from 'solid-js'
import { reconcile } from 'solid-js/store'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import type { BotView } from '../../ipc/bindings/BotView'
import type { GameOptions } from '../../ipc/bindings/GameOptions'
import type { ModOption } from '../../ipc/bindings/ModOption'
import type { Settings } from '../../ipc/bindings/Settings'
import type { VacancyView } from '../../ipc/bindings/VacancyView'
import { clearRoom, pushLine } from '../../store/chat'
import { setWindowSeen } from '../../store/launch'
import { setOver } from '../../store/overlay'
import { setSettingsSignal } from '../../store/settings'
import { emptyLobby, setLobby } from '../../store/lobby'
import { applyDelta } from '../../store/apply'
import { TEST_SERVER, seedSession } from '../../store/testing'
import { PlayerMenu } from '../../components/PlayerMenu'
import { lanCaps } from '../../lan/lan'
import { Room } from '../Room'
import {
	ALONE,
	SERVED,
	battle,
	bot,
	fakeRoom,
	myBattle,
	recordingIo,
	user,
	type Calls,
} from './fixture'
import { status } from './fixture'
import { RoomProvider, type RoomModel } from './model'

/**
 * The room, drawn with nothing behind it.
 *
 * This is what the seam is for: the whole battle room -- teams, seats, the
 * minimap, BAR's settings table -- rendered from plain values and a recording
 * `io`, with no session, no `lobby` store and no Tauri answering anything the
 * room actually asks of its room. What is mocked below is only the calls that
 * take what they need as arguments and would give the same answer either way.
 */
vi.mock('@tauri-apps/api/core', () => ({
	invoke: vi.fn(),
	convertFileSrc: (path: string, scheme: string) => `${scheme}://${path}`,
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }))

const OPTIONS: ModOption[] = [
	{ key: 'options', name: 'Options', desc: '', type: 'section', weight: 1 },
	{
		key: 'ranked_game',
		name: 'Ranked',
		desc: 'Counts towards rating',
		type: 'bool',
		section: 'options',
		def: true,
	},
	// Left on its default, so a tab has something unchanged to reveal.
	{
		key: 'deathmode',
		name: 'Deathmode',
		desc: '',
		type: 'bool',
		section: 'options',
		def: false,
	},
]

/** The names on the player rows inside one part of the page. */
function named(container: HTMLElement, within: string): string[] {
	return [...container.querySelectorAll(`${within} .pname`)].map(
		(cell) => cell.textContent ?? '',
	)
}

/** The labels of the buttons inside one part of the page. */
function buttons(container: HTMLElement, within: string): string[] {
	const host = container.querySelector(within)
	if (host === null) return []
	return [...host.querySelectorAll('button')].map((b) => b.textContent ?? '')
}

/** Lets awaited answers reach the component and the DOM. */
async function settle() {
	for (let turn = 0; turn < 8; turn++) await Promise.resolve()
}

beforeEach(() => {
	vi.mocked(invoke).mockImplementation(async (command: string) => {
		switch (command) {
			case 'game_modoptions':
				return { version: battle().gameName, installed: true, options: OPTIONS }
			case 'game_ais':
				return [{ name: 'BARb', desc: '' }]
			case 'game_unit_names':
				return []
			case 'engine_def_tags':
				return { weapon: [] }
			default:
				return null
		}
	})
})

afterEach(() => {
	cleanup()
	vi.clearAllMocks()
	// The engine tests below write the mirrored state; nothing else here does.
	setLobby(reconcile(emptyLobby()))
	setWindowSeen(null)
})

/** Where Escape goes; the list itself is not what is under test here. */
const BattleList = () => <p class='battle-list' />

async function open(model: RoomModel) {
	const result = render(() => (
		<MemoryRouter
			root={(props) => (
				<RoomProvider value={model}>{props.children}</RoomProvider>
			)}
		>
			<Route path='/' component={Room} />
			<Route path='/battles' component={BattleList} />
		</MemoryRouter>
	))
	await settle()
	return result
}

/** The menu lives beside the page, as in the app; what it knows of people
 *  it reads off the lobby store. */
async function openWithMenu(model: RoomModel) {
	seedSession({
		me: 'me',
		myBattle: myBattle({ boss: 'me' }),
		users: { alice: user('alice') },
	})
	const result = render(() => (
		<MemoryRouter
			root={(props) => (
				<RoomProvider value={model}>
					{props.children}
					<PlayerMenu />
				</RoomProvider>
			)}
		>
			<Route path='/' component={Room} />
			<Route path='/battles' component={BattleList} />
		</MemoryRouter>
	))
	await settle()
	return result
}

/** A room of one's own: one human, one AI on the other side, nobody in charge. */
function alone(calls: Calls): RoomModel {
	return fakeRoom({
		caps: ALONE,
		log: '#skirmish',
		battle: () =>
			battle({ title: 'Skirmish', founder: 'me', bots: [bot('BARb')] }),
		my: () => myBattle({ scriptTags: { 'game/modoptions/ranked_game': '0' } }),
		users: () => ({ me: user('me') }),
		io: recordingIo(calls),
	})
}

/** Me on the first team, an AI on the third: the second is an empty gap. */
function gapped(): RoomModel {
	return fakeRoom({
		caps: ALONE,
		battle: () =>
			battle({
				bots: [
					bot('BARb', {
						status: status({ allyTeam: 2, team: 1, sync: 'bot' }),
					}),
				],
			}),
		users: () => ({
			me: user('me', { battleStatus: status({ allyTeam: 0 }) }),
		}),
	})
}

describe('a room whose game is still being downloaded', () => {
	const GAME = battle().gameName
	const OLDER = 'Beyond All Reason test-31000'
	const NONE: GameOptions = { version: null, installed: false, options: [] }

	/**
	 * The disk answers for the game only once it lands; until then it has
	 * `before`. A plain flag, so that nothing here is told by it: only
	 * `content` says so, as in the app.
	 */
	function arriving(before: GameOptions = NONE) {
		let onDisk = false
		vi.mocked(invoke).mockImplementation(async (command: string) => {
			if (command === 'game_modoptions')
				return onDisk
					? { version: GAME, installed: true, options: OPTIONS }
					: before
			if (command === 'game_ais')
				return [
					{ name: 'BARb', lua: false },
					...(onDisk ? [{ name: 'RaptorsAI', lua: true }] : []),
				]
			return command === 'engine_def_tags' ? { weapon: [] } : null
		})
		const [game, setGame] = createSignal(false)
		return {
			content: () => ({
				engine: true,
				game: game(),
				map: true,
				held: false,
			}),
			land: async () => {
				onDisk = true
				setGame(true)
				await settle()
			},
		}
	}
	const tabs = (container: HTMLElement) =>
		[...container.querySelectorAll('.setup-tab')].map((tab) =>
			tab.textContent?.trim(),
		)
	const source = (container: HTMLElement) =>
		container.querySelector('.setup-source')?.textContent ?? null

	test('shows the settings of the version that stands in, and says whose they are', async () => {
		const { content, land } = arriving({
			version: OLDER,
			installed: false,
			options: OPTIONS,
		})
		const { container } = await open(fakeRoom({ content }))
		expect(tabs(container)).toContain('Options')
		expect(source(container)).toContain('test-31000 until test-31134')

		await land()
		expect(tabs(container)).toContain('Options')
		expect(source(container)).toBeNull()
	})

	test('with no version here, shows what the lobby holds by key, and why', async () => {
		const { content, land } = arriving()
		const { container } = await open(
			fakeRoom({
				content,
				my: () =>
					myBattle({ scriptTags: { 'game/modoptions/deathmode': 'x' } }),
			}),
		)
		const row = container.querySelector('[data-key="deathmode"]')
		expect(row?.textContent).toContain('x')
		// Nothing here knows the default, so nothing says it differs from it.
		expect(row?.classList.contains('changed')).toBe(false)
		expect(source(container)).toContain('test-31134 is not installed')

		await land()
		expect(tabs(container)).toContain('Options')
		expect(source(container)).toBeNull()
	})

	test('does not call settings nobody can judge default', async () => {
		const { content } = arriving()
		const { container } = await open(fakeRoom({ content }))
		expect(container.querySelector('.setup')?.textContent).not.toContain(
			"on BAR's default",
		)
	})

	test('fetches no engine for a lobby the app rejoined until pressed, and then the rest', async () => {
		vi.mocked(invoke).mockResolvedValue(null)
		const calls: Calls = []
		const content = () => ({
			engine: false,
			game: true,
			map: false,
			held: true,
		})
		const engines = () =>
			vi
				.mocked(invoke)
				.mock.calls.filter(([command]) => command === 'download_engine')
		const { getByText } = await open(
			fakeRoom({ content, io: recordingIo(calls) }),
		)
		expect(engines()).toHaveLength(0)

		fireEvent.click(getByText('Download the engine'))
		await settle()
		expect(engines()).toHaveLength(1)
		expect(calls).toContainEqual(['downloadMissing', []])
	})

	test("offers the game's own AIs once it lands", async () => {
		const { content, land } = arriving()
		const { container } = await open(fakeRoom({ caps: ALONE, content }))
		fireEvent.click(
			[...container.querySelectorAll('button')].find(
				(button) => button.textContent === 'Add AI',
			)!,
		)
		expect(container.querySelector('.add-ai')?.textContent).not.toContain(
			'RaptorsAI',
		)

		await land()
		expect(container.querySelector('.add-ai')?.textContent).toContain(
			'RaptorsAI',
		)
	})
})

describe('a room whose game cannot be played here', () => {
	/** What macOS gets for a room on the server: watch and talk, nothing else. */
	function watching(): RoomModel {
		return fakeRoom({
			caps: { ...SERVED, plays: false },
			battle: () => battle({ bots: [bot('BARb')] }),
			users: () => ({ me: user('me') }),
		})
	}

	test('offers no seat at all, rather than one that fails', async () => {
		const { container, getByText } = await open(watching())

		expect(container.querySelector('.seat select')).toBeNull()
		expect(getByText(/Spectating/)).toBeTruthy()
	})

	test('and the room itself is still there to read', async () => {
		const { container } = await open(watching())

		// The point of allowing this at all: the teams, the map and the chat are
		// what a lobby is for, and none of them start an engine.
		expect(container.querySelectorAll('.team').length).toBeGreaterThan(0)
		expect(named(container, '.team')).toContain('BARb')
	})
})

describe('choosing a team', () => {
	test('an empty team between two full ones can still be taken', async () => {
		const { container } = await open(gapped())

		const picker = container.querySelector<HTMLSelectElement>('.seat select')
		const offered = [...(picker?.options ?? [])].map((o) => o.textContent)
		// Team 2 is empty and sits below an occupied team 3. It used to be
		// missing entirely: the list was the teams in use plus one past the top.
		// The roster already draws it, so it is joined, not new; only the team
		// past everything drawn is.
		expect(offered).toContain('Join team 2')
		expect(offered).toContain('Join team 3')
		expect(offered.filter((label) => label?.startsWith('New'))).toEqual([
			'New team 4',
		])
	})

	test('the team you are on reads as yours, not as one to join', async () => {
		const { container } = await open(gapped())

		const picker = container.querySelector<HTMLSelectElement>('.seat select')
		const offered = [...(picker?.options ?? [])].map((o) => o.textContent)
		expect(offered[0]).toBe('Team 1')
	})

	/** Me watching; alice and bob on team 1, carol on team 2. */
	function watchingThree(calls: Calls, bots: BotView[]): RoomModel {
		return fakeRoom({
			caps: SERVED,
			battle: () => battle({ members: ['me', 'alice', 'bob', 'carol'], bots }),
			users: () => ({
				me: user('me', { battleStatus: status({ player: false }) }),
				alice: user('alice', { battleStatus: status({ allyTeam: 0 }) }),
				bob: user('bob', { battleStatus: status({ allyTeam: 0, team: 1 }) }),
				carol: user('carol', {
					battleStatus: status({ allyTeam: 1, team: 2 }),
				}),
			}),
			io: recordingIo(calls),
		})
	}

	async function join(container: HTMLElement) {
		const button = [...container.querySelectorAll('.seat button')].find(
			(b) => b.textContent === 'Play',
		)
		expect(button).toBeTruthy()
		fireEvent.click(button as HTMLButtonElement)
		await settle()
	}

	test('Play takes the emptiest side against people', async () => {
		const calls: Calls = []
		const { container } = await open(watchingThree(calls, []))
		await join(container)
		const seat = calls.find(([name]) => name === 'takeSeat')
		expect(seat?.[1][1]).toBe(1)
	})

	test('and the fullest side against AIs, which is where the people are', async () => {
		const calls: Calls = []
		const raptors = bot('RaptorsAI', {
			status: status({ allyTeam: 1, team: 3, sync: 'bot' }),
		})
		const { container } = await open(watchingThree(calls, [raptors]))
		await join(container)
		const seat = calls.find(([name]) => name === 'takeSeat')
		expect(seat?.[1][1]).toBe(0)
	})

	test('in the queue, Play says where you stand and Spectate leaves it', async () => {
		const calls: Calls = []
		const model = watchingThree(calls, [])
		const { container } = await open(
			fakeRoom({
				...model,
				battle: () =>
					battle({
						members: ['me', 'alice', 'bob', 'carol', 'dave'],
						queue: ['dave', 'me'],
					}),
				// Queued is wanting to play.
				my: () => myBattle({ intent: 'play' }),
			}),
		)
		const buttons = [...container.querySelectorAll('.seat button')]
		expect(
			container.querySelector('.seat .posture .play .posture-note')
				?.textContent,
		).toBe('queued 2 of 2')
		const leave = buttons.find((b) => b.textContent === 'Spectate')
		fireEvent.click(leave as HTMLButtonElement)
		await settle()
		expect(calls).toContainEqual(['sayBattle', ['$leaveq']])
	})

	test('the queue and the spectators each take a Join, where we are not', async () => {
		const joined = async (queue: string[], player: boolean) => {
			const calls: Calls = []
			const { container } = await open(
				fakeRoom({
					caps: SERVED,
					battle: () => battle({ members: ['me', 'alice', 'dave'], queue }),
					users: () => ({
						me: user('me', { battleStatus: status({ player }) }),
						alice: user('alice', { battleStatus: status({ allyTeam: 0 }) }),
						dave: user('dave', { battleStatus: status({ player: false }) }),
					}),
					io: recordingIo(calls),
				}),
			)
			const join = (card: string) =>
				container.querySelector<HTMLButtonElement>(
					`.watchers.${card} .team-join`,
				)
			const offered = {
				queue: !!join('queue'),
				spectators: !!join('spectators'),
			}
			const pressed = join('queue') ?? join('spectators')
			if (pressed) fireEvent.click(pressed)
			await settle()
			cleanup()
			return { offered, calls }
		}

		const watching = await joined(['dave'], false)
		expect(watching.offered).toEqual({ queue: true, spectators: false })
		expect(watching.calls).toContainEqual(['sayBattle', ['$joinq']])

		const inLine = await joined(['dave', 'me'], false)
		expect(inLine.offered).toEqual({ queue: false, spectators: true })
		expect(inLine.calls).toContainEqual(['sayBattle', ['$leaveq']])

		const playing = await joined(['dave'], true)
		expect(playing.offered).toEqual({ queue: false, spectators: true })
		expect(playing.calls.map(([name]) => name)).toContain('releaseSeat')
	})

	test('and, with nobody seated yet, the side the AIs are not on', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ bots: [bot('ScavengersAI')] }),
				users: () => ({
					me: user('me', { battleStatus: status({ player: false }) }),
				}),
				io: recordingIo(calls),
			}),
		)
		await join(container)
		const seat = calls.find(([name]) => name === 'takeSeat')
		// The AI sits on team 2 (the fixture's default), so team 1 it is.
		expect(seat?.[1][1]).toBe(0)
	})
})

describe('the seat taken on arrival', () => {
	afterEach(() => setSettingsSignal(null))

	test('is taken once per stay, and again only after leaving', async () => {
		setSettingsSignal({
			play: { joinAs: 'player', lastWasPlayer: true },
		} as unknown as Settings)
		const calls: Calls = []
		const sat = () => calls.filter(([name]) => name === 'takeSeat').length
		// Watching: given up after the seat was taken, or specced by the host.
		const model = fakeRoom({
			caps: SERVED,
			battle: () => battle({ id: 7 }),
			users: () => ({
				me: user('me', { battleStatus: status({ player: false }) }),
			}),
			io: recordingIo(calls),
		})

		await open(model)
		expect(sat()).toBe(1)

		// Back from the battle list, or the room drawn again after a reconnect.
		cleanup()
		await open(model)
		expect(sat()).toBe(1)

		cleanup()
		seedSession({ myBattle: myBattle({ id: 7 }) })
		applyDelta({ type: 'myBattle', data: null }, TEST_SERVER)
		await open(model)
		expect(sat()).toBe(2)
	})
})

describe('copying an AI', () => {
	test('brings its bonus along, said to the host like any bonus', async () => {
		const calls: Calls = []
		const barb = bot('BARb', { status: status({ allyTeam: 1, handicap: 25 }) })
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ bots: [barb] }),
				users: () => ({ me: user('me') }),
				io: recordingIo(calls),
			}),
		)
		fireEvent.click(container.querySelector('.bot-clone') as HTMLElement)
		await settle()

		const added = calls.find(([name]) => name === 'addBot')
		expect(added?.[1][1]).toBe('BARb')
		expect(added?.[1][3]).toBe(1)
		const said = calls.find(([name]) => name === 'sayBattle')
		expect(said?.[1][0]).toMatch(/^!force %\S+ bonus 25$/)
	})

	test('brings its difficulty along, told to the host as its own', async () => {
		const calls: Calls = []
		const barb = bot('BARb', { options: { profile: 'easy' } })
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ bots: [barb] }),
				users: () => ({ me: user('me') }),
				io: recordingIo(calls),
			}),
		)
		expect(container.querySelector('.bot-profile')?.textContent).toBe('easy')
		fireEvent.click(container.querySelector('.bot-clone') as HTMLElement)
		await settle()
		const names = calls.map(([name]) => name)
		expect(names.indexOf('tellBot')).toBeGreaterThan(names.indexOf('addBot'))
		const added = calls.find(([name]) => name === 'addBot')
		const told = calls.find(([name]) => name === 'tellBot')
		expect(told?.[1]).toEqual([added?.[1][0], { profile: 'easy' }])
	})

	test('and says nothing more when there is no bonus to bring', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ bots: [bot('BARb')] }),
				users: () => ({ me: user('me') }),
				io: recordingIo(calls),
			}),
		)
		fireEvent.click(container.querySelector('.bot-clone') as HTMLElement)
		await settle()
		expect(calls.some(([name]) => name === 'addBot')).toBe(true)
		expect(calls.some(([name]) => name === 'sayBattle')).toBe(false)
	})
})

describe('the bonus, from a row to the host', () => {
	/** Me bossing a hosted room, with alice and my BARb in it. */
	function bossed(calls: Calls): RoomModel {
		return fakeRoom({
			caps: SERVED,
			battle: () => battle({ members: ['me', 'alice'], bots: [bot('BARb')] }),
			my: () => myBattle({ boss: 'me' }),
			users: () => ({
				me: user('me'),
				alice: user('alice', {
					battleStatus: status({ allyTeam: 1, team: 2 }),
				}),
			}),
			io: recordingIo(calls),
		})
	}

	async function setBonusOf(container: HTMLElement, name: string) {
		const cell = [...container.querySelectorAll('.pname')].find(
			(c) => c.textContent === name,
		) as HTMLElement
		expect(cell, `a row for ${name}`).toBeTruthy()
		fireEvent.contextMenu(cell, { clientX: 5, clientY: 5 })
		await settle()
		const panel = container.querySelector('.bonus-pick') as HTMLFormElement
		expect(panel, `a bonus slider for ${name}`).toBeTruthy()
		fireEvent.input(panel.querySelector('input[type=number]') as HTMLElement, {
			target: { value: '40' },
		})
		fireEvent.submit(panel)
		await settle()
	}

	test('an AI of ours: one command, said to the host', async () => {
		const calls: Calls = []
		const { container } = await openWithMenu(bossed(calls))
		await setBonusOf(container, 'BARb')
		expect(calls.filter(([name]) => name === 'sayBattle')).toEqual([
			['sayBattle', ['!force %BARb bonus 40']],
		])
	})

	test('a person, by name, as the boss may', async () => {
		const calls: Calls = []
		const { container } = await openWithMenu(bossed(calls))
		await setBonusOf(container, 'alice')
		expect(calls.filter(([name]) => name === 'sayBattle')).toEqual([
			['sayBattle', ['!force alice bonus 40']],
		])
	})

	test('our own seat, from our own row', async () => {
		const calls: Calls = []
		const { container } = await openWithMenu(bossed(calls))
		await setBonusOf(container, 'me')
		expect(calls.filter(([name]) => name === 'sayBattle')).toEqual([
			['sayBattle', ['!force me bonus 40']],
		])
	})

	test("a whole team's bonus is the boss's alone", async () => {
		// Anyone else's would be a vote per row, and SPADS holds one at a time.
		const teamOffersBonus = async (room: RoomModel) => {
			const { container } = await openWithMenu(room)
			const head = container.querySelector('.team-head') as HTMLElement
			fireEvent.contextMenu(head, { clientX: 5, clientY: 5 })
			await settle()
			expect(container.querySelector('.player-menu')).toBeTruthy()
			const offered = container.querySelector('.bonus-pick') !== null
			cleanup()
			return offered
		}
		const room = bossed([])
		expect(await teamOffersBonus(room)).toBe(true)
		expect(
			await teamOffersBonus({ ...room, my: () => myBattle({ boss: 'alice' }) }),
		).toBe(false)
	})

	test('a seated player asks too, in a room somebody else bosses', async () => {
		const calls: Calls = []
		const room = bossed(calls)
		const { container } = await openWithMenu({
			...room,
			my: () => myBattle({ boss: 'alice' }),
		})
		await setBonusOf(container, 'alice')
		expect(calls.filter(([name]) => name === 'sayBattle')).toEqual([
			['sayBattle', ['!force alice bonus 40']],
		])
	})
})

describe('a LAN lobby somebody else opened', () => {
	/** Their lobby: me seated on team 1, the host and their AI on team 2. */
	function guest(calls: Calls): RoomModel {
		return fakeRoom({
			caps: lanCaps(() => false),
			battle: () =>
				battle({
					founder: 'host',
					members: ['host', 'me'],
					bots: [bot('BARb', { owner: 'host' })],
				}),
			users: () => ({
				me: user('me'),
				host: user('host', { battleStatus: status({ allyTeam: 1, team: 1 }) }),
			}),
			io: recordingIo(calls),
		})
	}

	test('offers no setting to change and no row but our own to move', async () => {
		// The room obeys its founder's word alone, and drops anyone else's.
		const { container } = await open(guest([]))

		expect(container.querySelector('.opt input:not([readonly])')).toBeNull()
		expect(container.querySelector('.setup-head .note')?.textContent).toBe(
			'Only the host of this LAN lobby can change settings',
		)
		const movable = [...container.querySelectorAll('.movable .pname')].map(
			(cell) => cell.textContent,
		)
		expect(movable).toEqual(['me'])
	})

	test('names the map without offering to ask for another', async () => {
		// A guest's `!map` is shown as chat and never obeyed.
		const { container, getAllByText } = await open(guest([]))

		expect(getAllByText('Comet Catcher Remake 1.8').length).toBeGreaterThan(0)
		expect(container.querySelector('.card-meta .chat-link')).toBeNull()
	})
})

describe('a room behind the seam', () => {
	test('draws teams, the map and the settings with no server at all', async () => {
		const { container, getByText, getAllByText } = await open(alone([]))

		expect(getByText('Skirmish')).toBeTruthy()
		// On the card, and again in the content chip's tip.
		const map = getAllByText('Comet Catcher Remake 1.8')
		expect(map.some((shown) => !shown.closest('.content-tip'))).toBe(true)
		// The human on team 1 and the AI on team 2, from `lib/roster`'s arrange().
		expect(container.querySelectorAll('.team').length).toBe(2)
		expect(named(container, '.team')).toEqual(['me', 'BARb'])
	})

	test('the chip counts the people watching, the autohost left out', async () => {
		// The server's two spectators are the host bot and us.
		const host = user('Host[EU1][001]', {
			status: {
				inGame: false,
				away: false,
				rank: 0,
				moderator: false,
				bot: true,
			},
			battleStatus: status({ player: false }),
		})
		const me = user('me', { battleStatus: status({ player: false }) })
		const bob = user('bob')
		const { container } = await open(
			fakeRoom({
				battle: () =>
					battle({
						founder: host.name,
						members: [host.name, 'bob', 'me'],
						playerCount: 1,
						spectatorCount: 2,
					}),
				users: () => ({ [host.name]: host, me, bob }),
			}),
		)
		expect(container.querySelector('.chips')?.textContent).toContain(
			'1 player · 1 spectator',
		)
	})

	test('a change goes to the room it was given, not to a server', async () => {
		const calls: Calls = []
		const { container } = await open(alone(calls))

		const box = container.querySelector(
			'.opt input[type=checkbox]',
		) as HTMLInputElement
		expect(box).toBeTruthy()
		fireEvent.change(box, { target: { checked: true } })
		await settle()

		expect(calls).toContainEqual(['setOption', ['ranked_game', '1']])
		// Nothing reached Tauri: `set_option` is the room's, not a bare command.
		expect(vi.mocked(invoke).mock.calls.map(([name]) => name)).not.toContain(
			'set_option',
		)
	})

	test('what only a host can offer is not offered where there is no host', async () => {
		const { container, queryByText } = await open(alone([]))

		// The host bar's commands, the vote buttons and the hosting buttons.
		expect(queryByText('Balance')).toBeNull()
		expect(queryByText('Force start')).toBeNull()
		expect(queryByText('Host a public room')).toBeNull()
		expect(queryByText('Private room')).toBeNull()
		expect(queryByText('Leave room')).toBeNull()
		// Nobody to be ready for. Asked of the seat bar rather than of the page,
		// because a player row's sync icon is titled "Not ready" as well.
		expect(buttons(container, '.seat')).not.toContain('Ready up')
	})

	test('the game is started from here when nobody else will start it', async () => {
		const calls: Calls = []
		const { container } = await open(alone(calls))

		expect(buttons(container, '.card-actions')).toEqual(['Start'])
		fireEvent.click(container.querySelector('.card-actions button')!)
		await settle()
		expect(calls).toContainEqual(['launch', []])
	})

	test('a served room asks its host to start, and the boss tells it', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ boss: 'me' }),
				users: () => ({
					me: user('me', { battleStatus: status({ ready: true }) }),
				}),
				io: recordingIo(calls),
			}),
		)

		// Not `launch`: the host runs the engine, we say a `!` line to it. The
		// card holds the plain start; the host bar keeps only the forced one.
		expect(buttons(container, '.card-actions')).toEqual([
			'Start the game',
			'Leave room',
		])
		fireEvent.click(cardButton(container, 'Start the game'))
		await settle()
		expect(calls).toContainEqual(['sayBattle', ['!start']])
		expect(calls).not.toContainEqual(['launch', []])
		expect(buttons(container, '.host-bar')).not.toContain('Start')
		expect(buttons(container, '.host-bar')).toContain('Force start')
		// A listed room is named for other people, so it offers the pen. Its
		// host is an autohost, which the header leaves to the spectator list.
		expect(container.querySelector('.card-meta')?.textContent).not.toContain(
			'Host',
		)
		expect(container.querySelector('.room-title button')).toBeTruthy()
	})

	test('one of several bosses tells the host to start too', async () => {
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ boss: 'alice,me' }),
				users: () => ({
					me: user('me', { battleStatus: status({ ready: true }) }),
				}),
				io: recordingIo([]),
			}),
		)
		expect(buttons(container, '.card-actions')).toContain('Start the game')
	})

	test('a start the host refuses but would force becomes a force start', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ founder: 'Host', members: ['Host', 'me'] }),
				my: () => myBattle({ boss: 'me' }),
				users: () => ({
					me: user('me', { battleStatus: status({ ready: true }) }),
				}),
				io: recordingIo(calls),
			}),
		)
		const line = (seq: number, from: string, text: string) =>
			pushLine({
				seq,
				room: '#battle',
				from,
				text,
				kind: 'announcement',
				mention: false,
				at: 0,
			})
		const refusal =
			'* Unable to start game, teams are uneven - use !forceStart to bypass'
		// Said before we asked: somebody else's start, not ours.
		line(1, 'Host', refusal)

		// The pressed button stays as pressed, striped, while the host answers.
		const pressedAs = (label: string) => {
			const button = cardButton(container, label)
			expect(button.disabled).toBe(true)
			expect(button.classList.contains('launching')).toBe(true)
		}
		fireEvent.click(cardButton(container, 'Start the game'))
		await settle()
		pressedAs('Start the game')
		line(2, 'someone', refusal)
		pressedAs('Start the game')
		line(3, 'Host', refusal)
		const force = cardButton(container, 'Force start the game')
		expect(force.disabled).toBe(false)
		expect(force.title).toBe('teams are uneven: !forceStart starts it anyway')

		fireEvent.click(force)
		await settle()
		expect(calls).toContainEqual(['sayBattle', ['!forceStart']])
		pressedAs('Force start the game')
		// Refused for what forcing cannot get past: back to a plain start.
		line(4, 'Host', '* Unable to start game, bob is unsynced')
		expect(cardButton(container, 'Start the game').disabled).toBe(false)
		clearRoom('#battle')
	})

	test('a player who is not the boss proposes the start as a vote', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ boss: 'someone' }),
				users: () => ({
					me: user('me', { battleStatus: status({ ready: true }) }),
				}),
				io: recordingIo(calls),
			}),
		)

		expect(buttons(container, '.card-actions')).toEqual([
			'Vote to start',
			'Leave room',
		])
		fireEvent.click(cardButton(container, 'Vote to start'))
		await settle()
		expect(calls).toContainEqual(['sayBattle', ['!cv start']])

		// The boss's bar is the player's too, each command put to a vote.
		expect(
			container.querySelector('.host-bar .filter-label')?.textContent,
		).toBe('Call vote')
		expect(buttons(container, '.host-bar')).toContain('Balance')
		fireEvent.click(
			[...container.querySelectorAll('.host-bar button')].find(
				(button) => button.textContent === 'Balance',
			)!,
		)
		await settle()
		expect(calls).toContainEqual(['sayBattle', ['!cv balance']])
	})

	test('a player alone in a room nobody runs is offered the room, not a vote', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ founder: 'Host', members: ['Host', 'me'] }),
				io: recordingIo(calls),
			}),
		)

		expect(container.querySelector('.host-bar .filter-label')).toBeNull()
		fireEvent.click(
			[...container.querySelectorAll('.host-bar button')].find(
				(button) => button.textContent === 'Boss me',
			)!,
		)
		await settle()
		expect(calls).toContainEqual(['sayBattle', ['!cv boss me']])
	})

	test('a spectator is offered no vote bar, since SPADS gives a spectator no vote', async () => {
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ boss: 'someone' }),
				users: () => ({
					me: user('me', { battleStatus: status({ player: false }) }),
				}),
			}),
		)
		expect(container.querySelector('.host-bar')).toBeNull()
	})

	test('a player who is not ready is asked to ready up before the vote is offered', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ boss: 'someone' }),
				io: recordingIo(calls),
			}),
		)

		expect(buttons(container, '.card-actions')).toEqual(['Ready', 'Leave room'])
		fireEvent.click(cardButton(container, 'Ready'))
		await settle()
		expect(calls).toContainEqual(['setReady', [true]])
		expect(calls).not.toContainEqual(['sayBattle', ['!cv start']])
	})

	test('a spectator sees the start but cannot take it, since SPADS would refuse', async () => {
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				users: () => ({
					me: user('me', { battleStatus: status({ player: false }) }),
				}),
			}),
		)

		const vote = cardButton(container, 'Vote to start')
		expect(vote.disabled).toBe(true)
		expect(vote.getAttribute('title')).toBe('Take a seat first')
	})
})

/** One of the card's buttons, by what it says. */
function cardButton(container: HTMLElement, label: string): HTMLButtonElement {
	const found = [
		...container.querySelectorAll<HTMLButtonElement>('.card-actions button'),
	].find((button) => button.textContent === label)
	if (!found) throw new Error(`no card button reading ${label}`)
	return found
}

/** The Tauri commands that have been asked for, in order. */
const invoked = () => vi.mocked(invoke).mock.calls.map(([name]) => name)

describe('while our own engine is running', () => {
	beforeEach(() => {
		setLobby('engine', { state: 'running', pid: 1, replay: false })
		setWindowSeen(1)
	})

	test('until it has a window, the column waits and nothing in it acts', async () => {
		setWindowSeen(null)
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ boss: 'me' }),
				io: recordingIo([]),
			}),
		)
		expect(buttons(container, '.card-actions')).toEqual([
			'Loading the game',
			'Leave room',
		])
		expect(cardButton(container, 'Loading the game').disabled).toBe(true)
		expect(cardButton(container, 'Leave room').disabled).toBe(true)

		setWindowSeen(1)
		await settle()
		expect(buttons(container, '.card-actions')).toEqual([
			'Back to game',
			'Leave room',
			'Leave game',
			'Quit',
		])
	})

	test('a served room holds every way out, in one column', async () => {
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ boss: 'me' }),
				io: recordingIo([]),
			}),
		)
		expect(buttons(container, '.card-actions')).toEqual([
			'Back to game',
			'Leave room',
			'Leave game',
			'Quit',
		])
	})

	test('a replay of ours, loading or not, leaves the game to be joined', async () => {
		setLobby('engine', { state: 'running', pid: 1, replay: true })
		setWindowSeen(null)
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				running: () => ({
					id: 1,
					ip: '',
					port: 0,
					added: false,
					playingWith: null,
					vacated: [],
				}),
			}),
		)
		expect(buttons(container, '.card-actions')).toEqual([
			'Spectate the game',
			'Leave room',
		])
	})

	test("a room of one's own has no room to leave, and the rest still", async () => {
		const { container } = await open(alone([]))
		expect(buttons(container, '.card-actions')).toEqual([
			'Back to game',
			'Leave game',
			'Quit',
		])
	})

	test('Leave game asks before it acts', async () => {
		const { container } = await open(alone([]))

		fireEvent.click(cardButton(container, 'Leave game'))
		await settle()
		expect(cardButton(container, 'End the game?')).toBeTruthy()
		expect(invoked()).not.toContain('stop_game')

		fireEvent.click(cardButton(container, 'End the game?'))
		await settle()
		expect(invoked().filter((name) => name === 'stop_game')).toHaveLength(1)
		expect(cardButton(container, 'Leave game')).toBeTruthy()
	})

	test('arming Quit disarms Leave game', async () => {
		const { container } = await open(alone([]))

		fireEvent.click(cardButton(container, 'Leave game'))
		fireEvent.click(cardButton(container, 'Quit'))
		await settle()
		expect(cardButton(container, 'Quit everything?')).toBeTruthy()
		expect(cardButton(container, 'Leave game')).toBeTruthy()
		expect(invoked()).not.toContain('stop_game')
		expect(invoked()).not.toContain('quit_all')
	})
})

describe('Escape in a room', () => {
	afterEach(() => setOver(false))

	async function pressEscape() {
		fireEvent.keyDown(document.body, { key: 'Escape' })
		await settle()
	}
	const onList = (container: HTMLElement) =>
		container.querySelector('.battle-list') !== null

	test('goes back to the battle list, still in the room', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({ caps: SERVED, io: recordingIo(calls) }),
		)
		await pressEscape()
		expect(onList(container)).toBe(true)
		expect(calls.map(([name]) => name)).not.toContain('leaveBattle')
	})

	test("over a game it is the game's, not the room's", async () => {
		setOver(true)
		const { container } = await open(fakeRoom({ caps: SERVED }))
		await pressEscape()
		expect(onList(container)).toBe(false)
	})

	test("a room of one's own was never on the list", async () => {
		const { container } = await open(alone([]))
		await pressEscape()
		expect(onList(container)).toBe(false)
	})

	test('an open menu takes the press, and only the menu closes', async () => {
		const { container } = await openWithMenu(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ members: ['me', 'alice'] }),
				users: () => ({ me: user('me'), alice: user('alice') }),
			}),
		)
		const alice = [...container.querySelectorAll('.pname')].find(
			(cell) => cell.textContent === 'alice',
		) as HTMLElement
		fireEvent.contextMenu(alice, { clientX: 5, clientY: 5 })
		await settle()
		expect(container.querySelector('.player-menu')).toBeTruthy()

		await pressEscape()
		expect(container.querySelector('.player-menu')).toBeNull()
		expect(onList(container)).toBe(false)
	})

	test('a sheet over the room keeps it, though it does not close on it', async () => {
		const { container } = await open(fakeRoom({ caps: SERVED }))
		const add = [...container.querySelectorAll('button')].find(
			(button) => button.textContent === 'Add AI',
		) as HTMLElement
		fireEvent.click(add)
		await settle()
		expect(container.querySelector('.sheet')).toBeTruthy()

		await pressEscape()
		expect(onList(container)).toBe(false)
	})
})

describe('the setup pane', () => {
	/** The strip's button for a tab; its text is the name and then a badge. */
	function setupTab(container: HTMLElement, name: string): HTMLButtonElement {
		const found = [
			...container.querySelectorAll<HTMLButtonElement>('.setup-tab'),
		].find((button) => button.textContent?.startsWith(name))
		if (!found) throw new Error(`no tab ${name}`)
		return found
	}
	/** The list's foot: its Show or Sort control, and one choice in it. */
	type BarName = 'Show' | 'Sort' | 'Group'
	const bar = (container: HTMLElement, name: BarName) =>
		container.querySelector<HTMLElement>(`.setup-bar [aria-label='${name}']`)!
	const choice = (container: HTMLElement, name: BarName, label: string) =>
		[...bar(container, name).querySelectorAll('button')].find(
			(button) => button.textContent === label,
		)!
	const pressed = (container: HTMLElement, label: string) =>
		choice(container, 'Show', label).getAttribute('aria-pressed') === 'true'
	/** The overview beside the list: every heading in it, and the one marked. */
	const overview = (container: HTMLElement) =>
		[...container.querySelectorAll('.groups .group')].map(
			(button) => button.textContent,
		)
	const marked = (container: HTMLElement) =>
		container.querySelector('.groups .group.on')?.textContent ?? ''
	const sections = (container: HTMLElement) =>
		[
			...container.querySelectorAll(
				'.setup-detail .setup-section > span:first-child',
			),
		].map((span) => span.textContent)
	const rows = (container: HTMLElement) =>
		container.querySelectorAll('.setup-detail .opt').length

	test('showing all reveals rows in place, and holds in every tab', async () => {
		const { container } = await open(alone([]))
		fireEvent.click(setupTab(container, 'Options'))
		await settle()
		expect(sections(container)).toEqual(['General'])
		expect(rows(container)).toBe(1)

		fireEvent.click(choice(container, 'Show', 'All'))
		await settle()
		expect(pressed(container, 'All')).toBe(true)
		expect(sections(container)).toEqual(['General'])
		expect(rows(container)).toBe(2)
		expect(container.querySelector('.slot-grid')).toBeNull()

		// One choice for every tab: another one opens on it too.
		fireEvent.click(setupTab(container, 'Modding'))
		await settle()
		expect(pressed(container, 'All')).toBe(true)
		fireEvent.click(setupTab(container, 'Options'))
		await settle()

		fireEvent.click(choice(container, 'Show', 'Changed'))
		await settle()
		expect(pressed(container, 'Changed')).toBe(true)
		expect(rows(container)).toBe(1)
	})

	test('grouped by nothing, the rows are one list with no headings', async () => {
		const { container } = await open(alone([]))
		fireEvent.click(setupTab(container, 'Options'))
		fireEvent.click(choice(container, 'Show', 'All'))
		await settle()
		expect(sections(container)).toEqual(['General'])

		fireEvent.click(choice(container, 'Group', 'None'))
		await settle()
		expect(sections(container)).toEqual([])
		expect(rows(container)).toBe(2)
		// Nothing headed, so nothing for an overview to name.
		expect(container.querySelector('.groups')).toBeNull()

		fireEvent.click(choice(container, 'Group', 'Section'))
		await settle()
		expect(sections(container)).toEqual(['General'])
	})

	test('Modding shows its slots as the same rows everywhere, with room for a new tweak', async () => {
		const slotKeys = () =>
			[...container.querySelectorAll('.setup-detail .opt.tweak .k')].map(
				(key) => key.textContent,
			)
		const { container } = await open(alone([]))
		fireEvent.click(setupTab(container, 'Modding'))
		await settle()
		// Nothing is changed, and each kind still offers the slot its next tweak goes to.
		expect(sections(container)).toEqual(['Tweak slots'])
		// In the order BAR runs them: every tweakunits before any tweakdefs.
		expect(slotKeys()).toEqual(['tweakunits', 'tweakdefs'])
		expect(setupTab(container, 'Modding').querySelector('.badge')).toBeNull()

		fireEvent.click(choice(container, 'Show', 'All'))
		await settle()
		expect(sections(container)).toEqual(['Tweak slots'])
		expect(slotKeys()).toHaveLength(20)
		expect(container.querySelector('.setup-drafts')?.textContent).toBe('Editor')
	})

	test('the overview names the headings in the list, no counts, and goes to one', async () => {
		const { container } = await open(alone([]))
		fireEvent.click(setupTab(container, 'Modding'))
		await settle()
		expect(overview(container)).toEqual(['Tweak slots'])
		expect(marked(container)).toBe('Tweak slots')

		fireEvent.click(setupTab(container, 'Options'))
		fireEvent.click(choice(container, 'Show', 'All'))
		await settle()
		expect(overview(container)).toEqual(sections(container))
		const last = overview(container).at(-1)!
		fireEvent.click(
			[...container.querySelectorAll<HTMLButtonElement>('.groups .group')].at(
				-1,
			)!,
		)
		await settle()
		expect(marked(container)).toBe(last)
	})
})

describe('the faction picker', () => {
	test('each option carries its mark beside a plain label', async () => {
		const { container } = await open(
			fakeRoom({ caps: SERVED, io: recordingIo([]) }),
		)
		const options = [
			...container.querySelectorAll<HTMLOptionElement>(
				'.seat .select-iconed option',
			),
		]
		expect(options.map((o) => o.textContent?.trim())).toEqual([
			'Armada',
			'Cortex',
			'Legion',
			'Random',
		])
		for (const option of options)
			expect(option.querySelector('svg.icon.side')).not.toBeNull()
	})
})

describe('a seat on its way', () => {
	test('shows at once, and the hold by the flood window drains under it', async () => {
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				// Our seat is on its way, and the flood window holds it a moment.
				my: () =>
					myBattle({
						intent: 'play',
						seatOnItsWay: { player: true, allyTeam: 0 },
						heldUntilMs: Date.now() + 5000,
					}),
			}),
		)
		const play = [...container.querySelectorAll('.choice.posture button')].find(
			(b) => b.textContent?.startsWith('Play'),
		) as HTMLButtonElement
		expect(play.classList).toContain('on')
		expect(play.classList).toContain('pending')
		expect(play.classList).toContain('held')
		expect(play.title).toMatch(/Held a moment/)
		// The team picker shows the seat asked for.
		const picker = container.querySelector('.seat select') as HTMLSelectElement
		expect(picker.value).toBe('0')
	})
})

describe('readying up', () => {
	test('a ready asked for shows at once, and a second press changes the wish', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				// The server still shows us unready; our ready is on its way.
				my: () => myBattle({ intent: 'ready', readyOnItsWay: true }),
				io: recordingIo(calls),
			}),
		)

		const button = [...container.querySelectorAll('.seat button')].find(
			(b) => b.textContent === 'Ready',
		) as HTMLButtonElement
		expect(button.classList).toContain('pending')
		fireEvent.click(button)
		await settle()
		expect(calls).toContainEqual(['setReady', [false]])
		// The card's copy of the toggle shows the same wish, on its way.
		expect(cardButton(container, 'Ready').classList).toContain('pending')
	})

	test('a boss who is not ready is asked to ready up before starting', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ boss: 'me' }),
				io: recordingIo(calls),
			}),
		)

		// SPADS refuses `!start` while a seated player is unready, the boss too.
		expect(buttons(container, '.card-actions')[0]).toBe('Ready')
		fireEvent.click(cardButton(container, 'Ready'))
		await settle()
		expect(calls).toContainEqual(['setReady', [true]])
	})

	test('the last one unready is told so, and the card calls louder', async () => {
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ members: ['me', 'alice'] }),
				users: () => ({
					me: user('me'),
					alice: user('alice', { battleStatus: status({ ready: true }) }),
				}),
				my: () => myBattle({ intent: 'play' }),
			}),
		)

		const segment = container.querySelector('.seat .posture .ready')!
		expect(segment.classList).toContain('waiting')
		expect(segment.getAttribute('title')).toBe('Everyone else is ready')
		expect(cardButton(container, 'Ready').classList).toContain('waiting')
	})

	test('queued, a ready can be given in advance for when a seat frees', async () => {
		const calls: Calls = []
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ members: ['me'], queue: ['me'] }),
				users: () => ({
					me: user('me', { battleStatus: status({ player: false }) }),
				}),
				my: () => myBattle({ intent: 'play' }),
				io: recordingIo(calls),
			}),
		)

		// The same Ready segment: pressed while queued, it waits for the seat.
		const segment = container.querySelector<HTMLButtonElement>(
			'.seat .posture .ready',
		)!
		expect(segment.getAttribute('title')).toContain('the moment the queue')
		fireEvent.click(segment)
		await settle()
		expect(calls).toContainEqual(['setReady', [true]])
	})

	test('a joinas turns watching the game into playing it with them', async () => {
		const label = async (playingWith: string[] | null) => {
			const { container } = await open(
				fakeRoom({
					caps: SERVED,
					running: () => ({
						id: 1,
						ip: '',
						port: 0,
						added: false,
						playingWith,
						vacated: [],
					}),
				}),
			)
			return container.querySelector('.card-actions .primary')?.textContent
		}

		expect(await label(null)).toBe('Spectate the game')
		// In, before the host has said whose ID it is.
		expect(await label([])).toBe('Play the game')
		expect(await label(['alice', 'bob'])).toBe(
			'Play together with alice and bob',
		)
	})

	test('joining says how long the game has been going, when that is known', async () => {
		const label = async (
			exact: boolean,
			playingWith: string[] | null = null,
		) => {
			const { container } = await open(
				fakeRoom({
					caps: SERVED,
					running: () => ({
						id: 1,
						ip: '',
						port: 0,
						added: false,
						playingWith,
						vacated: [],
					}),
					// Half a second either side of 65 s, so a slow render stays on 01:05.
					started: () => ({ since: Date.now() - 65_500, exact }),
				}),
			)
			return container.querySelector('.card-actions .primary')?.textContent
		}

		expect(await label(true)).toBe('Spectate the game [01:05]')
		expect(await label(true, ['alice'])).toBe(
			'Play together with alice [01:05]',
		)
		// A floor from the battle list is not a time to show here.
		expect(await label(false)).toBe('Spectate the game')
	})

	describe('leavers', () => {
		/** Settings' two switches: PvE rooms, and every other room. */
		const showing = (pve: boolean, pvp: boolean) =>
			setSettingsSignal({
				play: { showLeaversPve: pve, showLeaversPvp: pvp },
			} as unknown as Settings)
		afterEach(() => setSettingsSignal(null))

		const walkedIn = (title: string, vacated: VacancyView[]) =>
			open(
				fakeRoom({
					caps: SERVED,
					battle: () => battle({ title, members: ['me', 'carol'] }),
					users: () => ({
						me: user('me', { battleStatus: status({ player: false }) }),
						carol: user('carol', { battleStatus: status({ allyTeam: 1 }) }),
					}),
					running: () => ({
						id: 1,
						ip: '',
						port: 0,
						added: false,
						playingWith: null,
						vacated,
					}),
				}),
			)
		const ghosts = (container: HTMLElement) =>
			[...container.querySelectorAll('.player.ghost')].map(
				(row) => row.textContent,
			)

		test('a player gone from the game is drawn as a ghost on their team', async () => {
			showing(true, true)
			const { container } = await walkedIn('Room', [
				{ name: 'alice', allyTeam: 1 },
				// Back in the room and seated, carol's own row stands for her.
				{ name: 'carol', allyTeam: 1 },
			])

			expect(ghosts(container)).toEqual(['alice'])
			const row = container.querySelector('.player.ghost')!
			expect(row.closest('.team')?.getAttribute('data-ally')).toBe('1')
		})

		test('a team that left whole is drawn apart, with no drop or seat', async () => {
			showing(true, true)
			const { container } = await walkedIn('Room', [
				{ name: 'fred', allyTeam: null },
			])

			const cards = [...container.querySelectorAll('.team')]
			expect(
				cards.map((card) => card.querySelector('.name')?.textContent),
			).toEqual(['Team 1', 'Team 2', 'Left the game'])
			const apart = cards[2]!
			expect(apart.hasAttribute('data-ally')).toBe(false)
			expect(apart.querySelector('.team-join')).toBeNull()
			expect(ghosts(apart as HTMLElement)).toEqual(['fred'])
		})

		test('drawn by default in a PvE room only', async () => {
			const left = [{ name: 'alice', allyTeam: 1 }]
			showing(true, false)
			expect(ghosts((await walkedIn('Coop vs AI', left)).container)).toEqual([
				'alice',
			])
			cleanup()
			expect(ghosts((await walkedIn('Room', left)).container)).toEqual([])
		})
	})

	test('during a game, the ready offered is one for the next', async () => {
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				my: () => myBattle({ intent: 'play' }),
				running: () => ({
					id: 1,
					ip: '',
					port: 0,
					added: true,
					playingWith: null,
					vacated: [],
				}),
			}),
		)

		expect(
			container.querySelector('.seat .posture .ready .posture-note')
				?.textContent,
		).toBe('next game')
		expect(
			container.querySelector('.seat .posture .ready')?.getAttribute('title'),
		).toBe('Ready for the next game')
	})

	test('during a game, Ready is pressed the same seated or watching', async () => {
		const running = () => ({
			id: 1,
			ip: '',
			port: 0,
			added: true,
			playingWith: null,
			vacated: [],
		})
		const press = async (player: boolean) => {
			const calls: Calls = []
			const { container } = await open(
				fakeRoom({
					caps: SERVED,
					running,
					users: () => ({
						me: user('me', { battleStatus: status({ player }) }),
					}),
					my: () => myBattle({ intent: player ? 'play' : 'spectate' }),
					io: recordingIo(calls),
				}),
			)
			fireEvent.click(
				container.querySelector('.seat .posture .ready') as HTMLElement,
			)
			await settle()
			cleanup()
			return calls.filter(
				([name]) => name === 'takeSeat' || name.endsWith('Ready'),
			)
		}
		// The session makes either a ready for the next game.
		expect(await press(true)).toEqual([['setReady', [true]]])
		const sat = await press(false)
		expect(sat.map(([name]) => name)).toEqual(['takeSeat'])
		expect(sat[0]?.[1].at(-1)).toBe(true)
	})

	test('queued mid-game, Ready says it waits on the queue', async () => {
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				running: () => ({
					id: 1,
					ip: '',
					port: 0,
					added: true,
					playingWith: null,
					vacated: [],
				}),
				battle: () => battle({ members: ['me'], queue: ['me'] }),
				users: () => ({
					me: user('me', { battleStatus: status({ player: false }) }),
				}),
				my: () => myBattle({ intent: 'readyNext' }),
			}),
		)
		const ready = container.querySelector('.seat .posture .ready')
		expect(ready?.querySelector('.posture-note')?.textContent).toBe(
			'when seated',
		)
		expect(ready?.getAttribute('title')).toBe(
			'Ready the moment the queue seats you. Press to take it back',
		)
	})
})

describe('our party in the roster', () => {
	test('marks who is in it with us, seated or watching, and nobody else', async () => {
		seedSession({
			me: 'me',
			myBattle: myBattle(),
			parties: {
				mine: { id: 'P1', members: ['me', 'alice', 'dave'], invited: [] },
				invites: [],
			},
		})
		const { container } = await open(
			fakeRoom({
				caps: SERVED,
				battle: () => battle({ members: ['me', 'alice', 'bob', 'dave'] }),
				users: () => ({
					me: user('me'),
					alice: user('alice', { battleStatus: status({ team: 1 }) }),
					bob: user('bob', { battleStatus: status({ team: 2 }) }),
					dave: user('dave', { battleStatus: status({ player: false }) }),
				}),
			}),
		)
		const marked = [
			...container.querySelectorAll('use[href="#mark-friends"]'),
		].map(
			(use) =>
				use.closest('.player, .watcher')?.querySelector('.pname')?.textContent,
		)
		expect(marked).toEqual(['alice', 'dave'])
	})
})
