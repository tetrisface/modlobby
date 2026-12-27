import { describe, expect, it } from 'vitest'
import type { PartiesView } from '../ipc/bindings/PartiesView'
import {
	arrivals,
	asked,
	askedBy,
	friendsToAsk,
	listed,
	matchesToAsk,
	oursAmong,
	news,
	partied,
	placeOf,
	whereabouts,
} from './party'

const parties: PartiesView = {
	mine: { id: 'P1', members: ['me', 'alice', 'bob'], invited: ['carol'] },
	invites: [{ id: 'P2', members: ['dave', 'erin'], invited: ['me'] }],
}

describe('who a name is to our party', () => {
	it('marks the others in it, never ourselves', () => {
		expect(partied(parties, 'alice', 'me')).toBe(true)
		expect(partied(parties, 'me', 'me')).toBe(false)
		expect(partied(parties, 'carol', 'me')).toBe(false)
		expect(partied(null, 'alice', 'me')).toBe(false)
	})

	it('tells someone asked in from someone in', () => {
		expect(asked(parties, 'carol')).toBe(true)
		expect(asked(parties, 'alice')).toBe(false)
	})

	it('finds ours among the people of a lobby, never ourselves', () => {
		expect(oursAmong(parties, 'me', ['alice', 'me', 'zed'])).toEqual(['alice'])
		expect(oursAmong(null, 'me', ['alice'])).toEqual([])
	})

	it('finds the party asking us in by anyone in it', () => {
		expect(askedBy(parties, 'erin')?.id).toBe('P2')
		expect(askedBy(parties, 'alice')).toBeUndefined()
	})
})

describe('what is worth saying about a change', () => {
	const invite = { id: 'P2', members: ['dave', 'erin'], invited: ['me'] }
	const none: PartiesView = { mine: null, invites: [] }

	it('says a party when it starts asking us in, not while it keeps asking', () => {
		const asking = { mine: null, invites: [invite] }
		expect(news(none, asking, 'me').invited).toEqual([invite])
		expect(news(asking, asking, 'me').invited).toEqual([])
		expect(news(asking, none, 'me').invited, 'taken back').toEqual([])
	})

	it('says who joined ours, not who was in it when we did', () => {
		const alone = {
			mine: { id: 'P1', members: ['me'], invited: [] },
			invites: [],
		}
		const joined = {
			mine: { id: 'P1', members: ['me', 'alice'], invited: [] },
			invites: [],
		}
		expect(news(alone, joined, 'me').joined).toEqual(['alice'])
		// Our own arrival in a party of two names nobody.
		expect(news(none, joined, 'me').joined).toEqual([])
		expect(news(none, alone, 'me').joined).toEqual([])
	})
})

describe('where the party is', () => {
	const users = {
		alice: { battleId: 7 },
		bob: { battleId: null },
	}

	it('lists the others by the lobby each is in', () => {
		expect(whereabouts(parties.mine, 'me', users)).toEqual({
			alice: 7,
			bob: null,
		})
		expect(whereabouts(null, 'me', users)).toEqual({})
	})

	it('is news when one of ours walks into a lobby none of us was in', () => {
		expect(
			arrivals({ alice: null, bob: null }, { alice: 7, bob: null }, null),
		).toEqual([{ battle: 7, names: ['alice'] }])
	})

	it('says a lobby once, however many of ours follow into it', () => {
		// Alice is there already: Bob following her is not news again.
		expect(
			arrivals({ alice: 7, bob: null }, { alice: 7, bob: 7 }, null),
		).toEqual([])
		// Both at once is one piece of news, naming both.
		expect(arrivals({}, { alice: 7, bob: 7 }, null)).toEqual([
			{ battle: 7, names: ['alice', 'bob'] },
		])
	})

	it('is no news where we already stand, or when somebody leaves', () => {
		expect(arrivals({ alice: null }, { alice: 7 }, 7)).toEqual([])
		expect(arrivals({ alice: 7 }, { alice: null }, null)).toEqual([])
		expect(arrivals({ alice: 7, bob: 7 }, { alice: 7 }, null)).toEqual([])
	})
})

describe('where one of ours is, in words', () => {
	const battles = { 7: { id: 7, title: '8v8 | all welcome' } }
	const at = (battleId: number | null) => ({ battleId })

	it('reads against where we stand', () => {
		expect(placeOf(at(7), battles, 7)).toEqual({ kind: 'here' })
		expect(placeOf(at(7), battles, null)).toEqual({
			kind: 'lobby',
			battle: battles[7],
		})
		expect(placeOf(at(null), battles, 7)).toEqual({ kind: 'idle' })
	})

	it('is nowhere for a lobby or a person the list does not have', () => {
		expect(placeOf(at(9), battles, null)).toEqual({ kind: 'idle' })
		expect(placeOf(undefined, battles, null)).toEqual({ kind: 'idle' })
	})
})

describe('who an invitation could go to', () => {
	const person = (bot = false) => ({ status: { bot } })
	const users = {
		me: person(),
		alice: person(),
		bob: person(),
		carol: person(),
		Zed: person(),
		albert: person(),
		'Host[1]': person(true),
	}
	// Ours holds alice and bob; carol is asked. `gone` is a friend offline.
	const friends = ['Zed', 'alice', 'gone', 'me']

	it('offers the friends who are online and not with us yet', () => {
		expect(friendsToAsk(friends, users, parties, 'me')).toEqual(['Zed'])
		expect(friendsToAsk(friends, users, null, 'me')).toEqual(['alice', 'Zed'])
	})

	it('finds anyone online by part of a name, friends first, never an autohost', () => {
		const found = (typed: string) =>
			matchesToAsk(typed, users, friends, null, 'me')
		expect(found('AL')).toEqual(['alice', 'albert'])
		expect(found('host')).toEqual([])
		expect(found('a')).toEqual([])
		expect(matchesToAsk('al', users, friends, parties, 'me')).toEqual([
			'albert',
		])
		expect(matchesToAsk('al', users, friends, null, 'me', 1)).toEqual(['alice'])
	})

	it('puts the name typed whole before a friend whose name only holds it', () => {
		// Enter asks the first: `bob` must not ask the friend `bobcat`.
		const online = { bob: person(), bobcat: person(), Bobby: person() }
		expect(matchesToAsk('BOB', online, ['bobcat'], null, 'me')).toEqual([
			'bob',
			'bobcat',
			'Bobby',
		])
	})
})

describe('naming several people', () => {
	it('reads as a sentence would', () => {
		expect(listed(['alice'])).toBe('alice')
		expect(listed(['alice', 'bob'])).toBe('alice and bob')
		expect(listed(['alice', 'bob', 'carol'])).toBe('alice, bob, and carol')
	})
})
