/**
 * Draws and encodes a whole video, away from the page so that stays usable.
 * The finished pieces go to the page, which hands them to Rust.
 */
import {
	AudioSample,
	AudioSampleSource,
	CanvasSource,
	Mp4OutputFormat,
	Output,
	Quality,
	StreamTarget,
	type StreamTargetChunk,
	WebMOutputFormat,
} from 'mediabunny'
import type { WrappedSeason } from '../../ipc/bindings/WrappedSeason'
import { type Clip, clipVideo } from './clip'
import { AUDIO_BITS, FORMATS, SAMPLE_RATE, type Way, widthAt } from './encoding'
import { type Material, type Video, filmVideo, makeFilm } from './film'
import { loadFonts } from './fonts'
import { HEIGHT, WIDTH, surface } from './paint'
import { FPS } from './season'

export type FilmParts = {
	season: WrappedSeason
	player: string
	material: Material
}

/** Left and right, at `SAMPLE_RATE`. */
export type Music = [Float32Array<ArrayBuffer>, Float32Array<ArrayBuffer>]

/** The film, or a battle's clip, with what is heard of the film's music. */
export type Order = { way: Way; music: Music | null } & (
	| { film: FilmParts }
	| { clip: Clip }
)

export type Report =
	| { kind: 'progress'; share: number }
	| { kind: 'piece'; position: number; bytes: Uint8Array<ArrayBuffer> }
	| { kind: 'done' }
	| { kind: 'failed'; message: string }

const PIECE_BYTES = 4 << 20
/** Pictures of a battle fetched while the one before is drawn. */
const STILLS_AHEAD = 8

/** The worker's side of the page. TypeScript only knows the page's. */
const scope = self as unknown as {
	fonts: FontFaceSet
	onmessage: (event: MessageEvent<Order | 'written'>) => void
	postMessage: (report: Report, transfer?: Transferable[]) => void
}

// Mediabunny decodes a trial sound to measure an encoder's delay, and WebKitGTK
// 2.50 crashes at reading that sound. Without a decoder it goes on unmeasured,
// which costs nothing with Opus: that names its delay itself.
if (navigator.userAgent.includes('Linux'))
	Reflect.deleteProperty(self, 'AudioDecoder')

/** Called once the page has written the piece it was sent. */
let written = () => {}

scope.onmessage = ({ data }) => {
	if (data === 'written') written()
	else void save(data)
}

async function save(order: Order) {
	try {
		await render(order)
		scope.postMessage({ kind: 'done' })
	} catch (error) {
		const message = error instanceof Error ? error.message : String(error)
		scope.postMessage({ kind: 'failed', message })
	}
}

/** One piece at a time, so an encoder faster than the disk fills no memory. */
const pieces = () =>
	new WritableStream<StreamTargetChunk>({
		async write({ data, position }) {
			const wrote = new Promise<void>((resolve) => {
				written = resolve
			})
			const bytes = data.slice()
			scope.postMessage({ kind: 'piece', position, bytes }, [bytes.buffer])
			await wrote
		},
	})

function videoOf(order: Order): Video {
	if ('clip' in order) return clipVideo(order.clip)
	const { season, player, material } = order.film
	return filmVideo(makeFilm(season, player, material))
}

async function render(order: Order) {
	await loadFonts(scope.fonts)
	const video = videoOf(order)
	const { way, music } = order
	const width = widthAt(way.bits)
	const { canvas, ctx } = surface(width, (width * HEIGHT) / WIDTH)
	if (width < WIDTH) {
		ctx.scale(width / WIDTH, width / WIDTH)
		ctx.imageSmoothingQuality = 'high'
	}
	const { tracks } = FORMATS[way.kind]
	const picture = new CanvasSource(canvas, {
		codec: tracks.video,
		fullCodecString: way.codec,
		quality: new Quality({ bitrate: way.bits }),
	})
	const sound = new AudioSampleSource({
		codec: tracks.audio,
		quality: new Quality({ bitrate: AUDIO_BITS }),
	})
	const output = new Output({
		format: way.kind === 'mp4' ? new Mp4OutputFormat() : new WebMOutputFormat(),
		target: new StreamTarget(pieces(), {
			chunked: true,
			chunkSize: PIECE_BYTES,
		}),
	})
	output.addVideoTrack(picture, { frameRate: FPS })
	if (music) output.addAudioTrack(sound)
	await output.start()
	const all = video.seconds * FPS
	for (let n = 0; n < all; n++) {
		await video.prepare(n, STILLS_AHEAD)
		video.draw(ctx, n)
		await picture.add(n / FPS, 1 / FPS)
		if (n % FPS !== 0) continue
		if (music) {
			const samples = second(music, n / FPS, video.seconds)
			await sound.add(samples)
			samples.close()
		}
		scope.postMessage({ kind: 'progress', share: n / all })
	}
	await output.finalize()
}

/** Second `at` of the music, which fades out over the film's last. */
function second(music: Music, at: number, seconds: number) {
	const samples = new Float32Array(2 * SAMPLE_RATE)
	music.forEach((channel, side) => {
		const part = channel.subarray(at * SAMPLE_RATE, (at + 1) * SAMPLE_RATE)
		samples.set(part, side * SAMPLE_RATE)
		if (at < seconds - 1) return
		for (let i = 0; i < SAMPLE_RATE; i++)
			samples[side * SAMPLE_RATE + i]! *= 1 - i / SAMPLE_RATE
	})
	return new AudioSample({
		data: samples,
		format: 'f32-planar',
		numberOfChannels: 2,
		sampleRate: SAMPLE_RATE,
		timestamp: at,
	})
}
