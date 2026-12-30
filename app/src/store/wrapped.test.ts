import { beforeEach, expect, test, vi } from 'vitest'

vi.mock('../ipc/client', () => ({ api: {}, describeError: String }))

beforeEach(() => vi.resetModules())

test('one file is saved at a time, and is known by what it is of; stopping it is no failure', async () => {
	const { cancelSave, save, saving, savingOf } = await import('./wrapped')
	const second = vi.fn()
	const film = save(
		'film',
		(progress, signal) =>
			new Promise((_, reject) => {
				progress(0.4)
				signal.addEventListener('abort', () => reject(signal.reason))
			}),
	)
	await save('battle', second)
	expect(second).not.toHaveBeenCalled()
	expect(saving()).toEqual({ phase: 'busy', share: 0.4 })
	expect(savingOf('film')).toEqual(saving())
	expect(savingOf('battle')).toEqual({ phase: 'idle' })
	cancelSave()
	await film
	expect(saving()).toEqual({ phase: 'idle' })
	await save('film', async () => 'C:/film.mp4')
	expect(savingOf('film')).toEqual({ phase: 'saved', path: 'C:/film.mp4' })
})
