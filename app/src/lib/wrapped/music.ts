import file from './assets/hold-the-line.webm?url'

/** How long music that begins in the middle takes to come up, in seconds. */
export const RISE = 0.1

/**
 * The film's music, whole. An `<audio>` cannot seek in the file itself: the
 * app's own files are served without ranges.
 *
 * WebKitGTK plays with the system's GStreamer plugins, and freezes at an
 * `<audio>` where the package with the sound output is missing. WebM's decoder
 * is in that same package, so its answer about WebM covers both. Ogg's is not.
 */
export async function musicFile(): Promise<Blob> {
	if (!new Audio().canPlayType('audio/webm; codecs=opus'))
		throw new Error("This device can't play the film's music.")
	const answer = await fetch(file)
	if (!answer.ok) throw new Error('The music did not load.')
	return answer.blob()
}
