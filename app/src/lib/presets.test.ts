import { describe, expect, test } from 'vitest'
import type { Preset } from '../ipc/bindings/Preset'
import type { Plan } from '../ipc/bindings/Plan'
import {
	DEFAULT_SORT,
	loadOutcome,
	search,
	sort,
	tweakCount,
	when,
} from './presets'

const preset = (over: Partial<Preset> = {}): Preset => ({
	name: 'a preset',
	map: 'Supreme Isthmus v2.1',
	modoptions: {},
	battle: {},
	startBoxes: {},
	bots: {},
	created: 1000,
	updated: 1000,
	lastUsed: null,
	...over,
})

const names = (presets: Preset[]) => presets.map((p) => p.name)

describe('ordering saved setups', () => {
	test('last used is the order they open in', () => {
		expect(DEFAULT_SORT).toBe('used')
	})

	test('a preset never used sorts last, whichever way the column points', () => {
		const all = [
			preset({ name: 'never', lastUsed: null }),
			preset({ name: 'old', lastUsed: 100 }),
			preset({ name: 'recent', lastUsed: 900 }),
		]
		// Descending: most recent first, and "never" is not the most recent.
		expect(names(sort(all, 'used', true))).toEqual(['recent', 'old', 'never'])
		// Ascending: "never" is not the earliest date either — it is no date.
		expect(names(sort(all, 'used', false))).toEqual(['never', 'old', 'recent'])
	})

	test('among equals, the one changed last comes first', () => {
		const all = [
			preset({ name: 'saved long ago', updated: 100 }),
			preset({ name: 'just saved', updated: 900 }),
			preset({ name: 'used', updated: 10, lastUsed: 50 }),
		]
		expect(names(sort(all, DEFAULT_SORT, true))).toEqual([
			'used',
			'just saved',
			'saved long ago',
		])
		expect(names(sort(all, 'map', false))).toEqual([
			'just saved',
			'saved long ago',
			'used',
		])
	})

	test('equal values keep a stable order rather than shuffling', () => {
		const all = [
			preset({ name: 'b', updated: 5 }),
			preset({ name: 'a', updated: 5 }),
			preset({ name: 'c', updated: 5 }),
		]
		expect(names(sort(all, 'updated', true))).toEqual(['a', 'b', 'c'])
		expect(names(sort(all, 'updated', false))).toEqual(['a', 'b', 'c'])
	})

	test('names read as text, not as numbers', () => {
		const all = [preset({ name: 'Zulu' }), preset({ name: 'alpha' })]
		expect(names(sort(all, 'name', false))).toEqual(['alpha', 'Zulu'])
	})

	test('sorting does not disturb the list it was given', () => {
		const all = [preset({ name: 'b' }), preset({ name: 'a' })]
		sort(all, 'name', false)
		expect(names(all)).toEqual(['b', 'a'])
	})

	test('size is how many settings a preset carries', () => {
		const all = [
			preset({ name: 'small', modoptions: { a: '1' } }),
			preset({ name: 'big', modoptions: { a: '1', b: '2', c: '3' } }),
		]
		expect(names(sort(all, 'options', true))).toEqual(['big', 'small'])
	})
})

describe('finding one', () => {
	const all = [
		preset({ name: 'raptor hell', map: 'Comet Catcher Remake 1.8' }),
		preset({ name: 'scav party', map: 'Supreme Isthmus v2.1' }),
	]

	test('the name and the map are both searched', () => {
		expect(names(search(all, 'raptor'))).toEqual(['raptor hell'])
		expect(names(search(all, 'isthmus'))).toEqual(['scav party'])
	})

	test('every word has to match, in any order', () => {
		expect(names(search(all, 'comet raptor'))).toEqual(['raptor hell'])
		expect(search(all, 'raptor isthmus')).toEqual([])
	})

	test('nothing typed is everything', () => {
		expect(search(all, '   ')).toHaveLength(2)
	})
})

describe('describing one', () => {
	test('only a filled tweak slot counts as one', () => {
		const held = preset({
			modoptions: {
				tweakdefs1: 'LS1OdXR0eUI',
				tweakunits3: 'LS1TcGhlcmU',
				// Cleared slots are written as a single character, not removed.
				tweakdefs2: '0',
				raptor_endless: '1',
			},
		})
		expect(tweakCount(held)).toBe(2)
	})

	test('dates read as ages until they are old enough to be dates', () => {
		const now = 10_000_000_000
		const secondsNow = Math.floor(now / 1000)
		expect(when(null, now)).toBe('never')
		expect(when(secondsNow - 10, now)).toBe('just now')
		expect(when(secondsNow - 60 * 30, now)).toBe('30m ago')
		expect(when(secondsNow - 3600 * 5, now)).toBe('5h ago')
		expect(when(secondsNow - 86400 * 3, now)).toBe('3d ago')
		// Beyond a fortnight the age stops meaning anything; the date does.
		expect(when(secondsNow - 86400 * 400, now)).toMatch(/^\d{4}-\d{2}-\d{2}$/)
	})

	test('a clock that disagrees does not produce a negative age', () => {
		const now = 1_000_000
		expect(when(Math.floor(now / 1000) + 500, now)).toBe('just now')
	})
})

describe('what a load says it did', () => {
	const plan = (
		lines: number,
		alreadySet = 0,
		bots = 0,
		botsRemoved = 0,
	): Plan => ({
		lines: Array.from({ length: lines }, (_, at) => `!bSet a${at} 1`),
		startBoxes: [],
		startBoxesUnsent: false,
		alreadySet,
		bots,
		botsRemoved,
		botOptionsUnsent: false,
	})

	test('the AIs a load adds are counted', () => {
		expect(loadOutcome(plan(0, 0, 2), false)).toBe('loaded, 2 AIs added')
		expect(loadOutcome(plan(0, 0, 1), true)).toBe(
			'the settings already match, 1 AI added',
		)
		expect(loadOutcome(plan(10, 0, 2), true)).toBe(
			'sending 10 commands, 2 AIs added. About 11s — the host only accepts so many at once.',
		)
	})

	test('the AIs a played game takes out are counted', () => {
		expect(loadOutcome(plan(0, 0, 1, 2), true)).toBe(
			'the settings already match, 1 AI added, 2 AIs removed',
		)
		expect(loadOutcome(plan(0, 0, 0, 1), true)).toBe(
			'the settings already match, 1 AI removed',
		)
	})

	test("the AIs' own options are said to stay behind, AIs added or not", () => {
		const unsent = (...counts: Parameters<typeof plan>): Plan => ({
			...plan(...counts),
			botOptionsUnsent: true,
		})
		const note =
			"The AIs' own options, difficulty included, stay behind: a lobby hosted by a player keeps none, so each AI plays at its defaults."
		expect(loadOutcome(unsent(0, 0, 1), false)).toBe(
			`loaded, 1 AI added. ${note}`,
		)
		expect(loadOutcome(unsent(0), true)).toBe(
			`the settings already match. ${note}`,
		)
		expect(loadOutcome(unsent(10), true)).toBe(
			`sending 10 commands. About 11s — the host only accepts so many at once. ${note}`,
		)
	})

	test('a room of your own is simply that way now', () => {
		expect(loadOutcome(plan(0), false)).toBe('loaded')
		expect(loadOutcome(plan(0, 3), false)).toBe('loaded, 3 already set')
	})

	test('a hosted room is still being asked', () => {
		expect(loadOutcome(plan(0, 4), true)).toBe('the room already matches')
		expect(loadOutcome(plan(10, 2), true)).toBe(
			'sending 10 commands, 2 already set. About 11s — the host only accepts so many at once.',
		)
	})
})
