import { expect, test } from 'vitest'
import type { BattleStages } from '../../ipc/bindings/BattleStages'
import { type Working, about, doneOf, stagesOf, timeLeft } from './generation'

const MINUTE = 60
const NEW: BattleStages = { searched: false, planned: null, filmed: 0 }
const SEARCHED: BattleStages = { ...NEW, searched: true }
const at = (work: Partial<Working>): Working => ({
	battle: 0,
	work: 'searching',
	share: 0,
	since: 0,
	had: 0,
	from: 0,
	...work,
})

/** Minutes left of battles of forty minutes each, with so many engines. */
const by =
	(engines: number) =>
	(...battles: [BattleStages, Working?][]) => {
		const searches = battles.filter(([{ searched }]) => !searched).length
		const beside = Math.min(engines, searches)
		return Math.round(
			timeLeft(
				battles.map(([stages, work], place) =>
					stagesOf(place, 40 * MINUTE, stages, work, beside),
				),
				engines,
			) / MINUTE,
		)
	}
const left = by(1)

test('the time left is what was measured, and less with every stage done', () => {
	const planned = (shots: number, filmed: number): BattleStages => ({
		searched: true,
		planned: shots,
		filmed,
	})
	const all = [
		// 3 searches of 10 minutes; 3 film runs of 9, and 5 + 1 + 1 shots of a
		// third of one.
		left([NEW], [NEW], [NEW]),
		left([SEARCHED], [NEW], [NEW]),
		left([SEARCHED], [SEARCHED], [NEW]),
		// What the searches found may be less than the most there can be.
		left([planned(3, 0)], [planned(1, 0)], [planned(0, 0)]),
		left([planned(3, 2)], [planned(1, 0)], [planned(0, 0)]),
		left([planned(3, 3)], [planned(1, 0)], [planned(0, 0)]),
		left([planned(3, 3)], [planned(1, 1)], [planned(0, 0)]),
	]
	expect(all).toEqual([59, 49, 39, 19, 19, 9, 0])
})

test('an engine goes on with the next search when it is done with one', () => {
	// Searches of 10 minutes alone, 12½ by two engines and 15 by three, and 29
	// of filming.
	const all = [1, 2, 3, 4].map((engines) => by(engines)([NEW], [NEW], [NEW]))
	expect(all).toEqual([59, 54, 44, 44])
	const search = at({ share: 0 })
	expect(by(3)([NEW, search], [NEW, search], [NEW, search])).toBe(44)
	expect(by(2)([NEW, search], [NEW, search], [NEW])).toBe(54)
	// With a minute left of both under way, the third is not begun before.
	const ending = at({ share: 0.9, since: 11 * MINUTE })
	expect(by(2)([NEW], [NEW, ending], [NEW, ending])).toBe(43)
	// The one that has a minute left goes on with it.
	expect(by(2)([NEW, search], [NEW, ending], [NEW])).toBe(43)
	expect(by(2)([NEW, search], [NEW, ending])).toBe(33)
})

test('three searches side by side and their films take what they once took', () => {
	// The owner's of 30 December 2026: 64 minutes, 25 of them searching.
	const battles = [3643, 2421, 3729].map((seconds, place) =>
		stagesOf(place, seconds, NEW, undefined, 3),
	)
	const minutes = timeLeft(battles, 3) / MINUTE
	expect(minutes).toBeGreaterThan(61)
	expect(minutes).toBeLessThan(67)
})

test('a stage under way is held to its own speed, the further the more', () => {
	const alone = (share: number, minutes: number) =>
		Math.round(
			stagesOf(0, 40 * MINUTE, NEW, at({ share, since: minutes * MINUTE }))
				.search.left / MINUTE,
		)
	// As measured: 10 minutes in all.
	expect([alone(0, 0), alone(0.5, 5)]).toEqual([10, 5])
	// Half of it took 20 minutes, and nine tenths took 36.
	expect([alone(0.5, 20), alone(0.9, 36)]).toEqual([13, 4])
	// Heard of from the middle on, by a page that was loaded again.
	const half = at({ share: 0.5, from: 0.5 })
	expect(stagesOf(0, 40 * MINUTE, NEW, half).search.left).toBe(5 * MINUTE)
	const reached = at({ ...half, work: 'filming' })
	expect(left([{ ...SEARCHED, planned: 1 }, reached])).toBe(5)
	// The engine starting is no speed to go by.
	const starting = at({ work: 'loading', since: 5 * MINUTE })
	expect(stagesOf(0, 40 * MINUTE, NEW, starting).search).toEqual({
		state: 'busy',
		share: 0,
		left: 10 * MINUTE,
	})
})

test('filming is as far as its shots are, and keeps those it had', () => {
	const film = (filmed: number, work?: Partial<Working>) =>
		stagesOf(
			0,
			40 * MINUTE,
			{ searched: true, planned: 5, filmed },
			work && at({ work: 'filming', had: 1, ...work }),
		).film.share
	// 27 thirds of a minute to reach the shots, and 5 of one third: one was
	// here before.
	expect(film(1)).toBeCloseTo(1 / 32)
	expect(film(1, { work: 'loading' })).toBeCloseTo(1 / 32)
	expect(film(1, { share: 0.5 })).toBeCloseTo(14.5 / 32)
	expect(film(3, { share: 0.5 })).toBeCloseTo(16.5 / 32)
	expect(film(4, { share: 0.99 })).toBeCloseTo(30.7 / 32)
	// Paused there, it has its shots and has to reach the last one again.
	expect(film(4)).toBeCloseTo(4 / 32)
})

test('all of it is as far as its battles are, a longer one counting more', () => {
	const done = (...battles: [number, BattleStages, Working?][]) =>
		doneOf(
			battles.map(([minutes, stages, work], place) => ({
				seconds: minutes * MINUTE,
				...stagesOf(place, minutes * MINUTE, stages, work),
			})),
		)
	const filmed = { searched: true, planned: 1, filmed: 1 }
	expect(done()).toBe(0)
	expect(done([60, NEW], [20, NEW])).toBe(0)
	expect(done([60, SEARCHED], [20, NEW])).toBeCloseTo(60 / 160)
	expect(done([60, NEW, at({ share: 0.5 })], [20, NEW])).toBeCloseTo(30 / 160)
	expect(done([60, filmed], [20, filmed])).toBe(1)
})

test('what ended without its result has failed, and is not waited for', () => {
	const ended = at({ share: 1 })
	const states = (stages: BattleStages, work?: Working) => {
		const { search, film } = stagesOf(1, 40 * MINUTE, stages, work)
		return [search.state, film.state, search.left + film.left]
	}
	expect(states(NEW, ended)).toEqual(['failed', 'failed', 0])
	expect(
		states({ ...SEARCHED, planned: 2 }, at({ work: 'filming', share: 1 })),
	).toEqual(['done', 'failed', 0])
	// Its search is over, and it waits for its turn to be filmed.
	expect(states(SEARCHED, ended)).toEqual(['done', 'waits', 9 * MINUTE + 20])
	// Another's search failed: how many shots there are to be is not known.
	expect(
		states({ ...SEARCHED, filmed: 1 }, at({ work: 'filming', share: 1 })),
	).toEqual(['done', 'done', 0])
})

test.each([
	[20, 'a few minutes'],
	[7 * MINUTE, 'a few minutes'],
	[23 * MINUTE, 'about 25 minutes'],
	[57 * MINUTE, 'about 55 minutes'],
	[58 * MINUTE, 'about an hour'],
	[67 * MINUTE, 'about an hour'],
	[74 * MINUTE, 'about 1¼ hours'],
	[84 * MINUTE, 'about 1½ hours'],
	[104 * MINUTE, 'about 1¾ hours'],
	[121 * MINUTE, 'about 2 hours'],
])('%d seconds are %s', (seconds, said) => {
	expect(about(seconds)).toBe(said)
})
