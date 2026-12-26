import { describe, expect, test } from 'vitest'
import { sourceNote } from './catalogue'

const GAME = 'Beyond All Reason test-32368-452d1d6'
const OLDER = 'Beyond All Reason test-32362-9633836'

describe('where the option list came from', () => {
	const note = (version: string | null, installed: boolean) =>
		sourceNote(GAME, { version, installed, options: [] })

	test('goes unsaid when it is the game’s own', () => {
		expect(note(GAME, true)).toBeNull()
	})

	test('names the version standing in, and the one waited for', () => {
		expect(note(OLDER, false)).toBe(
			'Options of test-32362-9633836 until test-32368-452d1d6 is installed',
		)
	})

	test('does not promise an install that has already happened', () => {
		expect(note(OLDER, true)).toBe(
			'Options of test-32362-9633836: those of test-32368-452d1d6 could not be read',
		)
	})

	test('says why the settings are bare when no version is here', () => {
		expect(note(null, false)).toBe(
			'test-32368-452d1d6 is not installed: settings by key only',
		)
		expect(note(null, true)).toBe(
			'The options of test-32368-452d1d6 could not be read: settings by key only',
		)
	})

	test('a game with no version in its name goes by its name', () => {
		expect(
			sourceNote('Some Game', { version: null, installed: false, options: [] }),
		).toBe('Some Game is not installed: settings by key only')
	})
})
