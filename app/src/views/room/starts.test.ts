import { expect, test } from 'vitest'
import { lanCaps } from '../../lan/lan'
import { ALONE, fakeRoom, myBattle, status, user } from './fixture'
import type { RoomModel } from './model'
import { putsUsInGame } from './starts'

const VOTE = {
	by: 'alice',
	proposal: { type: 'other' },
	yes: 1,
	yesNeeded: 2,
	no: 0,
	noNeeded: 2,
	remainingSecs: 24,
} as const

const room = (
	player: boolean,
	vote: string | null = null,
	over: Partial<RoomModel> = {},
) =>
	fakeRoom({
		users: () => ({ me: user('me', { battleStatus: status({ player }) }) }),
		my: () =>
			myBattle({ vote: vote === null ? null : { ...VOTE, command: vote } }),
		...over,
	})

/** Those of `lines` that put us in a game. */
const held = (model: RoomModel, lines: string[]) =>
	lines.filter((line) => putsUsInGame(model, line))

const STARTS = ['!start', ' !forcestart ', '!cv start', '!callVote forceStart']

test('a start is ours only while we sit', () => {
	expect(held(room(true), STARTS)).toEqual(STARTS)
	expect(held(room(false), STARTS)).toEqual([])
})

test('a seat is one we do not have, in the queue or on somebody’s ID', () => {
	const seats = ['$joinq', '!cv joinas alice', '!joinAs alice me']
	const others = ['$leaveq', '!joinas', '!cv joinas spec', '!joinas alice bob']
	expect(held(room(false), [...seats, ...others])).toEqual(seats)
	expect(putsUsInGame(room(true), '$joinq')).toBe(false)
})

test('a yes is what the vote is for', () => {
	const yes = (player: boolean, vote: string | null) =>
		held(room(player, vote), ['!vote y', '!vote yes', '!vote n', '!vote b'])
	expect(yes(true, 'forceStart')).toEqual(['!vote y', '!vote yes'])
	expect(yes(false, 'joinAs alice me')).toEqual(['!vote y', '!vote yes'])
	expect(yes(false, 'forceStart')).toEqual([])
	expect(yes(true, 'joinAs alice bob')).toEqual([])
	expect(yes(true, 'map Comet Catcher')).toEqual([])
	expect(yes(true, null)).toEqual([])
})

test('nothing else is held', () => {
	const lines = ['start', 'lets !start', '!startmetal 5', '!stop', '!ring', '']
	expect(held(room(true), lines)).toEqual([])
})

test('a skirmish starts on its own console; a LAN lobby only says to press Start', () => {
	const lines = ['!start', '!forceStart', '!startPosType 2', '$joinq']
	const skirmish = room(false, null, { caps: ALONE })
	expect(held(skirmish, lines)).toEqual(['!start', '!forceStart'])
	const lan = room(true, null, { caps: lanCaps(() => true) })
	expect(held(lan, lines)).toEqual([])
})
