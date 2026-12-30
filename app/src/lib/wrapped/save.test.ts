import { beforeEach, expect, test, vi } from 'vitest'
import type { FilmedShot } from '../../ipc/bindings/FilmedShot'
import type { Footage } from '../../ipc/bindings/Footage'
import type { WrappedSeason } from '../../ipc/bindings/WrappedSeason'
import type { Clip } from './clip'
import { AUDIO_BITS, SAMPLE_RATE } from './encoding'
import { saveClip, saveFilm } from './save'
import type { Order, Report } from './save.worker'
import seasons from './seasons.sample.json'

const api = vi.hoisted(() => ({
	wrappedSaveBegin: vi.fn(),
	wrappedSaveWrite: vi.fn(),
	wrappedSaveFinish: vi.fn(async () => 'C:/clip.mp4'),
	wrappedSaveCancel: vi.fn(),
}))
vi.mock('../../ipc/client', () => ({ api }))
vi.mock('./music', () => ({ RISE: 0.1, musicFile: async () => new Blob() }))

const LIMIT = 10_000
/** What each try was asked for, in bits a second. */
const asked: number[] = []

/** An encoder that makes a file of `bits / 1000` bytes, its index written last and at the top. */
class Encoder {
	onmessage: (event: { data: Report }) => void = () => {}
	#rest: Report[] = []
	postMessage(order: Order | 'written') {
		if (order !== 'written') {
			const { bits } = order.way
			asked.push(bits)
			heard.push(order.music)
			const bytes = new Uint8Array(bits / 1000 - 100)
			this.#rest = [
				{ kind: 'piece', position: 100, bytes },
				{ kind: 'piece', position: 0, bytes: new Uint8Array(100) },
				{ kind: 'done' },
			]
		}
		this.onmessage({ data: this.#rest.shift()! })
	}
	terminate() {}
}

/** The music each try was given. */
const heard: Order['music'][] = []

/** Music whose samples say how many seconds into it they are. */
class Decoder {
	async decodeAudioData() {
		const length = 60 * SAMPLE_RATE
		const copyFromChannel = (to: Float32Array) => {
			for (let i = 0; i < length; i++) to[i] = i / SAMPLE_RATE
		}
		return { length, copyFromChannel }
	}
}

beforeEach(() => {
	asked.length = 0
	heard.length = 0
	vi.clearAllMocks()
	vi.stubGlobal('Worker', Encoder)
	vi.stubGlobal('OfflineAudioContext', Decoder)
})

const cut = { battle: 'a', shot: { key: 'boss' } as FilmedShot }
const save = (bits: number, limit?: number, over?: Partial<Clip>) =>
	saveClip(
		{
			clip: {
				season: seasons[0] as unknown as WrappedSeason,
				index: 0,
				cuts: [cut],
				stills: '',
				...over,
			},
			way: { kind: 'mp4', codec: 'avc1.640028', bits, limit },
			player: 'Sample_Commander',
			battle: 'Supreme Isthmus 19 May',
		},
		() => {},
		new AbortController().signal,
	)

test('a clip that came out too large is made again, smaller, and only one under the limit is kept', async () => {
	await expect(save(LIMIT * 1000, LIMIT)).resolves.toBe('C:/clip.mp4')
	expect(asked).toEqual([LIMIT * 1000, LIMIT * 950])
	// The file of each try begins anew, and the last one is what is kept.
	expect(api.wrappedSaveBegin).toHaveBeenCalledTimes(2)
	expect(api.wrappedSaveFinish.mock.calls).toEqual([
		['Sample_Commander', 'mp4', 'Supreme Isthmus 19 May'],
	])
})

test('a clip within its limit, or without one, is made once', async () => {
	await save(LIMIT * 999, LIMIT)
	await save(LIMIT * 4000)
	expect(asked).toEqual([LIMIT * 999, LIMIT * 4000])
	expect(heard).toEqual([null, null])
})

test('a film with a battle in it is given more than drawings need', async () => {
	const supported = async () => ({ supported: true })
	vi.stubGlobal('VideoEncoder', { isConfigSupported: supported })
	vi.stubGlobal('AudioEncoder', { isConfigSupported: supported })
	for (const footage of [[null], [null, {} as Footage]])
		await saveFilm(
			{
				season: seasons[0] as unknown as WrappedSeason,
				player: 'Sample_Commander',
				material: { orders: [], footage, stills: '' },
				kind: 'mp4',
			},
			() => {},
			new AbortController().signal,
		)
	expect(asked).toEqual([8_000_000, 40_000_000])
})

test('shots and their music share the limit, and each try is given the passage they are seen with', async () => {
	const limit = 576
	await save(8 * AUDIO_BITS, limit, { cuts: [cut, cut], from: 30 })
	// Half of the eight for each shot, less one for the music.
	expect(asked).toEqual([3 * AUDIO_BITS, 547_200])
	for (const music of heard)
		for (const side of music!) {
			expect(side).toHaveLength(12 * SAMPLE_RATE)
			expect(side[0]).toBe(0)
			expect(side[SAMPLE_RATE]).toBe(31)
			expect(side.at(-1)).toBeCloseTo(42, 3)
		}
})
