import { onCleanup } from 'solid-js'

/**
 * Closes something floating — a menu, a popover — on a press outside `root`
 * or on Escape, until the owner that called this is cleaned up. Call it from
 * the component, or from an effect that runs only while the thing is open.
 *
 * The Escape that closes it is claimed (`preventDefault`), so the page's own
 * Escape -- back to the game, back to the battle list -- waits for the next
 * press.
 *
 * On the document rather than stopped at the menu: Solid delegates
 * `onMouseDown` to the document too, and stopping propagation there does not
 * reach a listener on the same node.
 *
 * `pointerdown`, not `mousedown`: a roster row cancels its press so that a
 * drag does not select text, and a cancelled press fires no mouse events at
 * all -- which would leave a menu open behind the row being dragged.
 */
/**
 * Hangs a popover from its button's left edge where the usual right edge
 * would push it past the window's: a header that wraps puts its last button
 * at the left. Measured before the first paint, so it never jumps.
 */
export function keepInView(el: HTMLElement) {
	requestAnimationFrame(() => {
		if (el.getBoundingClientRect().left < 0) el.classList.add('from-left')
	})
}

export function dismiss(
	root: () => Pick<Node, 'contains'> | undefined,
	close: () => void,
) {
	const onDown = (event: MouseEvent) => {
		if (root()?.contains(event.target as Node)) return
		close()
	}
	const onKey = (event: KeyboardEvent) => {
		if (event.key !== 'Escape') return
		event.preventDefault()
		close()
	}
	document.addEventListener('pointerdown', onDown)
	document.addEventListener('keydown', onKey)
	onCleanup(() => {
		document.removeEventListener('pointerdown', onDown)
		document.removeEventListener('keydown', onKey)
	})
}
