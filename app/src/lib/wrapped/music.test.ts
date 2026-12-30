import { afterEach, expect, test, vi } from 'vitest'
import { musicFile } from './music'

afterEach(() => {
	vi.restoreAllMocks()
	vi.unstubAllGlobals()
})

test('music the webview has no decoder for is not loaded', async () => {
	const fetched = vi.fn(async () => new Response('music'))
	vi.stubGlobal('fetch', fetched)
	const answer = vi.spyOn(HTMLMediaElement.prototype, 'canPlayType')

	answer.mockReturnValue('')
	await expect(musicFile()).rejects.toThrow()
	expect(fetched).not.toHaveBeenCalled()

	answer.mockReturnValue('probably')
	expect((await musicFile()).size).toBe(5)
})
