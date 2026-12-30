/** Keeps a film's time where its music cannot: the parts of an `<audio>` that do. */
export function stopwatch() {
	let held = 0
	let since: number | null = null
	const seconds = () =>
		since === null ? held : held + (performance.now() - since) / 1000
	const set = (to: number, running: boolean) => {
		held = to
		since = running ? performance.now() : null
	}
	return {
		volume: 1,
		get paused() {
			return since === null
		},
		get currentTime() {
			return seconds()
		},
		set currentTime(to: number) {
			set(to, since !== null)
		},
		play: () => set(seconds(), true),
		pause: () => set(seconds(), false),
	}
}
