import { describe, expect, test } from 'vitest'
import { dropModel, modelFor, seedModel } from './monaco'

describe('a document model', () => {
	test('started empty, takes a laid-out tweak back exactly as given', () => {
		// The slot's model is made before anything is written in it. Seeded
		// with the room's text, it must hand that same text back: the store
		// compares the two to say whether the slot holds an unsent edit.
		const model = modelFor('#battle', 'slot:test-empty', '', 'lua')
		const text = '-- Name\ndo\n\tlocal x = 1\nend\n'
		seedModel(model, text)
		expect(model.getValue()).toBe(text)
		dropModel('#battle', 'slot:test-empty')
	})

	test('made from Windows line endings, holds the editor’s own', () => {
		const model = modelFor(
			'#battle',
			'draft:test-crlf',
			'-- Name\r\nreturn {}\r\n',
			'lua',
		)
		expect(model.getValue()).toBe('-- Name\nreturn {}\n')
		dropModel('#battle', 'draft:test-crlf')
	})

	test('of a slot is its workspace’s, so undo never brings back another room’s text', async () => {
		const online = modelFor('#battle', 'slot:test-rooms', '-- online\n', 'lua')
		const skirmish = modelFor(
			'#skirmish',
			'slot:test-rooms',
			'-- skirmish\n',
			'lua',
		)
		await skirmish.undo()
		expect(skirmish.getValue()).toBe('-- skirmish\n')
		expect(online.getValue()).toBe('-- online\n')
		for (const space of ['#battle', '#skirmish']) {
			dropModel(space, 'slot:test-rooms')
		}
	})

	test('of a draft is its workspace’s too, and deleting the draft drops every room’s', async () => {
		// The file is shared; what each room has typed into it since is not.
		const online = modelFor('#battle', 'draft:test-rooms', '-- online\n', 'lua')
		const skirmish = modelFor(
			'#skirmish',
			'draft:test-rooms',
			'-- skirmish\n',
			'lua',
		)
		await skirmish.undo()
		expect(skirmish.getValue()).toBe('-- skirmish\n')

		dropModel('#battle', 'draft:test-rooms')
		expect(online.isDisposed()).toBe(true)
		expect(skirmish.isDisposed()).toBe(true)
	})
})
