import { createSignal, onCleanup } from 'solid-js'

/**
 * Open while the pointer is on an element and for `lingerMs` after it leaves,
 * so a pointer that slips off and comes back finds it still open. Call it in
 * a component: the timer stops with it.
 */
export function createHover(lingerMs: number) {
	const [open, setOpen] = createSignal(false)
	let closing: ReturnType<typeof setTimeout> | undefined
	onCleanup(() => clearTimeout(closing))
	return {
		open,
		enter() {
			clearTimeout(closing)
			setOpen(true)
		},
		leave() {
			clearTimeout(closing)
			closing = setTimeout(() => setOpen(false), lingerMs)
		},
		/** At once, as when a choice in it is made. */
		close() {
			clearTimeout(closing)
			setOpen(false)
		},
	}
}
