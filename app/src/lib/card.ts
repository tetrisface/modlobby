/**
 * Where the lobby card sits while the window is over a game.
 *
 * The window covers the game's whole monitor and the card is drawn inside it,
 * so the card's edges are the ones a person reaches for. Kept as its distance
 * from each edge of the window rather than as a size, so a card shown on
 * another monitor keeps its margins.
 *
 * Pure, as `resize.ts` is: which way an edge goes for which pointer delta is
 * the kind of sign error a test catches and a quick try does not.
 */

import type { WidthStore } from './resize'

export type Insets = {
	top: number
	right: number
	bottom: number
	left: number
}
export type Size = { width: number; height: number }

/** The padding as it ships, and how near the window's edge the card is moved. */
export const PADDING = 80

/** `x` left on either side of the card, and `y` above and below it. */
export const padded = (x: number, y: number): Insets => ({
	top: y,
	right: x,
	bottom: y,
	left: x,
})

/** The window's own minimum (`tauri.conf.json`), which the page is laid out for. */
export const SMALLEST: Size = { width: 900, height: 600 }

/** A side or a corner, by compass point: a corner moves both sides it joins. */
export type Grip = 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w' | 'nw'
export const GRIPS: readonly Grip[] = [
	'n',
	'ne',
	'e',
	'se',
	's',
	'sw',
	'w',
	'nw',
]

/** `value` within `low` and `high`, or at `low` where there is no room for it. */
function within(value: number, low: number, high: number): number {
	return Math.max(low, Math.min(value, high))
}

/**
 * The insets after `grip` was dragged by `(dx, dy)` from `start`. An edge
 * stops at the window's edge, and where the card would get smaller than
 * `smallest`, rather than pushing the opposite edge along.
 */
export function dragInsets(
	start: Insets,
	grip: Grip,
	dx: number,
	dy: number,
	view: Size,
	smallest: Size = SMALLEST,
): Insets {
	// What the two margins on an axis may take between them.
	const spareX = view.width - smallest.width
	const spareY = view.height - smallest.height
	return {
		top: grip.includes('n')
			? within(Math.round(start.top + dy), 0, spareY - start.bottom)
			: start.top,
		bottom: grip.includes('s')
			? within(Math.round(start.bottom - dy), 0, spareY - start.top)
			: start.bottom,
		left: grip.includes('w')
			? within(Math.round(start.left + dx), 0, spareX - start.right)
			: start.left,
		right: grip.includes('e')
			? within(Math.round(start.right - dx), 0, spareX - start.left)
			: start.right,
	}
}

/**
 * The insets after the title bar was pulled by `(dx, dy)` from `start`. The
 * card moves as it is until an edge meets the shipped padding; pulled on, that
 * edge stays and the card gets smaller, down to `smallest`.
 */
export function moveInsets(
	start: Insets,
	dx: number,
	dy: number,
	view: Size,
	smallest: Size = SMALLEST,
): Insets {
	const spareX = view.width - smallest.width
	const spareY = view.height - smallest.height
	const [left, right] = push(start.left, start.right, Math.round(dx), spareX)
	const [top, bottom] = push(start.top, start.bottom, Math.round(dy), spareY)
	return { top, right, bottom, left }
}

/** Two margins within `spare`, the card between them pushed towards `far`. */
function push(
	near: number,
	far: number,
	by: number,
	spare: number,
): [number, number] {
	if (by < 0) {
		const [ahead, behind] = push(far, near, -by, spare)
		return [behind, ahead]
	}
	// An edge already past the padding stays where it is.
	const ahead = Math.max(far - by, Math.min(far, PADDING))
	return [within(near + by, near, spare - ahead), ahead]
}

/**
 * Saved insets as they fit `view`: as saved where they leave the card its
 * smallest size, and otherwise shrunk in proportion on both sides, so a card
 * saved on a larger monitor keeps its place relative to the edges.
 */
export function fitInsets(
	saved: Insets,
	view: Size,
	smallest: Size = SMALLEST,
): Insets {
	const [left, right] = share(
		saved.left,
		saved.right,
		view.width - smallest.width,
	)
	const [top, bottom] = share(
		saved.top,
		saved.bottom,
		view.height - smallest.height,
	)
	return { top, right, bottom, left }
}

/** Two margins within `spare`, scaled down together where they take more. */
function share(a: number, b: number, spare: number): [number, number] {
	if (a + b <= spare) return [a, b]
	if (spare <= 0) return [0, 0]
	// Multiplied before dividing: a ratio first can land a pixel short.
	return [Math.floor((a * spare) / (a + b)), Math.floor((b * spare) / (a + b))]
}

/**
 * The insets saved last time, as `[top, right, bottom, left]`, or `null` when
 * there are none worth trusting.
 */
export function readInsets(
	storage: WidthStore | null,
	key: string,
): Insets | null {
	if (!storage) return null
	try {
		const raw: unknown = JSON.parse(storage.getItem(key) ?? 'null')
		if (!Array.isArray(raw) || raw.length !== 4) return null
		const margin = (n: unknown) =>
			typeof n === 'number' && Number.isFinite(n) && n >= 0
		if (!raw.every(margin)) return null
		const [top, right, bottom, left] = raw as [number, number, number, number]
		return { top, right, bottom, left }
	} catch {
		return null
	}
}

/** `null` forgets them, and the card is drawn at its padding. */
export function writeInsets(
	storage: WidthStore | null,
	key: string,
	insets: Insets | null,
): void {
	if (!storage) return
	const value = insets && [insets.top, insets.right, insets.bottom, insets.left]
	try {
		storage.setItem(key, JSON.stringify(value))
	} catch {
		// Forgotten, not broken: the card is drawn at its padding.
	}
}
