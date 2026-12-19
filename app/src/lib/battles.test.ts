import { describe, expect, test } from 'vitest'
import type { BattleList } from '../ipc/bindings/BattleList'
import type { BattleView } from '../ipc/bindings/BattleView'
import type { BotView } from '../ipc/bindings/BotView'
import {
	arrange,
	band,
	battleKey,
	isModded,
	isVsAi,
	layoutLabel,
	matches,
	medianChevron,
	regrouped,
	searchKeys,
	spectators,
	stabilize,
	type Row,
} from './battles'

let nextId = 1

function battle(over: Partial<BattleView> = {}): BattleView {
	return {
		id: nextId++,
		founder: 'Host[EU1][001]',
		ip: '',
		port: 0,
		maxPlayers: 16,
		passworded: false,
		locked: false,
		mapHash: '',
		mapName: 'Supreme Isthmus v2.1',
		engineName: 'spring',
		engineVersion: '2026.07.04',
		title: 'a room',
		gameName: 'Beyond All Reason test-31115',
		members: [],
		spectatorCount: 0,
		playerCount: 8,
		layout: null,
		bots: [],
		startRects: [],
		queue: [],
		...over,
	}
}

const row = (
	over: Partial<BattleView> = {},
	running = false,
	hasFriend = false,
	server = 's',
): Row => {
	const room = battle(over)
	return {
		server,
		key: battleKey(server, room.id),
		battle: room,
		running,
		hasFriend,
		refusedAtGate: false,
		chev: null,
		modded: false,
		// As if every host were a person: the server's count, whole.
		spectators: room.spectatorCount,
	}
}

/** Held orders are by key; these tests' rooms are all on one server. */
const held = (...ids: number[]) => ids.map((id) => battleKey('s', id))

const filters = (over: Partial<BattleList> = {}): BattleList => ({
	showPassworded: true,
	showLocked: true,
	showEmpty: true,
	showRunning: true,
	friendsOnly: false,
	mode: 'all',
	sort: 'relevance',
	sortDescending: false,
	...over,
})

const titles = (rows: Row[]) => rows.map((r) => r.battle.title)

describe('search', () => {
	const room = battle({
		title: 'SuPrEmE MuFF | 8v8',
		mapName: 'Supreme Isthmus v2.1',
		founder: 'Host[US4][000]',
		members: ['Host[US4][000]', 'RetDef'],
	})

	test('one word is a substring of any field', () => {
		expect(matches(room, 'muff')).toBe(true)
		expect(matches(room, 'isthmus')).toBe(true)
		expect(matches(room, 'us4')).toBe(true)
		expect(matches(room, 'nonsense')).toBe(false)
	})

	test('a player in the room finds it', () => {
		expect(matches(room, 'retdef')).toBe(true)
	})

	test('several words must all appear, in any field and any order', () => {
		// Chobby's multi-word AND: the words span title and map here.
		expect(matches(room, 'muff isthmus')).toBe(true)
		expect(matches(room, 'isthmus muff')).toBe(true)
		expect(matches(room, 'muff nonsense')).toBe(false)
	})

	test('an empty query keeps everything', () => {
		expect(matches(room, '   ')).toBe(true)
	})
})

describe('what the search completes', () => {
	/** As the list names maps: without the version. */
	const shown = (maps: readonly string[]) =>
		new Map(maps.map((map) => [map, map.replace(/ v[\d.]+$/, '')]))
	const keys = (rows: Row[], query: string, over: Partial<BattleList> = {}) =>
		searchKeys(rows, filters(over), query, query.length, shown)

	const muff = row({
		title: 'MUFF | 8v8 (Ranked!)',
		mapName: 'Supreme Isthmus v2.1',
		members: ['Host[US4][000]', 'RetDef'],
	})
	const raptors = row({
		title: 'Raptors',
		mapName: 'Comet Catcher Remake 1.8',
		members: ['Skywalker'],
	})
	const locked = row({ title: 'Skirmish', locked: true, members: ['SkyHigh'] })

	test('title words, the map as listed, the game and the people, once each', () => {
		const again = row({ title: 'muff 8v8', members: ['retdef'] })
		expect(keys([muff, again], '').sort()).toEqual([
			'8v8',
			'Beyond All Reason test-31115',
			'Host[US4][000]',
			'MUFF',
			'Ranked',
			'RetDef',
			'Supreme Isthmus',
		])
	})

	test('only what the rest of the query and the filters leave on screen', () => {
		const rows = [muff, raptors, locked]
		// The word being finished narrows nothing: it is not a word yet.
		expect(keys(rows, 'muff sky')).toContain('RetDef')
		expect(keys(rows, 'muff sky')).not.toContain('Skywalker')
		expect(keys(rows, 'sky', { showLocked: false })).toContain('Skywalker')
		expect(keys(rows, 'sky', { showLocked: false })).not.toContain('SkyHigh')
	})
})

describe('mode', () => {
	test('reads player-versus-what off the title, which is all the list has', () => {
		expect(isVsAi(battle({ title: 'Coop vs Scavengers | 4v4' }))).toBe(true)
		expect(isVsAi(battle({ title: 'BAR vs AI teams' }))).toBe(true)
		expect(isVsAi(battle({ title: 'Raptor defense PvE' }))).toBe(true)
		expect(isVsAi(battle({ title: 'SuPrEmE MuFF | 8v8' }))).toBe(false)
	})

	test('filters to one side or the other', () => {
		const rows = [
			row({ title: 'Coop vs Raptors' }),
			row({ title: 'SuPrEmE MuFF | 8v8' }),
		]
		expect(titles(arrange(rows, filters({ mode: 'pve' }), ''))).toEqual([
			'Coop vs Raptors',
		])
		expect(titles(arrange(rows, filters({ mode: 'pvp' }), ''))).toEqual([
			'SuPrEmE MuFF | 8v8',
		])
	})

	test('an idle modded room has no side yet, so both filters keep it', () => {
		const rows = [
			{ ...row({ title: 'Mods 1', playerCount: 0 }), modded: true },
			{ ...row({ title: 'Mods 2 | 4v4', playerCount: 6 }), modded: true },
			{ ...row({ title: 'Host 3', playerCount: 0 }), modded: false },
		]
		expect(titles(arrange(rows, filters({ mode: 'pve' }), ''))).toEqual([
			'Mods 1',
		])
		// Sorted: this is about what is kept, not the order it comes in.
		expect(titles(arrange(rows, filters({ mode: 'pvp' }), '')).sort()).toEqual([
			'Host 3',
			'Mods 1',
			'Mods 2 | 4v4',
		])
	})
})

describe('friends only', () => {
	test('narrows the list to rooms with someone you know in them', () => {
		const rows = [
			row({ title: 'with a friend' }, false, true),
			row({ title: 'strangers' }),
		]
		expect(titles(arrange(rows, filters({ friendsOnly: true }), ''))).toEqual([
			'with a friend',
		])
		expect(titles(arrange(rows, filters(), '')).length).toBe(2)
	})
})

describe('filters', () => {
	const rows = [
		row({ title: 'open' }),
		row({ title: 'locked', locked: true }),
		row({ title: 'passworded', passworded: true }),
		row({ title: 'idle', playerCount: 0 }),
		row({ title: 'running' }, true),
		row({ title: 'running but empty', playerCount: 0 }, true),
	]

	test('turning one off removes exactly that kind of room', () => {
		expect(
			titles(arrange(rows, filters({ showLocked: false }), '')),
		).not.toContain('locked')
		expect(
			titles(arrange(rows, filters({ showPassworded: false }), '')),
		).not.toContain('passworded')
		expect(
			titles(arrange(rows, filters({ showRunning: false }), '')),
		).not.toContain('running')
	})

	test('turning empty off spares the ones with a game in progress', () => {
		const kept = titles(arrange(rows, filters({ showEmpty: false }), ''))
		expect(kept).not.toContain('idle')
		expect(kept).toContain('running but empty')
	})
})

describe("relevance, which is Chobby's order", () => {
	test('open before running before locked before passworded', () => {
		const rows = [
			row({ title: 'passworded', passworded: true }),
			row({ title: 'locked', locked: true }),
			row({ title: 'running' }, true),
			row({ title: 'open' }),
		]
		expect(titles(arrange(rows, filters(), ''))).toEqual([
			'open',
			'running',
			'locked',
			'passworded',
		])
	})

	test('player count decides inside a band', () => {
		const rows = [
			row({ title: 'few', playerCount: 2 }),
			row({ title: 'many', playerCount: 14 }),
			row({ title: 'some', playerCount: 8 }),
		]
		expect(titles(arrange(rows, filters(), ''))).toEqual([
			'many',
			'some',
			'few',
		])
	})

	test('spectators break a player-count tie, busiest audience first', () => {
		const rows = [
			row({ title: 'unwatched', playerCount: 8, spectatorCount: 0, id: 3 }),
			row({ title: 'popular', playerCount: 8, spectatorCount: 5, id: 1 }),
			row({ title: 'watched', playerCount: 8, spectatorCount: 2, id: 2 }),
		]
		expect(titles(arrange(rows, filters(), ''))).toEqual([
			'popular',
			'watched',
			'unwatched',
		])
	})

	test('an idle empty room sinks below a busy one, but not below a running one', () => {
		const rows = [
			row({ title: 'idle', playerCount: 0 }),
			row({ title: 'busy', playerCount: 4 }),
			row({ title: 'running empty', playerCount: 0 }, true),
		]
		expect(titles(arrange(rows, filters(), ''))).toEqual([
			'busy',
			'running empty',
			'idle',
		])
	})

	test('a room whose friends-only gate turned us away sinks to the locked band, unless a friend is in it', () => {
		const rows = [
			{
				...row({ title: 'turned away', playerCount: 14 }),
				refusedAtGate: true,
			},
			row({ title: 'running' }, true),
			{
				...row({ title: 'a friend inside', playerCount: 4 }, false, true),
				refusedAtGate: true,
			},
		]
		expect(titles(arrange(rows, filters(), ''))).toEqual([
			'a friend inside',
			'running',
			'turned away',
		])
	})

	test('passworded rooms are alphabetical among themselves', () => {
		const rows = [
			row({ title: 'zulu', passworded: true }),
			row({ title: 'alpha', passworded: true }),
		]
		expect(titles(arrange(rows, filters(), ''))).toEqual(['alpha', 'zulu'])
	})

	test('the order does not flicker when two rooms tie', () => {
		const a = row({ title: 'a', playerCount: 8 })
		const b = row({ title: 'b', playerCount: 8 })
		expect(titles(arrange([a, b], filters(), ''))).toEqual(
			titles(arrange([b, a], filters(), '')),
		)
	})

	test('the server placed first leads inside a band however few it seats, and never across bands', () => {
		const rows = [
			row({ title: 'bar full', playerCount: 16 }, false, false, 'bar'),
			row({ title: 'mods small', playerCount: 2 }, false, false, 'mods'),
			row({ title: 'bar running' }, true, false, 'bar'),
			row({ title: 'mods idle', playerCount: 0 }, false, false, 'mods'),
		]
		expect(titles(arrange(rows, filters(), '', ['mods', 'bar']))).toEqual([
			'mods small',
			'bar full',
			'bar running',
			'mods idle',
		])
	})

	test('a server nobody placed comes after the placed ones', () => {
		const rows = [
			row({ title: 'new full', playerCount: 16 }, false, false, 'new'),
			row({ title: 'mods small', playerCount: 2 }, false, false, 'mods'),
		]
		expect(titles(arrange(rows, filters(), '', ['mods']))).toEqual([
			'mods small',
			'new full',
		])
	})
})

describe('sorting by a column', () => {
	const rows = [
		row({ title: 'beta', mapName: 'Zulu', founder: 'carol', playerCount: 4 }),
		row({
			title: 'alpha',
			mapName: 'Yankee',
			founder: 'alice',
			playerCount: 12,
		}),
		row({ title: 'gamma', mapName: 'Xray', founder: 'bob', playerCount: 8 }),
	]

	test('ascending and descending are mirror images', () => {
		expect(titles(arrange(rows, filters({ sort: 'title' }), ''))).toEqual([
			'alpha',
			'beta',
			'gamma',
		])
		expect(
			titles(
				arrange(rows, filters({ sort: 'title', sortDescending: true }), ''),
			),
		).toEqual(['gamma', 'beta', 'alpha'])
	})

	test('rank sorts on the median, unknown rooms last going down', () => {
		const ranked = [
			{ ...row({ id: 1, title: 'unknown' }), chev: null },
			{ ...row({ id: 2, title: 'low' }), chev: 0 },
			{ ...row({ id: 3, title: 'high' }), chev: 4.5 },
		]
		expect(
			titles(
				arrange(ranked, filters({ sort: 'rank', sortDescending: true }), ''),
			),
		).toEqual(['high', 'low', 'unknown'])
	})

	test('map sorts on its own field', () => {
		// Xray, Yankee, Zulu.
		expect(titles(arrange(rows, filters({ sort: 'map' }), ''))).toEqual([
			'gamma',
			'alpha',
			'beta',
		])
	})

	test('a column sort ignores the bands relevance cares about', () => {
		const banded = [
			row({ title: 'locked big', locked: true, playerCount: 16 }),
			row({ title: 'open small', playerCount: 1 }),
		]
		expect(
			titles(
				arrange(banded, filters({ sort: 'players', sortDescending: true }), ''),
			),
		).toEqual(['locked big', 'open small'])
	})

	test('a column sort ignores the order of the servers', () => {
		const placed = [
			row({ title: 'bar full', playerCount: 16 }, false, false, 'bar'),
			row({ title: 'mods small', playerCount: 2 }, false, false, 'mods'),
		]
		const byPlayers = filters({ sort: 'players', sortDescending: true })
		expect(titles(arrange(placed, byPlayers, '', ['mods', 'bar']))).toEqual([
			'bar full',
			'mods small',
		])
	})
})

describe('modded rooms', () => {
	test('are the mods server’s, or any game that is not BAR', () => {
		const mods = 'server.pve.bar'
		expect(isModded(battle(), 's', mods)).toBe(false)
		expect(isModded(battle(), mods, mods)).toBe(true)
		expect(
			isModded(battle({ gameName: 'SplinterFaction 0.1.86' }), 's', mods),
		).toBe(true)
		expect(
			isModded(battle({ gameName: 'beyond all reason dev' }), 's', null),
		).toBe(false)
		// A title that says so counts, as our autohosts name their rooms.
		expect(isModded(battle({ title: 'Mutators 1' }), 's', null)).toBe(true)
		expect(isModded(battle({ title: 'chill 8v8 with mods' }), 's', null)).toBe(
			true,
		)
		expect(isModded(battle({ title: 'a mod for the dust' }), 's', null)).toBe(
			false,
		)
	})

	test('come first under the Mods order, and where the bands put them under relevance', () => {
		const rows = [
			{ ...row({ title: 'plain', playerCount: 9 }), modded: false },
			{ ...row({ title: 'modded', playerCount: 2 }), modded: true },
		]
		expect(titles(arrange(rows, filters({ sort: 'modded' }), ''))).toEqual([
			'modded',
			'plain',
		])
		expect(titles(arrange(rows, filters(), ''))).toEqual(['plain', 'modded'])
	})

	test('an empty modded autohost outranks a busy plain room under the Mods order', () => {
		const rows = [
			{ ...row({ title: 'plain busy', playerCount: 9 }), modded: false },
			{ ...row({ title: 'Mods 1', playerCount: 0 }), modded: true },
		]
		expect(titles(arrange(rows, filters({ sort: 'modded' }), ''))).toEqual([
			'Mods 1',
			'plain busy',
		])
	})
})

describe('holding the order still under the pointer', () => {
	const ids = (rows: Row[]) => rows.map((r) => r.battle.id)

	test('a fresh sort does not move rows the reader is looking at', () => {
		const resorted = [
			row({ id: 3, playerCount: 9 }),
			row({ id: 1, playerCount: 8 }),
			row({ id: 2, playerCount: 7 }),
		]
		// The reader froze the list when it read 1, 2, 3.
		expect(ids(stabilize(resorted, held(1, 2, 3)))).toEqual([1, 2, 3])
	})

	test('a room that closed drops out; the rest stay put', () => {
		const resorted = [row({ id: 3 }), row({ id: 1 })]
		expect(ids(stabilize(resorted, held(1, 2, 3)))).toEqual([1, 3])
	})

	test('a room that opened appends at the bottom, in sorted order', () => {
		const resorted = [
			row({ id: 9, playerCount: 16 }),
			row({ id: 1, playerCount: 8 }),
			row({ id: 4, playerCount: 2 }),
		]
		// 9 and 4 are new: they arrive below, keeping their order relative to
		// each other, rather than teleporting into the middle of the reading.
		expect(ids(stabilize(resorted, held(1)))).toEqual([1, 9, 4])
	})

	test('the same id on two servers is two rooms', () => {
		const both = [
			row({ id: 1 }, false, false, 'a'),
			row({ id: 1 }, false, false, 'b'),
		]
		expect(stabilize(both, ['b/1', 'a/1']).map((r) => r.server)).toEqual([
			'b',
			'a',
		])
	})

	test('holding nothing is the sorted list itself', () => {
		const resorted = [row({ id: 2 }), row({ id: 1 })]
		expect(ids(stabilize(resorted, held()))).toEqual([2, 1])
	})

	describe('a room that changes band', () => {
		// Held while all of 1-3 were open and 4 was running; then 2's game
		// started, which the fresh sort puts below 3 and among the running.
		const before = [
			row({ id: 1, playerCount: 8 }),
			row({ id: 2, playerCount: 4 }),
			row({ id: 3, playerCount: 1 }),
			row({ id: 4, playerCount: 9 }, true),
		]
		const bands = new Map(before.map((r) => [r.key, band(r)]))
		const now = arrange(
			[
				before[0]!,
				row({ id: 2, playerCount: 4 }, true),
				before[2]!,
				before[3]!,
			],
			filters(),
			'',
		)

		test('leaves its held place for the one the sort gives it', () => {
			const moved = regrouped(now, bands)
			expect([...moved]).toEqual([battleKey('s', 2)])
			expect(ids(stabilize(now, held(1, 2, 3, 4), moved))).toEqual([1, 3, 4, 2])
		})

		test('a changed player count alone moves nothing', () => {
			const fuller = [row({ id: 3, playerCount: 12 }), ...before.slice(0, 2)]
			expect(regrouped(fuller, bands).size).toBe(0)
		})

		test('lands among held rooms, above the rooms that opened since', () => {
			const opened = row({ id: 7, playerCount: 2 })
			const fresh = arrange([...now, opened], filters(), '')
			const moved = regrouped(fresh, bands)
			expect(ids(stabilize(fresh, held(1, 2, 3, 4), moved))).toEqual([
				1, 3, 4, 2, 7,
			])
		})
	})
})

describe('band', () => {
	test('follows relevance: open, running, idle, then locked, then passworded', () => {
		const open = row({ playerCount: 3 })
		const running = row({ playerCount: 3 }, true)
		const idle = row({ playerCount: 0 })
		const locked = row({ playerCount: 3, locked: true })
		const passworded = row({ playerCount: 3, passworded: true })
		const bands = [open, running, idle, locked, passworded].map(band)
		expect(bands).toEqual([...bands].sort((a, b) => a - b))
		expect(new Set(bands).size).toBe(5)
	})
})

describe('layoutLabel', () => {
	const shaped = (teams: number, teamSize: number, over = {}) =>
		layoutLabel(battle({ layout: { teams, teamSize }, ...over }))

	test('a room with two or more teams is said as a matchup', () => {
		expect(shaped(2, 8)).toBe('8v8')
		expect(shaped(4, 4)).toBe('4v4v4v4')
	})

	test('one team of several against AI is co-op, by title or by its bots', () => {
		expect(shaped(1, 6, { title: 'Raptors vs AI' })).toBe('coop')
		const raptor = { name: 'Raptors', ai: 'RaptorsDefense' } as BotView
		expect(shaped(1, 6, { bots: [raptor] })).toBe('coop')
	})

	test('one team of several without AI keeps its raw shape', () => {
		expect(shaped(1, 100)).toBe('1v100')
		expect(shaped(1, 1)).toBe('1v1')
		expect(shaped(1, 1, { title: 'vs AI' })).toBe('1v1')
	})

	test('a room that never said its shape says nothing', () => {
		expect(layoutLabel(battle())).toBe('')
	})
})

describe('a room’s median chevron', () => {
	test('is the middle one, not the average', () => {
		// The mean here is 2.5, which describes nobody in the room.
		expect(medianChevron([1, 1, 1, 1, 1, 7])).toBe(1)
	})

	test('splits the difference when the count is even', () => {
		expect(medianChevron([1, 2, 4, 5])).toBe(3)
		expect(medianChevron([2, 3])).toBe(2.5)
	})

	test('is nothing at all when nobody here is known', () => {
		expect(medianChevron([])).toBeNull()
	})
})

describe('the people watching a room', () => {
	const person = (bot: boolean) => ({
		status: { inGame: false, away: false, rank: 0, moderator: false, bot },
	})
	const hosted = (spectatorCount: number) =>
		battle({ founder: 'Host[EU1][001]', spectatorCount })

	test('leave out the autohost, which the server counts as one of them', () => {
		const users = { 'Host[EU1][001]': person(true) }
		expect(spectators(hosted(3), users)).toBe(2)
		// A room just opened: the server's one spectator is the host itself.
		expect(spectators(hosted(1), users)).toBe(0)
	})

	test('count a person hosting like anyone else', () => {
		const users = { 'Host[EU1][001]': person(false) }
		expect(spectators(hosted(3), users)).toBe(3)
	})

	test('take the server at its word about a host it has not described', () => {
		expect(spectators(hosted(3), {})).toBe(3)
	})

	test('never go below nothing', () => {
		expect(spectators(hosted(0), { 'Host[EU1][001]': person(true) })).toBe(0)
	})
})
