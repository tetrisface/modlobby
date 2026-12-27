import {
	For,
	createEffect,
	createMemo,
	createSignal,
	onCleanup,
} from 'solid-js'
import {
	GRIPS,
	type Grip,
	type Insets,
	PADDING,
	dragInsets,
	fitInsets,
	moveInsets,
	padded,
	readInsets,
	writeInsets,
} from '../lib/card'
import { localStore } from '../lib/resize'
import { settings } from '../store/settings'

/** Where edges dragged by hand are remembered. */
const KEY = 'modlobby.overlayCard'

/**
 * The card's edges where they are not at the saved padding: dragged by hand,
 * or at a padding Settings has yet to save.
 */
const [edges, setEdges] = createSignal<Insets | null>(null)

const keep = (insets: Insets | null) => writeInsets(localStore(), KEY, insets)

/** Draws the card at a padding just chosen, in place of any dragged edges. */
export function padCard(x: number, y: number) {
	setEdges(padded(x, y))
	keep(null)
}

const viewport = () => ({
	width: window.innerWidth,
	height: window.innerHeight,
})

/**
 * The lobby card's edges over a game, to drag as a window's are.
 *
 * The window covers the game's monitor and keeps still, its own edges off:
 * what a person sees as the window is the card, so the card's are the ones
 * that move. They are published as `--card-*` on the page, which the card
 * and these grips both draw from, and are kept for the next game. The title
 * bar's empty space moves the card as it does a window, where dragging the
 * real one would take the scrim along.
 *
 * Inside `.shell` in the markup, fixed to the viewport so the card's clipping
 * does not cut them off: a press on one is a press in the lobby, never a
 * click on the game behind it (`clickLeavesOverlay`). A double click on one,
 * or on the title bar, puts the card back at the padding in Settings.
 */
export function CardGrips() {
	setEdges(readInsets(localStore(), KEY))
	const [view, setView] = createSignal(viewport())
	const padding = () => {
		const overlay = settings()?.overlay
		return padded(overlay?.paddingX ?? PADDING, overlay?.paddingY ?? PADDING)
	}
	const shown = createMemo(() => fitInsets(edges() ?? padding(), view()))

	const measure = () => setView(viewport())
	window.addEventListener('resize', measure)

	const page = document.documentElement.style
	createEffect(() => {
		for (const [side, inset] of Object.entries(shown()))
			page.setProperty(`--card-${side}`, `${inset}px`)
	})

	/** Ends a drag in progress; nothing while there is none. */
	let stop = () => {}
	onCleanup(() => {
		stop()
		window.removeEventListener('resize', measure)
		for (const side of Object.keys(shown()))
			page.removeProperty(`--card-${side}`)
	})

	/** Drags by `grip`, or by the title bar where there is none. */
	function begin(event: MouseEvent, grip?: Grip) {
		if (event.button !== 0) return
		event.preventDefault()
		const before = edges()
		const start = shown()
		const [x0, y0] = [event.clientX, event.clientY]
		const move = (at: PointerEvent) => {
			const [dx, dy] = [at.clientX - x0, at.clientY - y0]
			setEdges(
				grip
					? dragInsets(start, grip, dx, dy, view())
					: moveInsets(start, dx, dy, view()),
			)
		}
		const end = () => {
			window.removeEventListener('pointermove', move)
			window.removeEventListener('pointerup', end)
			window.removeEventListener('pointercancel', end)
			document.body.classList.remove('resizing-card')
			document.body.style.removeProperty('cursor')
			if (edges() !== before) keep(edges())
			stop = () => {}
		}
		stop = end
		// The handle's cursor everywhere the pointer goes until the release.
		document.body.style.cursor = getComputedStyle(
			event.target as Element,
		).cursor
		document.body.classList.add('resizing-card')
		window.addEventListener('pointermove', move)
		window.addEventListener('pointerup', end)
		window.addEventListener('pointercancel', end)
	}

	function reset() {
		setEdges(null)
		keep(null)
	}

	/** A press on the nav's own empty space, not on anything in it. */
	const titleBar = (event: MouseEvent) => {
		if (event.button !== 0 || !(event.target instanceof Element)) return
		if (!event.target.matches('.nav, .nav-tabs')) return
		if (event.detail === 2) reset()
		else begin(event)
	}
	window.addEventListener('mousedown', titleBar)
	onCleanup(() => window.removeEventListener('mousedown', titleBar))

	return (
		<For each={GRIPS}>
			{(grip) => (
				<div
					class={`card-grip ${grip}`}
					aria-hidden='true'
					onPointerDown={(event) => begin(event, grip)}
					onDblClick={reset}
				/>
			)}
		</For>
	)
}
