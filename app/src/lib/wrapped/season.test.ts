import { afterEach, expect, test, vi } from 'vitest'
import type { WrappedSeason } from '../../ipc/bindings/WrappedSeason'
import { clipWays, videoFile } from './encoding'
import { celebrates, filmSeconds, victoryAt, wrappedOffered } from './season'
import seasons from './seasons.sample.json'

afterEach(() => vi.unstubAllGlobals())

test('the tab is offered through its last day', () => {
	expect(wrappedOffered(new Date(2027, 1, 28, 23, 0))).toBe(true)
	expect(wrappedOffered(new Date(2027, 2, 1))).toBe(false)
})

test('the title celebrates until 4 January, 06:00 in central Europe', () => {
	expect(celebrates(new Date('2027-01-04T04:59:59Z'))).toBe(true)
	expect(celebrates(new Date('2027-01-04T05:00:00Z'))).toBe(false)
})

test('the film is as long as its victories, each of which has its scene', () => {
	const lengths = (seasons as unknown as WrappedSeason[]).map(filmSeconds)
	expect(lengths).toEqual([84, 60, 68, 84])
	expect([0, 1, 2].map(victoryAt)).toEqual([24, 62, 70])
})

/** A webview whose encoders know only `codecs`, or throw at the others. */
function webview(codecs: string[], refuse: () => boolean = () => false) {
	const encoder = {
		isConfigSupported: async ({ codec }: { codec: string }) => ({
			supported: codecs.includes(codec) || refuse(),
		}),
	}
	vi.stubGlobal('VideoEncoder', encoder)
	vi.stubGlobal('AudioEncoder', encoder)
}

test('the video is of a kind the webview can encode, picture and sound', async () => {
	expect(await videoFile()).toBeNull()
	webview(['avc1.640028', 'mp4a.40.2', 'vp09.00.40.08', 'opus'])
	expect(await videoFile()).toBe('mp4')
	webview(['avc1.640028', 'vp09.00.40.08', 'opus'], () => {
		throw new TypeError('unknown codec')
	})
	expect(await videoFile()).toBe('webm')
	webview(['avc1.640028', 'opus'])
	expect(await videoFile()).toBeNull()
})

test('a clip is saved at the highest rates the webview can encode', async () => {
	const levels = ['avc1.640028', 'avc1.640029', 'avc1.640033']
	const rates = []
	for (const known of [1, 2, 3]) {
		webview(levels.slice(0, known))
		const ways = await clipWays(false)
		rates.push([ways?.high.bits, ways?.max.bits])
	}
	expect(rates).toEqual([
		[24_000_000, 24_000_000],
		[40_000_000, 40_000_000],
		[80_000_000, 120_000_000],
	])
})
