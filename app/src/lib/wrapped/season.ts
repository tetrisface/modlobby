/** What the Wrapped tab, its card and its film work out from a season. */
import type { WrappedPick } from '../../ipc/bindings/WrappedPick'
import type { WrappedSeason } from '../../ipc/bindings/WrappedSeason'

/**
 * The year this edition is of. The tab's last day follows from it, so the next
 * edition cannot be offered with this year still here.
 */
export const EDITION = 2026

/** The last day the tab is offered. */
const LAST_DAY = `${EDITION + 1}-02-28`

export function wrappedOffered(now: Date = new Date()): boolean {
	return now <= new Date(`${LAST_DAY}T23:59:59`)
}

export const TITLE = `pve.bar ${EDITION} Wrapped`

/** When the tab's title stops celebrating the new year: 06:00 CET. */
const PARTY_ENDS = new Date(`${EDITION + 1}-01-04T06:00:00+01:00`)

export const celebrates = (now: Date = new Date()): boolean => now < PARTY_ENDS

export const FPS = 30
/** Where the film's chapters begin, in seconds. */
export const FEATURE_AT = 24
export const VICTORIES_AT = 54
export const VICTORY_SECONDS = 8
export const CARD_SECONDS = 6

export const victories = (season: WrappedSeason): WrappedPick[] =>
	season.picks.filter((pick) => pick.won)

/** The film's length in seconds. */
export const filmSeconds = (season: WrappedSeason): number =>
	VICTORIES_AT + VICTORY_SECONDS * victories(season).length + CARD_SECONDS

/** Where in the film the victory at `index` is shown. The first is its feature. */
export const victoryAt = (index: number): number =>
	index === 0 ? FEATURE_AT : VICTORIES_AT + VICTORY_SECONDS * index

export const MONTHS = 'JAN FEB MAR APR MAY JUN JUL AUG SEP OCT NOV DEC'.split(
	' ',
)

export const count = (n: number): string => n.toLocaleString('en-US')

/** `one` or `many`, by how many there are. */
export const plural = (n: number, one: string, many: string): string =>
	n === 1 ? one : many

const two = (n: number) => String(n).padStart(2, '0')

/** Seconds as `05:09`. */
export const clock = (seconds: number): string =>
	`${two(Math.floor(seconds / 60))}:${two(Math.floor(seconds) % 60)}`

/** `2026-05-09` as `09 MAY`. */
export const dayLabel = (day: string): string =>
	`${day.slice(8, 10)} ${MONTHS[Number(day.slice(5, 7)) - 1]}`
