import { afterEach, describe, expect, it, vi } from 'vitest'
import type { BattleView } from '../ipc/bindings/BattleView'
import type { PartiesView } from '../ipc/bindings/PartiesView'

const raise = vi.hoisted(() => vi.fn(async () => {}))
vi.mock('../ipc/alerts', () => ({ raise }))
const invoke = vi.hoisted(() => vi.fn(async () => {}))
vi.mock('../ipc/invoke', () => ({ invoke }))

import { chat } from './chat'
import { emptyLobby, setLobby } from './lobby'
import { announce, partyAct, visit } from './party'
import { seedSession } from './testing'

afterEach(() => {
	raise.mockClear()
	invoke.mockReset()
	invoke.mockResolvedValue(undefined)
})

const none: PartiesView = { mine: null, invites: [] }

describe('party news', () => {
	it('says who asked us in, with the button that accepts', async () => {
		const asking: PartiesView = {
			mine: null,
			invites: [{ id: 'P2', members: ['dave', 'erin'], invited: ['me'] }],
		}
		setLobby(emptyLobby())
		seedSession({ parties: asking }, 'bar')
		announce('bar', none, asking, 'me', [])

		expect(raise).toHaveBeenCalledTimes(1)
		const [kind, text, corner] = raise.mock.calls[0] as unknown as [
			string,
			string,
			{
				server: string
				action: { label: string; run: () => void; still: () => boolean }
			},
		]
		// The notice lasts as long as the invitation: taken back, answered
		// elsewhere, or gone with the session, its button would do harm.
		expect(corner.action.still()).toBe(true)
		seedSession({ parties: none }, 'bar')
		expect(corner.action.still()).toBe(false)
		setLobby(emptyLobby())
		expect(corner.action.still()).toBe(false)
		expect([kind, text, corner.server]).toEqual([
			'party',
			'dave and erin invited you to a party',
			'bar',
		])
		expect(corner.action.label).toBe('Accept')
		corner.action.run()
		await vi.waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('party_action', {
				server: 'bar',
				action: 'accept',
				target: 'P2',
			}),
		)
	})

	it('says who joined ours', () => {
		const alone = {
			mine: { id: 'P1', members: ['me'], invited: [] },
			invites: [],
		}
		const joined = {
			mine: { id: 'P1', members: ['me', 'alice'], invited: [] },
			invites: [],
		}
		announce('bar', alone, joined, 'me', [])
		expect(raise).toHaveBeenCalledWith('party', 'alice joined your party', {
			server: 'bar',
		})
	})
})

describe('an invitation from someone ignored', () => {
	const from = (members: string[]): PartiesView => ({
		mine: null,
		invites: [{ id: 'P2', members, invited: ['me'] }],
	})

	it('rings nobody: asking and taking back in a loop would be a way to pester', () => {
		announce('bar', none, from(['troll']), 'me', ['troll'])
		expect(raise).not.toHaveBeenCalled()
	})

	it('still rings when anyone in the party is not ignored', () => {
		announce('bar', none, from(['troll', 'erin']), 'me', ['troll'])
		expect(raise).toHaveBeenCalledTimes(1)
	})
})

describe('acting on a party', () => {
	it('says a failure as a warning: the server or the network refused, not us', async () => {
		invoke.mockRejectedValue({ code: 'refused', message: 'not connected' })
		const before = chat.notices.length
		await partyAct('bar', 'leave')
		const said = chat.notices.slice(before)
		expect(said.map((notice) => [notice.level, notice.text])).toEqual([
			['warning', 'party: not connected'],
		])
	})
})

describe('going to a lobby one of ours is in', () => {
	const lobby = (passworded: boolean) =>
		({ id: 7, title: '8v8 | all welcome', passworded }) as BattleView

	it('joins it and opens it', async () => {
		location.hash = '#/battles'
		await visit('bar', lobby(false))
		expect(invoke).toHaveBeenCalledWith('join_battle', {
			server: 'bar',
			id: 7,
			password: null,
		})
		expect(location.hash).toBe('#/room')
	})

	it('says a refusal as a warning and stays where it was', async () => {
		location.hash = '#/chat'
		invoke.mockRejectedValue({ code: 'refused', message: 'Battle is locked' })
		const before = chat.notices.length
		await visit('bar', lobby(false))
		expect(
			chat.notices.slice(before).map((notice) => [notice.level, notice.text]),
		).toEqual([['warning', 'cannot join 8v8 | all welcome: Battle is locked']])
		expect(location.hash).toBe('#/chat')
	})

	it('sends a passworded one to the list, where its password is asked for', async () => {
		location.hash = '#/chat'
		await visit('bar', lobby(true))
		expect(invoke).not.toHaveBeenCalled()
		expect(location.hash).toBe('#/battles')
	})
})
