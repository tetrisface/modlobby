/** Saving the film, its last picture and the battles' clips to the player's Downloads. */
import type { WrappedFile } from '../../ipc/bindings/WrappedFile'
import { api } from '../../ipc/client'
import type { Clip } from './clip'
import {
	AUDIO_BITS,
	FORMATS,
	SAMPLE_RATE,
	VIDEO_BITS,
	type VideoFile,
	type Way,
} from './encoding'
import { type Film, draw, frames } from './film'
import { pageFonts } from './fonts'
import { RISE, musicFile } from './music'
import { HEIGHT, WIDTH } from './paint'
import type { FilmParts, Music, Order, Report } from './save.worker'
import { SHOT_SECONDS } from './stills'

async function music(): Promise<Music> {
	const file = await (await musicFile()).arrayBuffer()
	const decoder = new OfflineAudioContext(2, 1, SAMPLE_RATE)
	const sound = await decoder.decodeAudioData(file)
	const side = (channel: number) => {
		const samples = new Float32Array(sound.length)
		sound.copyFromChannel(samples, channel)
		return samples
	}
	return [side(0), side(1)]
}

/** What is heard of it with `clip`, coming up as when that plays, or null. */
async function musicOf({ from, cuts }: Clip): Promise<Music | null> {
	if (from === undefined) return null
	const until = from + cuts.length * SHOT_SECONDS
	const passage = (side: Music[number]) => {
		const samples = side.slice(from * SAMPLE_RATE, until * SAMPLE_RATE)
		const risen = RISE * SAMPLE_RATE
		for (let i = 0; i < risen; i++) samples[i]! *= i / risen
		return samples
	}
	const [left, right] = await music()
	return [passage(left), passage(right)]
}

/**
 * Writes one file through `write` and answers where it is, or leaves nothing.
 * `battle` is in its name, where it is of one.
 */
async function saved(
	player: string,
	kind: WrappedFile,
	write: () => Promise<void>,
	battle?: string,
): Promise<string> {
	try {
		await api.wrappedSaveBegin()
		await write()
		return await api.wrappedSaveFinish(player, kind, battle)
	} catch (error) {
		await api.wrappedSaveCancel()
		throw error
	}
}

export type FilmOrder = FilmParts & { kind: VideoFile }
export type ClipOrder = {
	clip: Clip
	way: Way
	player: string
	/** What the file is called by. */
	battle: string
}

/**
 * Draws, encodes and saves the film, and answers where it is. `progress` hears
 * how much is done, from 0 to 1. Aborting `signal` drops what was written.
 */
export async function saveFilm(
	{ kind, ...film }: FilmOrder,
	progress: (share: number) => void,
	signal: AbortSignal,
): Promise<string> {
	progress(0)
	const way = { kind, codec: FORMATS[kind].video, bits: VIDEO_BITS }
	const order = { film, way, music: await music() }
	return saved(film.player, kind, async () => {
		await encoded(order, progress, signal)
	})
}

/** The same for a battle's clip, encoded anew until it keeps its way's limit. */
export async function saveClip(
	{ clip, way, player, battle }: ClipOrder,
	progress: (share: number) => void,
	signal: AbortSignal,
): Promise<string> {
	const { limit = Number.POSITIVE_INFINITY } = way
	const heard = clip.from === undefined ? 0 : AUDIO_BITS
	// All of its shots share the limit, and its music does.
	const first = way.limit ? way.bits / clip.cuts.length - heard : way.bits
	async function within(bits: number) {
		progress(0)
		const music = await musicOf(clip)
		const order = { clip, way: { ...way, bits }, music }
		const size = await encoded(order, progress, signal)
		if (size < limit) return
		await api.wrappedSaveBegin()
		await within(Math.floor((0.95 * bits * limit) / size))
	}
	return saved(player, way.kind, () => within(first), battle)
}

/** Has a worker carry out `order`, and answers how many bytes that made. */
async function encoded(
	order: Order,
	progress: (share: number) => void,
	signal: AbortSignal,
): Promise<number> {
	const worker = new Worker(new URL('./save.worker.ts', import.meta.url), {
		type: 'module',
	})
	try {
		return await finished(worker, order, progress, signal)
	} finally {
		worker.terminate()
	}
}

/** Writes the pieces `worker` sends. */
function finished(
	worker: Worker,
	order: Order,
	progress: (share: number) => void,
	signal: AbortSignal,
): Promise<number> {
	let size = 0
	return new Promise((resolve, reject) => {
		signal.throwIfAborted()
		signal.addEventListener('abort', () => reject(signal.reason))
		worker.onerror = (event) => reject(new Error(event.message))
		worker.onmessage = async ({ data }: MessageEvent<Report>) => {
			if (data.kind === 'progress') progress(data.share)
			else if (data.kind === 'done') resolve(size)
			else if (data.kind === 'failed') reject(new Error(data.message))
			else
				try {
					size = Math.max(size, data.position + data.bytes.length)
					await api.wrappedSaveWrite(data.position, data.bytes)
					worker.postMessage('written')
				} catch (error) {
					reject(error)
				}
		}
		worker.postMessage(order, order.music?.map((side) => side.buffer) ?? [])
	})
}

/** The film's last frame as a picture, saved; answers where it is. */
export async function saveCard(film: Film): Promise<string> {
	await pageFonts()
	const canvas = new OffscreenCanvas(WIDTH, HEIGHT)
	const ctx = canvas.getContext('2d')
	if (!ctx) throw new Error('This device cannot draw the picture.')
	draw(ctx, frames(film) - 1, film)
	const picture = await canvas.convertToBlob({ type: 'image/png' })
	const bytes = new Uint8Array(await picture.arrayBuffer())
	return saved(film.player, 'png', () => api.wrappedSaveWrite(0, bytes))
}
