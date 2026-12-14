import { type Accessor, createEffect, on } from 'solid-js'
import { remPx } from './rem'

/**
 * Keeps a chat log on its newest line while the reader is down there, and
 * leaves them be while they read back through it.
 *
 * The log follows again from within a couple of lines of its foot, so coming
 * back down does not mean landing on the last pixel. Scrolling up lets go at
 * once, even inside that margin: in a busy room the next line would otherwise
 * pull the reader back before a wheel's glide got past it. Another
 * conversation opens on its newest line.
 *
 * Returns the log's `ref`.
 */
export function followLog(
	lines: Accessor<readonly unknown[]>,
	conversation: Accessor<unknown> = () => null,
): (log: HTMLElement) => void {
	const slack = remPx(2.5)
	let log: HTMLElement | undefined
	let following = true
	let last = 0

	createEffect(
		on([conversation, () => lines().length], ([shown], before) => {
			if (shown !== before?.[0]) following = true
			if (following) log?.scrollTo({ top: log.scrollHeight })
		}),
	)

	function read(el: HTMLElement) {
		const below = el.scrollHeight - el.clientHeight - el.scrollTop
		const up = el.scrollTop < last
		last = el.scrollTop
		// At the foot whichever way it moved: a taller window pulls the top up.
		following = below <= 1 || (!up && below <= slack())
	}

	return (el) => {
		log = el
		el.addEventListener('scroll', () => read(el), { passive: true })
	}
}
