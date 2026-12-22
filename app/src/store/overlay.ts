import { createSignal } from 'solid-js'
import { IS_WINDOWS } from '../lib/platform'
import { localStore } from '../lib/resize'
import { settings } from './settings'

/**
 * Whether the window is sitting over a running game.
 *
 * Written by the shell, which owns the listener and seeds it by asking -- a
 * webview that reloads mid-overlay was not there for the event. Read wherever
 * something should change with the overlay: the page's modal dress, and a
 * button's doubt, which ought to reset when the game comes back.
 */
export const [over, setOver] = createSignal(false)

/**
 * A switch to the lobby this slow is the screen going black, not the page:
 * the page paints within 30–75 ms, and after 0.6–1.4 s on a display that goes
 * black for a game covering it exactly.
 */
const SLOW_SWITCH_MS = 500

/** Slow switches before the edge line is offered: one could be anything. */
const SLOW_SWITCHES = 2

/** When "Not now" was pressed on the offer, in ms since the epoch. */
const DECLINED_AT = 'modlobby.edgeLineDeclinedAt'

/** How long a "Not now" holds: two months. */
const DECLINED_FOR = 61 * 24 * 60 * 60 * 1000

let slowSwitches = 0

/**
 * Counts a switch to the lobby that took `ms`, and answers whether to offer
 * the edge line now: once a run, at the second slow switch, where the setting
 * is shown and off, and no "Not now" in the last two months.
 */
export function offersEdgeLine(ms: number, now = Date.now()): boolean {
	if (ms < SLOW_SWITCH_MS) return false
	slowSwitches += 1
	const overlay = settings()?.overlay
	return (
		IS_WINDOWS &&
		slowSwitches === SLOW_SWITCHES &&
		overlay?.enabled === true &&
		!overlay.edgeLine &&
		!declinedLately(now)
	)
}

/** "Not now" on the offer, kept across runs. */
export function declineEdgeLine(now = Date.now()): void {
	try {
		localStore()?.setItem(DECLINED_AT, String(now))
	} catch {
		// Forgotten, not broken: the offer only comes back sooner.
	}
}

/** Whether "Not now" was pressed within two months of `now`. */
function declinedLately(now: number): boolean {
	try {
		const at = Number(localStore()?.getItem(DECLINED_AT) ?? Number.NaN)
		return now - at < DECLINED_FOR
	} catch {
		return false
	}
}
