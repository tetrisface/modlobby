import { describe, expect, test } from 'vitest'
import { EMOJI, picture, split } from './emoji'

const drawn = (text: string) =>
	split(text)
		.filter((piece) => piece.name)
		.map((piece) => piece.name)

describe('finding shortcodes in what someone said', () => {
	test('one is found among words, and the words are kept', () => {
		expect(split('gg :wave: all')).toEqual([
			{ text: 'gg ' },
			{ text: ':wave:', name: 'wave' },
			{ text: ' all' },
		])
	})

	test('run together, each is found', () => {
		expect(drawn(':tada::tada::100:')).toEqual(['tada', 'tada', '100'])
	})

	test('a name Chobby does not know stays text, and hides none beside it', () => {
		expect(split(':foo: at 12:30')).toEqual([{ text: ':foo: at 12:30' }])
		expect(drawn(':foo:wave:')).toEqual(['wave'])
	})
})

test('every emoji has a picture for where the font has none', () => {
	expect(Object.keys(EMOJI).filter((name) => !picture(name))).toEqual([])
})
