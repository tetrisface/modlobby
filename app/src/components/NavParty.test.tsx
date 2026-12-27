import { cleanup, fireEvent, render } from '@solidjs/testing-library'
import { invoke } from '@tauri-apps/api/core'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import type { PartiesView } from '../ipc/bindings/PartiesView'
import { emptyLobby, lobby, setLobby } from '../store/lobby'
import { TEST_SERVER, seedSession } from '../store/testing'
import { battle, user } from '../views/room/fixture'
import { IconSprite } from './icons'
import { NavParty } from './NavParty'

vi.mock('@tauri-apps/api/core', () => ({
	invoke: vi.fn(),
	convertFileSrc: (path: string) => path,
}))
const raise = vi.hoisted(() => vi.fn(async () => {}))
vi.mock('../ipc/alerts', () => ({ raise }))

beforeEach(() => {
	setLobby(emptyLobby())
	vi.mocked(invoke).mockReset()
	raise.mockClear()
})
afterEach(cleanup)

async function settle() {
	for (let turn = 0; turn < 4; turn++) await Promise.resolve()
}

const idle = { battleId: null, battleStatus: null }

/** `me` in lobby 1; alice there too, bob in lobby 7, carol in none. */
function seeded(parties: PartiesView | null, friends: string[] = []) {
	seedSession({
		phase: 'ready',
		me: 'me',
		users: {
			me: user('me'),
			alice: user('alice'),
			bob: user('bob', { battleId: 7 }),
			carol: user('carol', idle),
			dave: user('dave', idle),
		},
		battles: {
			1: battle({ id: 1, title: 'Raptors | hard', members: ['me', 'alice'] }),
			7: battle({ id: 7, title: '8v8 | all welcome', members: ['bob'] }),
		},
		myBattle: { id: 1 } as never,
		friends: { friends, requests: [], sent: [], ignored: [] },
		parties,
	})
}

const NONE: PartiesView = { mine: null, invites: [] }
const OURS: PartiesView = {
	mine: { id: 'P1', members: ['me', 'alice', 'bob'], invited: ['carol'] },
	invites: [],
}

function drawn() {
	return render(() => (
		<>
			<IconSprite />
			<NavParty />
		</>
	))
}

/** Opens the panel, as a press on the chip does. */
async function opened() {
	const view = drawn()
	fireEvent.click(view.container.querySelector('.party-chip') as HTMLElement)
	await settle()
	return view.container
}

const button = (
	container: HTMLElement,
	label: string,
	within = '.party-panel',
) =>
	[...container.querySelectorAll(`${within} button`)].find(
		(b) => b.textContent === label,
	) as HTMLElement

const rows = (container: HTMLElement) =>
	[...container.querySelectorAll('.party-row')].map((row) => [
		row.querySelector('.pname')?.textContent,
		row.querySelector('.party-where')?.textContent,
	])

describe('the party chip', () => {
	test('is not drawn where no server has parties', () => {
		seeded(null)
		expect(drawn().container.querySelector('.party-chip')).toBeNull()
	})

	test('counts ours, and marks an invitation waiting on us', () => {
		seeded(NONE)
		const { container } = drawn()
		const chip = () => container.querySelector('.party-chip') as HTMLElement
		expect(chip().textContent).toBe('')
		expect(chip().classList.contains('on')).toBe(false)

		seedSession({ parties: OURS })
		expect(chip().querySelector('.party-count')?.textContent).toBe('3')
		expect(chip().classList.contains('on')).toBe(true)

		seedSession({
			parties: {
				mine: null,
				invites: [{ id: 'P2', members: ['dave'], invited: ['me'] }],
			},
		})
		expect(chip().querySelector('.badge')?.textContent).toBe('1')
	})
})

describe('the party panel', () => {
	test('says where each of ours is, and goes to the lobby one is in', async () => {
		seeded(OURS)
		const container = await opened()
		expect(rows(container)).toEqual([
			['me', 'you'],
			['alice', 'here'],
			['bob', '8v8 | all welcome'],
			['carol', 'invited'],
		])

		fireEvent.click(button(container, 'Join'))
		await settle()
		expect(invoke).toHaveBeenCalledWith('join_battle', {
			server: TEST_SERVER,
			id: 7,
			password: null,
		})
	})

	test('takes an invitation back, and leaves', async () => {
		seeded(OURS)
		const container = await opened()
		fireEvent.click(button(container, 'Cancel'))
		fireEvent.click(button(container, 'Leave'))
		await settle()
		expect(vi.mocked(invoke).mock.calls).toEqual([
			[
				'party_action',
				{ server: TEST_SERVER, action: 'cancel', target: 'carol' },
			],
			['party_action', { server: TEST_SERVER, action: 'leave', target: '' }],
		])
	})

	test('answers an invitation, naming who asked', async () => {
		seeded({
			mine: null,
			invites: [{ id: 'P2', members: ['dave', 'bob'], invited: ['me'] }],
		})
		const container = await opened()
		expect(container.querySelector('.party-asks')?.textContent).toContain(
			'dave and bob',
		)
		expect(container.querySelector('.party-note')).toBeNull()
		fireEvent.click(button(container, 'Accept'))
		fireEvent.click(button(container, 'Decline'))
		await settle()
		expect(vi.mocked(invoke).mock.calls).toEqual([
			['party_action', { server: TEST_SERVER, action: 'accept', target: 'P2' }],
			[
				'party_action',
				{ server: TEST_SERVER, action: 'decline', target: 'P2' },
			],
		])
	})

	test('asks a friend in with one press, and anyone else by part of a name', async () => {
		seeded(NONE, ['carol', 'offline-friend'])
		const container = await opened()
		// Online friends are a press away; one who is offline cannot be asked.
		const chips = [...container.querySelectorAll('.party-friends button')]
		expect(chips.map((chip) => chip.textContent)).toEqual(['carol'])
		fireEvent.click(chips[0] as HTMLElement)

		const field = container.querySelector('.party-find') as HTMLInputElement
		fireEvent.input(field, { target: { value: 'dav' } })
		await settle()
		fireEvent.click(button(container, 'dave', '.party-found'))
		await settle()
		expect(vi.mocked(invoke).mock.calls).toEqual([
			[
				'party_action',
				{ server: TEST_SERVER, action: 'invite', target: 'carol' },
			],
			[
				'party_action',
				{ server: TEST_SERVER, action: 'invite', target: 'dave' },
			],
		])
		expect(field.value, 'the field is ready for the next name').toBe('')
	})
})

describe('the panel across servers', () => {
	const sections = (container: HTMLElement) =>
		[...container.querySelectorAll('.party-on')].map(
			(section) => section.querySelector('.party-server')?.textContent,
		)

	test('shows the server with a party and leaves an idle one out', async () => {
		seeded(NONE)
		seedSession({ phase: 'ready', me: 'me', parties: OURS }, 'other')
		expect(sections(await opened())).toEqual(['other'])
	})

	test('offers to start one on the server the lobby means, with none anywhere', async () => {
		// Our lobby is on the test server, so that is the one meant.
		seeded(NONE)
		seedSession({ phase: 'ready', me: 'me', parties: NONE }, 'other')
		const container = await opened()
		expect(sections(container)).toEqual([TEST_SERVER])
		expect(container.querySelector('.party-note')).toBeTruthy()
	})
})

describe('following the party', () => {
	test('says the first of ours to walk into another lobby, with the way there', async () => {
		seeded({
			mine: { id: 'P1', members: ['me', 'carol', 'dave'], invited: [] },
			invites: [],
		})
		drawn()
		await settle()
		expect(raise, 'nothing is news while nobody moves').not.toHaveBeenCalled()

		setLobby('servers', TEST_SERVER, 'users', 'carol', 'battleId', 7)
		await settle()
		expect(raise).toHaveBeenCalledTimes(1)
		const [kind, text, corner] = raise.mock.calls[0] as unknown as [
			string,
			string,
			{ server: string; action: { label: string; run: () => void } },
		]
		expect([kind, text, corner.server, corner.action.label]).toEqual([
			'party',
			'carol is in 8v8 | all welcome',
			TEST_SERVER,
			'Join',
		])

		// Dave following her there is the same news, already said.
		setLobby('servers', TEST_SERVER, 'users', 'dave', 'battleId', 7)
		await settle()
		expect(raise).toHaveBeenCalledTimes(1)

		corner.action.run()
		await settle()
		expect(invoke).toHaveBeenCalledWith('join_battle', {
			server: TEST_SERVER,
			id: 7,
			password: null,
		})
	})

	test('the way there is offered while it leads to someone of ours', async () => {
		seeded({
			mine: { id: 'P1', members: ['me', 'carol'], invited: [] },
			invites: [],
		})
		drawn()
		await settle()
		const inLobby = (name: string, id: number | null) => {
			setLobby('servers', TEST_SERVER, 'users', name, 'battleId', id)
			setLobby('servers', TEST_SERVER, 'battles', 7, 'members', (members) =>
				id === 7 ? [...members, name] : members.filter((m) => m !== name),
			)
		}
		inLobby('carol', 7)
		await settle()
		const still = () =>
			(
				raise.mock.calls[0] as unknown as [
					string,
					string,
					{ action: { still: () => boolean } },
				]
			)[2].action.still()
		expect(still()).toBe(true)
		// She moved on: the button would lead to a lobby with nobody of ours.
		inLobby('carol', null)
		expect(still()).toBe(false)
		// She is back, and we went there another way: nothing left to offer.
		inLobby('carol', 7)
		expect(still()).toBe(true)
		setLobby('servers', TEST_SERVER, 'myBattle', { id: 7 } as never)
		expect(still()).toBe(false)
	})

	test('what was so when the page opened is not news later', async () => {
		// A reloaded page finds the party where it is: bob in lobby 7.
		seeded({
			mine: { id: 'P1', members: ['me', 'bob', 'carol'], invited: [] },
			invites: [],
		})
		seedSession({
			battles: {
				...lobby.servers[TEST_SERVER]!.battles,
				9: battle({ id: 9, title: 'Sea battle 4v4', members: [] }),
			},
		})
		drawn()
		await settle()
		setLobby('servers', TEST_SERVER, 'users', 'carol', 'battleId', 9)
		await settle()
		expect(raise.mock.calls.map((call) => (call as unknown[])[1])).toEqual([
			'carol is in Sea battle 4v4',
		])
	})
})
