import { describe, expect, test } from 'vitest'
import type { FamilyProgress } from '../ipc/bindings/FamilyProgress'
import {
	arrivalText,
	progressClause,
	progressHelp,
	progressShare,
	progressText,
} from './familyProgress'

function progress(over: Partial<FamilyProgress> = {}): FamilyProgress {
	return {
		family: 'Apex',
		stage: 'collecting',
		placement: 'others',
		recentGames: 767,
		games: 760,
		needed: 1498,
		expectedDay: '2027-01-17',
		asOf: '2026-12-05',
		...over,
	}
}

describe('how far an AI is from a win chance', () => {
	test('a share in whole percent, never 100 before it arrives', () => {
		expect(progressShare(progress())).toBe(50)
		expect(progressShare(progress({ games: 1497 }))).toBe(99)
		expect(progressShare(progress({ needed: null }))).toBeNull()
	})

	test('when it arrives: a month, or nothing when that is not clear', () => {
		expect(arrivalText(progress())).toBe(
			'about January 2027 at the current pace',
		)
		// A year out is no forecast, and the service sends no day it is unsure of.
		expect(arrivalText(progress({ expectedDay: '2059-04-26' }))).toBe('')
		expect(arrivalText(progress({ expectedDay: null }))).toBe('')
		expect(arrivalText(progress({ expectedDay: 'soon' }))).toBe('')
	})

	test('without a clear date the count stands alone', () => {
		expect(progressClause(progress({ expectedDay: null }))).toBe(
			'760 of the 1,498 games it needs (50%)',
		)
		expect(progressText(progress({ expectedDay: '2059-04-26' }))).toBe(
			'No win chance for Apex yet: 760 of the 1,498 games it needs (50%).',
		)
	})

	test('each stage in a sentence; an AI with a win chance has none', () => {
		expect(progressText(progress())).toBe(
			'No win chance for Apex yet: 760 of the 1,498 games it needs (50%), about January 2027 at the current pace.',
		)
		expect(
			progressText(
				progress({
					family: 'Sweet',
					stage: 'tracking',
					games: 42,
					needed: 50,
				}),
			),
		).toMatch(/^Sweet is not tracked as an AI of its own yet: 42 of the 50/)
		expect(progressText(progress({ stage: 'not_passed' }))).toBe(
			'Apex has the games, but its win chance did not pass the service’s accuracy test this release.',
		)
		expect(progressText(progress({ stage: 'scored' }))).toBe('')
		expect(progressClause(progress({ games: null }))).toBe('')
		expect(progressText(progress({ games: null }))).toBe(
			'No win chance for Apex yet.',
		)
	})

	test('the help says a count earns a test, not a number', () => {
		expect(progressHelp(progress())).toContain('a test, not a number')
		expect(progressHelp(progress({ stage: 'tracking', needed: 50 }))).toContain(
			'Once Apex has 50 games',
		)
		expect(progressHelp(progress({ stage: 'scored' }))).toBe('')
	})
})
