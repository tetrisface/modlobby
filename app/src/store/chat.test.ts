import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ChatLine } from '../ipc/bindings/ChatLine'
import {
	BATTLE_ROOM,
	battleUnread,
	byActivity,
	chat,
	clearChat,
	closePrivate,
	openPrivates,
	holdNotices,
	parseKey,
	partner,
	privateRoom,
	pushLine,
	pushNotice,
	roomKey,
	SKIRMISH_ROOM,
	unreadAmong,
	unreadTotal,
	urgentRoom,
	watchRoom,
} from './chat'

/** A room on the server the tests talk to. */
const on = (room: string) => roomKey('s', room)

function said(room: string, text: string, mention = false): ChatLine {
	return {
		seq: 1,
		room,
		from: 'someone',
		text,
		kind: 'private',
		mention,
		at: 0,
	}
}

describe('closing a private conversation', () => {
	beforeEach(() => {
		clearChat()
		// Somewhere else, so the room under test accrues its unread count.
		watchRoom('#battle')
	})

	it('takes the room out of every map it was in', () => {
		const room = privateRoom('s', 'someone')
		pushLine(said(room, 'hello', true))
		expect(chat.rooms[room]).toHaveLength(1)
		expect(chat.unread[room]).toBe(1)
		expect(chat.named[room]).toBe(true)

		closePrivate(room)

		// Deleted, not merely emptied: an empty backlog would still list the room.
		expect(room in chat.rooms).toBe(false)
		expect(room in chat.unread).toBe(false)
		expect(room in chat.named).toBe(false)
		expect(openPrivates()).not.toContain(room)
	})

	it('leaves a channel alone — closing one is a server matter', () => {
		pushLine(said(on('main'), 'hello'))
		closePrivate(on('main'))
		expect(chat.rooms[on('main')]).toHaveLength(1)
	})

	it('opens again fresh when that person speaks next', () => {
		const room = privateRoom('s', 'someone')
		pushLine(said(room, 'first'))
		closePrivate(room)
		pushLine(said(room, 'second'))

		expect(chat.rooms[room]?.map((line) => line.text)).toEqual(['second'])
	})

	it('is harmless on a conversation that was never open', () => {
		expect(() => closePrivate(privateRoom('s', 'nobody'))).not.toThrow()
	})
})

describe('unread counts', () => {
	beforeEach(() => {
		clearChat()
		watchRoom('#battle')
	})

	it('leaves the message of the day out: it comes on every connect', () => {
		pushLine({ ...said(on('#server'), 'Welcome to Teiserver'), kind: 'motd' })
		expect(chat.rooms[on('#server')]).toHaveLength(1)
		expect(chat.unread[on('#server')]).toBeUndefined()
	})

	it('still counts a broadcast', () => {
		pushLine({ ...said(on('#server'), 'Restarting soon'), kind: 'system' })
		expect(chat.unread[on('#server')]).toBe(1)
	})

	it('never counts a skirmish log, which the Chat page does not list', () => {
		pushLine({ ...said(SKIRMISH_ROOM, 'loaded a preset'), kind: 'system' })
		expect(unreadTotal([])).toBe(0)
	})

	it('counts a room again once the view showing it lets go', () => {
		const room = privateRoom('s', 'friend')
		const release = watchRoom(room)
		pushLine(said(room, 'seen'))
		release()
		pushLine(said(room, 'unseen'))
		expect(chat.unread[room]).toBe(1)
	})

	it('keeps a room read when the next view claims it before the last lets go', () => {
		const leaving = watchRoom(BATTLE_ROOM)
		watchRoom(BATTLE_ROOM)
		leaving()
		pushLine(said(BATTLE_ROOM, 'hello'))
		expect(chat.unread[BATTLE_ROOM]).toBe(0)
	})
})

describe('the count on the Chat tab', () => {
	beforeEach(() => {
		clearChat()
		watchRoom('#battle')
	})

	it('leaves a muted room out and counts the rest', () => {
		pushLine(said(on('main'), 'hello'))
		pushLine(said(on('main'), 'anyone?'))
		pushLine(said(privateRoom('s', 'friend'), 'hi'))
		expect(unreadTotal(['main'])).toBe(1)
		expect(unreadTotal([])).toBe(3)
	})

	it('mutes a room by its name, on every server', () => {
		pushLine(said(on('main'), 'hello'))
		pushLine(said(roomKey('elsewhere', 'main'), 'hello'))
		expect(unreadTotal(['main'])).toBe(0)
	})

	it('leads to the room that names you, else the latest counted one', () => {
		const alice = privateRoom('s', 'alice')
		pushLine({ ...said(on('main'), 'hey you', true), at: 100 })
		pushLine({ ...said(alice, 'hi'), at: 200 })
		pushLine({ ...said(on('spam'), 'buy'), at: 300 })
		const listed = [BATTLE_ROOM, on('main'), on('spam'), alice]
		expect(urgentRoom(listed, [])).toBe(on('main'))
		watchRoom(on('main'))
		expect(urgentRoom(listed, ['spam'])).toBe(alice)
		expect(urgentRoom([BATTLE_ROOM], [])).toBeUndefined()
	})

	it('lets a muted room back in once it names you', () => {
		pushLine(said(on('main'), 'hello'))
		pushLine(said(on('main'), 'hey you', true))
		expect(unreadTotal(['main'])).toBe(2)
	})

	it('shows a folded group the part of it that is its own rooms', () => {
		const alice = privateRoom('s', 'alice')
		pushLine(said(on('spam'), 'buy'))
		pushLine(said(on('main'), 'hello'))
		pushLine(said(alice, 'hi'))
		const channels = [on('spam'), on('main')]
		expect(unreadAmong(channels, ['spam'])).toEqual({ count: 1, named: false })
		pushLine(said(on('spam'), 'hey you', true))
		expect(unreadAmong(channels, ['spam'])).toEqual({ count: 3, named: true })
	})
})

describe("the count on the lobby's card", () => {
	const inLobby = (text: string, over: Partial<ChatLine> = {}): ChatLine => ({
		...said(BATTLE_ROOM, text),
		kind: 'chat',
		...over,
	})

	beforeEach(() => {
		clearChat()
		// On another page: no view has the lobby's log up.
		watchRoom(BATTLE_ROOM)()
	})

	it("is the lobby's own, and never the Chat tab's, even when it names you", () => {
		pushLine(inLobby('hey you', { mention: true }))
		expect(battleUnread([])).toEqual({ count: 1, named: true })
		expect(unreadTotal([])).toBe(0)
		expect(urgentRoom([BATTLE_ROOM], [])).toBeUndefined()
	})

	it('leaves private messages from the host and Coordinator on the Chat tab', () => {
		pushLine(said(privateRoom('s', 'Coordinator'), 'hi'))
		pushLine(said(privateRoom('s', 'Host[EU8][007]'), 'hi'))
		expect(unreadTotal([])).toBe(2)
		expect(battleUnread([]).count).toBe(0)
	})

	it('counts talk, and not a vote going past', () => {
		const host = { kind: 'announcement' } as const
		pushLine(
			inLobby('* Vote in progress: "resign Zooxss TEAM" [y:2/3, n:0/1]', host),
		)
		pushLine(inLobby('* Awaiting following vote(s): diddywaffen', host))
		pushLine(inLobby('!vote y'))
		pushLine(inLobby('<SamwiseSpace> !vote y'))
		expect(battleUnread([]).count).toBe(0)
		pushLine(inLobby('<SamwiseSpace> gg'))
		expect(battleUnread([]).count).toBe(1)
	})

	it('stays away while the lobby is muted, until a line names you', () => {
		pushLine(inLobby('hello'))
		expect(battleUnread([BATTLE_ROOM])).toEqual({ count: 0, named: false })
		pushLine(inLobby('hey you', { mention: true }))
		expect(battleUnread([BATTLE_ROOM])).toEqual({ count: 2, named: true })
	})
})

describe('people by activity', () => {
	beforeEach(() => clearChat())

	it('puts who you can talk to first, then who spoke last, then names', () => {
		const with_ = (name: string) => privateRoom('s', name)
		pushLine({ ...said(with_('offline'), 'late'), at: 300 })
		pushLine({ ...said(with_('early'), 'first'), at: 100 })
		pushLine({ ...said(with_('recent'), 'then'), at: 200 })
		const online = (key: string) => partner(key) !== 'offline'
		expect(
			['offline', 'zed', 'early', 'recent', 'abe']
				.map(with_)
				.sort(byActivity(online))
				.map(partner),
		).toEqual(['recent', 'early', 'abe', 'zed', 'offline'])
	})
})

describe('room keys', () => {
	it('carry the server, so every server can have its own main', () => {
		expect(roomKey('server4', 'main')).not.toBe(roomKey('rapid', 'main'))
		expect(parseKey(roomKey('server4', '@bob'))).toEqual({
			server: 'server4',
			room: '@bob',
		})
	})

	it('leave the one battle room as it is', () => {
		expect(roomKey('server4', BATTLE_ROOM)).toBe(BATTLE_ROOM)
		expect(parseKey(BATTLE_ROOM)).toEqual({ server: null, room: BATTLE_ROOM })
	})
})

describe('the corner notices', () => {
	beforeEach(() => {
		vi.useFakeTimers()
		clearChat()
	})
	afterEach(() => {
		holdNotices(false)
		vi.useRealTimers()
	})

	it('takes back one whose button no longer holds', () => {
		let asked = true
		pushNotice('info', 'alice invited you to a party', null, {
			label: 'Accept',
			run: () => {},
			still: () => asked,
		})
		vi.advanceTimersByTime(60_000)
		expect(chat.notices.length, 'it waits on an answer').toBe(1)

		asked = false
		vi.advanceTimersByTime(300)
		expect(chat.notices.length).toBe(0)
	})

	it('leaves on its own, so the corner is not a log', () => {
		pushNotice('info', 'something happened')
		expect(chat.notices.length).toBe(1)

		vi.advanceTimersByTime(9_500)
		expect(chat.notices.length).toBe(0)
	})

	it('stays while the pointer is in the corner', () => {
		pushNotice('info', 'read me')
		holdNotices(true)

		// Long past its span, and still there to be read.
		vi.advanceTimersByTime(30_000)
		expect(chat.notices.length).toBe(1)
	})

	it('gets the held time back rather than being pinned', () => {
		pushNotice('info', 'read me')
		holdNotices(true)
		vi.advanceTimersByTime(30_000)
		holdNotices(false)

		// Released with its whole span still ahead of it...
		vi.advanceTimersByTime(8_000)
		expect(chat.notices.length).toBe(1)

		// ...and then it goes.
		vi.advanceTimersByTime(1_500)
		expect(chat.notices.length).toBe(0)
	})

	it('holds every notice in the corner, not just the one under the pointer', () => {
		pushNotice('info', 'first')
		vi.advanceTimersByTime(8_000)
		pushNotice('warning', 'second')
		holdNotices(true)

		vi.advanceTimersByTime(30_000)
		expect(chat.notices.map((notice) => notice.text)).toEqual([
			'first',
			'second',
		])
	})
})
