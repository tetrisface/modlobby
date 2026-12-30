/** Which video file this device can write, if any. */
import type { WrappedFile } from '../../ipc/bindings/WrappedFile'
import { HEIGHT, WIDTH } from './paint'
import { FPS } from './season'

export const VIDEO_BITS = 8_000_000
export const AUDIO_BITS = 192_000
export const SAMPLE_RATE = 48_000

export type VideoFile = Exclude<WrappedFile, 'png'>

type Format = {
	/** The names the encoders know the codecs by. */
	video: string
	audio: string
	/** And the library that writes the file. */
	tracks: { video: 'avc' | 'vp9'; audio: 'aac' | 'opus' }
}

/** What plays in the most places first. */
export const FORMATS: Record<VideoFile, Format> = {
	mp4: {
		video: 'avc1.640028',
		audio: 'mp4a.40.2',
		tracks: { video: 'avc', audio: 'aac' },
	},
	webm: {
		video: 'vp09.00.40.08',
		audio: 'opus',
		tracks: { video: 'vp9', audio: 'opus' },
	},
}

/** How the pictures of a video are encoded. */
export type Way = {
	kind: VideoFile
	codec: string
	/** For each second. */
	bits: number
	/** How many bytes the finished file must stay under. */
	limit?: number
}

const LIMIT = 10_000_000
/** Six seconds of this come close to the limit, and seldom over it. */
const COMPRESSED = { bits: 12_600_000, limit: LIMIT }

/**
 * How wide the picture is encoded at a rate: with few bits a full one breaks
 * into blocks where a battle is at its busiest.
 */
export const widthAt = (bits: number) => (bits < 5_000_000 ? 1600 : WIDTH)

export type Quality = 'max' | 'high' | 'compressed'
/** A film with a battle's pictures in it. The way that is wanted most is first. */
const PICTURED: readonly Way[] = [
	// Level 4.1: 4.0 ends at 25 Mbit/s.
	{ kind: 'mp4', codec: 'avc1.640029', bits: 40_000_000 },
	{ kind: 'mp4', codec: FORMATS.mp4.video, bits: 24_000_000 },
	{ kind: 'webm', codec: 'vp09.00.50.08', bits: 40_000_000 },
	{ kind: 'webm', codec: FORMATS.webm.video, bits: 18_000_000 },
]
/**
 * A battle's sparks and ground take this much to look as they do on the page.
 * Level 5.1: 4.1 ends at 62 Mbit/s.
 */
const HIGH: Way = { kind: 'mp4', codec: 'avc1.640033', bits: 80_000_000 }
/** The same for a clip, by its quality. */
const WAYS: Record<Quality, readonly Way[]> = {
	max: [{ ...HIGH, bits: 120_000_000 }, ...PICTURED],
	high: [HIGH, ...PICTURED],
	compressed: [
		{ kind: 'mp4', codec: FORMATS.mp4.video, ...COMPRESSED },
		{ kind: 'webm', codec: FORMATS.webm.video, ...COMPRESSED },
	],
}
export type Ways = Record<Quality, Way>

/**
 * How this webview can encode a battle's clip, with music where it has that,
 * or `null` when it cannot.
 */
export async function clipWays(music: boolean): Promise<Ways | null> {
	if (typeof VideoEncoder === 'undefined') return null
	const max = await first(WAYS.max, music)
	const high = await first(WAYS.high, music)
	const compressed = await first(WAYS.compressed, music)
	return max && high && compressed ? { max, high, compressed } : null
}

/** How the film is encoded where `kind` can be, by whether a battle is in it. */
export async function filmWay(kind: VideoFile, pictured: boolean) {
	const drawn: Way = { kind, codec: FORMATS[kind].video, bits: VIDEO_BITS }
	return (pictured && (await first(PICTURED, true))) || drawn
}

async function first(ways: readonly Way[], music: boolean) {
	for (const way of ways)
		if ((await films(way)) && (!music || (await sounds(way.kind)))) return way
	return null
}

/** The kind of video this webview can encode, or `null` when it has none. */
export async function videoFile(): Promise<VideoFile | null> {
	if (typeof VideoEncoder === 'undefined') return null
	for (const kind of ['mp4', 'webm'] as const) {
		const { video: codec } = FORMATS[kind]
		if ((await films({ codec, bits: VIDEO_BITS })) && (await sounds(kind)))
			return kind
	}
	return null
}

/** Whether music can go into a file of `kind`. */
const sounds = (kind: VideoFile) =>
	says(() =>
		AudioEncoder.isConfigSupported({
			codec: FORMATS[kind].audio,
			sampleRate: SAMPLE_RATE,
			numberOfChannels: 2,
			bitrate: AUDIO_BITS,
		}),
	)

const films = ({ codec, bits }: Pick<Way, 'codec' | 'bits'>) =>
	says(() =>
		VideoEncoder.isConfigSupported({
			codec,
			width: WIDTH,
			height: HEIGHT,
			framerate: FPS,
			bitrate: bits,
		}),
	)

async function says(ask: () => Promise<{ supported?: boolean }>) {
	try {
		return (await ask()).supported ?? false
	} catch {
		// Some webviews throw at a codec's name rather than answer no.
		return false
	}
}
