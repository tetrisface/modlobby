/**
 * The arithmetic behind a pane you drag wider or narrower.
 *
 * Kept apart from the pointer events so the clamping and the persistence can
 * be tested without a window: the handle sits on the pane's *left* edge, so
 * moving the pointer left makes the pane wider, which is the kind of sign
 * error a test catches and a quick try in the app does not.
 */

export type Bounds = { min: number; max: number }

/** The subset of `Storage` used here, so a test can pass a plain object. */
export type WidthStore = Pick<Storage, 'getItem' | 'setItem'>

export function clamp(width: number, bounds: Bounds): number {
	return Math.min(Math.max(width, bounds.min), bounds.max)
}

/** The width after the pointer moved from `startX` to `x`, kept in bounds. */
export function dragWidth(
	startWidth: number,
	startX: number,
	x: number,
	bounds: Bounds,
): number {
	return clamp(Math.round(startWidth - (x - startX)), bounds)
}

/**
 * The height after the pointer moved from `startY` to `y`, for a grip on
 * the pane's *bottom* edge: moving down makes the pane taller.
 */
export function dragHeight(
	startHeight: number,
	startY: number,
	y: number,
	bounds: Bounds,
): number {
	return clamp(Math.round(startHeight + (y - startY)), bounds)
}

/**
 * Bounds for a pane that shares `total` with a neighbour which must keep at
 * least `keep` of it: the roster over the chat. Never below `min`, so a
 * pane too small to hold the neighbour's share still has a size.
 */
export function splitBounds(total: number, keep: number, min: number): Bounds {
	return { min, max: Math.max(min, Math.round(total - keep)) }
}

/** `localStorage`, when the webview lets us at it. */
export function localStore(): Storage | null {
	try {
		return window.localStorage
	} catch {
		return null
	}
}

/**
 * The width saved last time, or `null` when there is none worth trusting.
 *
 * `null` rather than a default because the caller may have something better
 * than a constant to fall back on -- a measurement of what would fit.
 */
export function readWidth(
	storage: WidthStore | null,
	key: string,
): number | null {
	if (!storage) return null
	let raw: string | null
	try {
		raw = storage.getItem(key)
	} catch {
		return null
	}
	if (raw === null) return null
	const width = Number(raw)
	return Number.isFinite(width) && width > 0 ? width : null
}

export function writeWidth(
	storage: WidthStore | null,
	key: string,
	width: number,
): void {
	if (!storage) return
	try {
		storage.setItem(key, String(Math.round(width)))
	} catch {
		// Storage that refuses a write (private mode, a full quota) costs the
		// reader nothing but remembering the width next time.
	}
}

/**
 * A yes-or-no remembered the same way: a form a pane was left in. `otherwise`
 * where nothing is remembered.
 */
export function readFlag(
	storage: WidthStore | null,
	key: string,
	otherwise = false,
): boolean {
	if (!storage) return otherwise
	try {
		const raw = storage.getItem(key)
		return raw === null ? otherwise : raw === '1'
	} catch {
		return otherwise
	}
}

export function writeFlag(
	storage: WidthStore | null,
	key: string,
	on: boolean,
): void {
	if (!storage) return
	try {
		storage.setItem(key, on ? '1' : '0')
	} catch {
		// As above: forgotten, not broken.
	}
}
