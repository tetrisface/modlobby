import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { afterEach, describe, expect, test, vi } from 'vitest'
import type { BotView } from '../ipc/bindings/BotView'
import type { PartiesView } from '../ipc/bindings/PartiesView'
import type { Settings } from '../ipc/bindings/Settings'
import type { VacancyView } from '../ipc/bindings/VacancyView'
import { emptyLobby, setLobby } from '../store/lobby'
import { setSettingsSignal } from '../store/settings'
import { TEST_SERVER, seedSession } from '../store/testing'
import { battle, bot, myBattle, status, user } from '../views/room/fixture'
import {
	PlayerMenu,
	showBotMenu,
	showPlayerMenu,
	showTeamMenu,
	type Bonus,
	type Moves,
} from './PlayerMenu'

vi.mock('@tauri-apps/api/core', () => ({
	invoke: vi.fn(),
	convertFileSrc: (path: string) => path,
}))

afterEach(cleanup)

const BOT: BotView = {
	name: 'BARb(1)',
	owner: 'me',
	status: {
		ready: true,
		team: 1,
		allyTeam: 1,
		player: true,
		handicap: 25,
		sync: 'bot',
		side: 0,
	},
	teamColour: 0,
	ai: 'BARb',
	options: {},
}

/** A pointer event as the rows hand it over. */
function press(): MouseEvent {
	return new MouseEvent('contextmenu', { clientX: 10, clientY: 20 })
}

const MOVES: Moves = { teams: [0, 1], on: 1, to: () => Promise.resolve() }

function bonus(given: number[]): Bonus {
	return {
		set: (percent) => {
			given.push(percent)
			return Promise.resolve()
		},
		now: 25,
	}
}

/** A real click: the mouse goes down before it comes up. */
function click(element: Element) {
	fireEvent.mouseDown(element)
	fireEvent.click(element)
}

async function settle() {
	for (let turn = 0; turn < 4; turn++) await Promise.resolve()
}

const labels = (container: HTMLElement) =>
	[...container.querySelectorAll('.player-menu button')].map(
		(b) => b.textContent,
	)

const button = (container: HTMLElement, label: string) =>
	[...container.querySelectorAll('.player-menu button')].find(
		(b) => b.textContent === label,
	) as HTMLElement

const slider = (container: HTMLElement) =>
	container.querySelector('.bonus-pick input[type=range]') as HTMLInputElement

/** Presses Escape on the page; answers whether something claimed it. */
function escapeClaimed(): boolean {
	const event = new KeyboardEvent('keydown', {
		key: 'Escape',
		bubbles: true,
		cancelable: true,
	})
	document.body.dispatchEvent(event)
	return event.defaultPrevented
}

// The menu is mounted for the app's whole life, and the page's own Escape --
// back to the game, back to the battle list -- skips a claimed one.
describe('Escape and the row menu', () => {
	test('a closed menu leaves Escape to the page', () => {
		render(() => <PlayerMenu />)
		expect(escapeClaimed()).toBe(false)
	})

	test('an open one claims the Escape that closes it, and only that one', async () => {
		const { container } = render(() => <PlayerMenu />)
		showBotMenu(BOT, () => Promise.resolve(), press(), {
			moves: MOVES,
			bonus: bonus([]),
		})
		await settle()
		expect(container.querySelector('.player-menu')).toBeTruthy()

		expect(escapeClaimed()).toBe(true)
		await settle()
		expect(container.querySelector('.player-menu')).toBeNull()
		expect(escapeClaimed()).toBe(false)
	})
})

describe('the bonus, from the row menu', () => {
	test('an AI of ours has the slider in its menu, and Set sends it', async () => {
		const given: number[] = []
		const { container } = render(() => <PlayerMenu />)
		showBotMenu(BOT, () => Promise.resolve(), press(), {
			moves: MOVES,
			bonus: bonus(given),
		})
		await settle()
		expect(labels(container)).toEqual(['Set', 'Move to team 1', 'Remove'])
		expect(slider(container).value, 'opens on what it has').toBe('25')

		fireEvent.input(slider(container), { target: { value: '40' } })
		await settle()
		expect(given, 'a drag alone says nothing to the host').toEqual([])
		click(button(container, 'Set'))
		await settle()
		expect(given).toEqual([40])
		expect(container.querySelector('.player-menu')).toBeNull()
	})

	test('Edit opens the AI sheet, and is absent where there is none', async () => {
		let opened = 0
		const { container } = render(() => <PlayerMenu />)
		showBotMenu(BOT, () => Promise.resolve(), press(), {
			moves: MOVES,
			bonus: bonus([]),
			edit: () => {
				opened += 1
			},
		})
		await settle()
		expect(labels(container)).toEqual([
			'Set',
			'Edit',
			'Move to team 1',
			'Remove',
		])
		click(
			[...container.querySelectorAll('button')].find(
				(b) => b.textContent === 'Edit',
			) as HTMLElement,
		)
		await settle()
		expect(opened).toBe(1)
		expect(container.querySelector('.player-menu')).toBeNull()
	})

	test('a whole team offers the same menu, and says how big it is', async () => {
		const given: number[] = []
		const cleared: string[] = []
		const { container } = render(() => <PlayerMenu />)
		const added: number[] = []
		showTeamMenu(1, '2 players · 3 AIs', press(), {
			moves: MOVES,
			bonus: bonus(given),
			addAi: () => added.push(1),
			removeBots: () => {
				cleared.push('all')
				return Promise.resolve()
			},
		})
		await settle()
		expect(labels(container)).toEqual([
			'Set',
			'Add AI',
			'Move to team 1',
			'Remove the AIs',
		])
		expect(container.querySelector('.player-menu-name')?.textContent).toBe(
			'Team 2',
		)
		expect(container.querySelector('.player-menu-about')?.textContent).toBe(
			'2 players · 3 AIs',
		)

		click(
			[...container.querySelectorAll('button')].find(
				(b) => b.textContent === 'Remove the AIs',
			) as HTMLElement,
		)
		await settle()
		expect(cleared).toEqual(['all'])
		expect(added, 'the entries left alone did not run').toEqual([])
		expect(given, 'nor did the slider').toEqual([])
	})

	test('a drag on a person survives the lobby changing around it', async () => {
		const given: number[] = []
		setLobby(emptyLobby())
		seedSession({ me: 'me', users: { me: user('me'), alice: user('alice') } })
		const { container } = render(() => <PlayerMenu />)
		showPlayerMenu('alice', press(), { moves: MOVES, bonus: bonus(given) })
		await settle()
		const held = slider(container)
		fireEvent.input(held, { target: { value: '40' } })

		setLobby('servers', TEST_SERVER, 'friends', 'friends', ['alice'])
		await settle()
		expect(labels(container)).toContain('Remove friend')
		expect(slider(container), 'the same slider, still held').toBe(held)
		click(button(container, 'Set'))
		await settle()
		expect(given).toEqual([40])
	})
})

describe('boss and unboss', () => {
	/** A room with us and alice in it, bossed by `boss`. */
	function room(player: boolean, boss: string | null) {
		setLobby(emptyLobby())
		seedSession({
			me: 'me',
			users: {
				me: user('me', { battleStatus: status({ player }) }),
				alice: user('alice'),
			},
			myBattle: myBattle({ boss }),
		})
	}

	async function menuFor(name: string) {
		const { container } = render(() => <PlayerMenu />)
		showPlayerMenu(name, press())
		await settle()
		return container
	}

	test('a seated player may call the vote, and the words go to the room', async () => {
		vi.mocked(invoke).mockClear()
		room(true, null)
		const container = await menuFor('alice')
		expect(labels(container)).toContain('Boss')
		click(
			[...container.querySelectorAll('button')].find(
				(b) => b.textContent === 'Boss',
			) as HTMLElement,
		)
		await settle()
		expect(invoke).toHaveBeenCalledWith('say_battle', { text: '!boss alice' })
		cleanup()
		expect(labels(await menuFor('me')), 'yourself too').toContain('Boss')
	})

	test('a boss is offered Unboss, yourself included', async () => {
		room(false, 'alice,me')
		expect(labels(await menuFor('alice'))).toContain('Unboss')
		cleanup()
		expect(labels(await menuFor('me'))).toContain('Unboss')
	})

	test('a spectator in an unbossed room is offered neither', async () => {
		room(false, null)
		const offered = labels(await menuFor('alice'))
		expect(offered).not.toContain('Boss')
		expect(offered).not.toContain('Unboss')
	})
})

describe('sharing an ID in a running game', () => {
	/** Us walked in on a game alice is in, in a room with `ais` AIs. */
	function room(
		ais: number,
		added: boolean,
		alicePlays = true,
		vacated: VacancyView[] = [],
	) {
		setLobby(emptyLobby())
		seedSession({
			me: 'me',
			users: {
				me: user('me', { battleStatus: status({ player: false }) }),
				alice: user('alice', {
					status: { ...user('alice').status, inGame: true },
					battleStatus: status({ player: alicePlays }),
				}),
			},
			battles: {
				1: battle({
					bots: Array.from({ length: ais }, (_, i) => bot(`AI${i}`)),
				}),
			},
			myBattle: myBattle(),
			gameRunning: {
				id: 1,
				ip: '',
				port: 0,
				added,
				playingWith: null,
				vacated,
			},
		})
	}

	async function menuFor(name: string) {
		const { container } = render(() => <PlayerMenu />)
		showPlayerMenu(name, press())
		await settle()
		return container
	}

	test('goes as a vote, the one form teiserver passes on', async () => {
		vi.mocked(invoke).mockClear()
		room(1, false)
		const container = await menuFor('alice')
		const entry = [...container.querySelectorAll('button')].find(
			(b) => b.textContent === 'joinas - share their ID',
		) as HTMLElement
		expect(entry.title, 'says what it does on hover').toMatch(/vote/)
		click(entry)
		await settle()
		expect(invoke).toHaveBeenCalledWith('say_battle', {
			text: '!cv joinas alice',
		})
	})

	test('not once SPADS has us in the game', async () => {
		room(1, true)
		expect(labels(await menuFor('alice'))).not.toContain(
			'joinas - share their ID',
		)
	})

	test('not without AIs, where teiserver makes it `joinas spec`', async () => {
		room(0, false)
		expect(labels(await menuFor('alice'))).not.toContain(
			'joinas - share their ID',
		)
	})

	test('onto a seat somebody left, whether or not they are still here', async () => {
		vi.mocked(invoke).mockClear()
		room(1, false, true, [{ name: 'bob', allyTeam: 0 }])
		const container = await menuFor('bob')
		// A person's row already says who they are.
		expect(container.querySelector('.player-menu-name')).toBeNull()
		click(
			[...container.querySelectorAll('button')].find(
				(b) => b.textContent === 'joinas - take their seat',
			) as HTMLElement,
		)
		await settle()
		expect(invoke).toHaveBeenCalledWith('say_battle', {
			text: '!cv joinas bob',
		})
	})

	test('hide leavers sits under joinas and turns this kind of room off', async () => {
		vi.mocked(invoke).mockClear()
		setSettingsSignal({
			play: { showLeaversPve: true, showLeaversPvp: true },
			chat: { maxLines: 500, filterHostChatter: false },
		} as unknown as Settings)
		room(1, false, true, [{ name: 'bob', allyTeam: 0 }])
		const container = await menuFor('bob')
		const shown = labels(container)
		expect(shown.indexOf('Hide leavers')).toBe(
			shown.indexOf('joinas - take their seat') + 1,
		)

		click(
			[...container.querySelectorAll('button')].find(
				(b) => b.textContent === 'Hide leavers',
			) as HTMLElement,
		)
		await settle()
		// The fixture room is titled like no PvE room, so it is the other switch.
		expect(invoke).toHaveBeenCalledWith('update_settings', {
			settings: expect.objectContaining({
				play: { showLeaversPve: true, showLeaversPvp: false },
			}),
		})
		setSettingsSignal(null)
	})

	test('not onto someone who is only watching', async () => {
		room(1, false, false)
		expect(labels(await menuFor('alice'))).not.toContain(
			'joinas - share their ID',
		)
	})
})

describe('a party, from the row menu', () => {
	/** `me` beside alice, bob and an autohost, none of them in a lobby. */
	function seeded(parties: PartiesView | null) {
		setLobby(emptyLobby())
		const idle = { battleId: null, battleStatus: null }
		const host = user('Host[1]', idle)
		seedSession({
			phase: 'ready',
			me: 'me',
			users: {
				me: user('me', idle),
				alice: user('alice', idle),
				bob: user('bob', idle),
				'Host[1]': { ...host, status: { ...host.status, bot: true } },
			},
			parties,
		})
	}

	async function menuFor(name: string) {
		const { container } = render(() => <PlayerMenu />)
		showPlayerMenu(name, press())
		await settle()
		return container
	}

	async function choose(container: HTMLElement, label: string) {
		vi.mocked(invoke).mockClear()
		click(
			[...container.querySelectorAll('button')].find(
				(b) => b.textContent === label,
			) as HTMLElement,
		)
		await settle()
	}

	const about = (shown: (string | null)[]) =>
		shown.filter((label) => label?.includes('party'))

	test('asks someone in, which is how a party starts', async () => {
		seeded({ mine: null, invites: [] })
		const container = await menuFor('alice')
		expect(about(labels(container))).toEqual(['Invite to party'])
		await choose(container, 'Invite to party')
		expect(invoke).toHaveBeenCalledWith('party_action', {
			server: TEST_SERVER,
			action: 'invite',
			target: 'alice',
		})
	})

	test('takes an invitation back while it waits on an answer', async () => {
		seeded({
			mine: { id: 'P1', members: ['me'], invited: ['alice'] },
			invites: [],
		})
		const container = await menuFor('alice')
		expect(about(labels(container))).toEqual(['Cancel party invite'])
		await choose(container, 'Cancel party invite')
		expect(invoke).toHaveBeenCalledWith('party_action', {
			server: TEST_SERVER,
			action: 'cancel',
			target: 'alice',
		})
	})

	test('accepts the party someone is in that asked us in', async () => {
		seeded({
			mine: null,
			invites: [{ id: 'P2', members: ['alice'], invited: ['me'] }],
		})
		const container = await menuFor('alice')
		expect(about(labels(container))).toEqual([
			'Accept party invite',
			'Invite to party',
		])
		await choose(container, 'Accept party invite')
		expect(invoke).toHaveBeenCalledWith('party_action', {
			server: TEST_SERVER,
			action: 'accept',
			target: 'P2',
		})
	})

	test('offers nothing that could not work', async () => {
		// Someone already in ours, ourselves, and an autohost.
		seeded({
			mine: { id: 'P1', members: ['me', 'alice'], invited: [] },
			invites: [],
		})
		expect(about(labels(await menuFor('alice')))).toEqual([])
		cleanup()
		expect(about(labels(await menuFor('me')))).toEqual([])
		cleanup()
		expect(about(labels(await menuFor('Host[1]')))).toEqual([])
		cleanup()
		// Someone who is not online: an invitation cannot reach them.
		expect(about(labels(await menuFor('carol')))).toEqual([])
		cleanup()
		// A server with no parties.
		seeded(null)
		expect(about(labels(await menuFor('bob')))).toEqual([])
	})
})
