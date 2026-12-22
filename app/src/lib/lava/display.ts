/**
 * What a lava room shows for each person: lavabalance's LOS, after the
 * regular rating, as lavabalance's own site and bot show it.
 *
 * LOS includes the new-player handicap, so somebody in their first lava games
 * reads low on purpose: that is what the balancer counts them as. Somebody
 * never in a rated lava game reads `(–)` and is balanced as a newcomer; a
 * player who hides their rating on lavabalance reads nothing at all.
 */

import type { LavaMember } from '../../ipc/bindings/LavaMember'
import { UNRATED_LOS } from './vendor/balancer'
import { shownLosOf } from './vendor/losGames'
import { SIGMA } from './vendor/openskill'

/** The LOS lavabalance shows for this person, or `null` where it shows none. */
export function losOf(member: LavaMember | undefined): number | null {
	const rating = member?.rating
	if (member?.standing !== 'rated' || !rating) return null
	return shownLosOf(rating.mu, rating.sigma, rating.games)
}

/** `31`, `–` for a newcomer, `null` where nothing is shown. */
export function losFigure(member: LavaMember | undefined): string | null {
	if (member?.standing === 'new') return '–'
	const los = losOf(member)
	return los === null ? null : String(Math.round(los))
}

/** `(31)`, `(–)` for a newcomer, `null` where nothing is shown. */
export function losText(member: LavaMember | undefined): string | null {
	const figure = losFigure(member)
	return figure === null ? null : `(${figure})`
}

/**
 * LOS as the roster's order reads a skill, so a lava room lists its people
 * by what it is balanced on: the figure shown; for a newcomer lavabalance's
 * starting rating, too uncertain to state and so after every figure, as `??`
 * is; `null`, after everybody, for somebody with nothing to show.
 */
export function losStrength(
	member: LavaMember | undefined,
): { value: number; sigma: number | null } | null {
	if (member?.standing === 'new') return { value: UNRATED_LOS, sigma: SIGMA }
	const los = losOf(member)
	return los === null ? null : { value: los, sigma: null }
}

/** `14:05` in the reader's own clock, for a check time. */
function clock(checkedAt: string): string {
	const at = new Date(checkedAt)
	if (Number.isNaN(at.getTime())) return checkedAt
	return at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
}

export function losTitle(
	member: LavaMember | undefined,
	checkedAt: string,
): string {
	const asOf = `ratings from lavabalance, as of ${clock(checkedAt)}`
	if (member?.standing === 'new') {
		return `No rated lava games yet: balanced as a newcomer (LOS ${UNRATED_LOS.toFixed(1)}) · ${asOf}`
	}
	const los = losOf(member)
	if (los === null || !member?.rating) return ''
	const games = member.rating.games
	return `Lava skill (LOS) ${los.toFixed(1)} · ${games} lava game${games === 1 ? '' : 's'} · ${asOf}`
}

/**
 * A team's mean LOS, newcomers counted as lavabalance counts them, or `null`
 * when somebody's rating is hidden or nobody is rated.
 */
export function teamLos(members: Array<LavaMember | undefined>): number | null {
	const known = members.filter((m): m is LavaMember => m !== undefined)
	if (known.length === 0 || known.some((m) => m.standing === 'private'))
		return null
	if (!known.some((m) => m.standing === 'rated')) return null
	const total = known.reduce((sum, m) => sum + (losOf(m) ?? UNRATED_LOS), 0)
	return total / known.length
}

/** What a row shows after the regular rating, under the card's volcano, and its tooltip. */
export type LavaMark = { text: string; title: string }

/**
 * A row's mark: `undefined` outside a lava room, where the row keeps its
 * usual shape; `null` in one, for somebody with nothing to show.
 */
export function markOf(
	member: LavaMember | undefined,
	checkedAt: string,
): LavaMark | null {
	const text = losFigure(member)
	return text === null ? null : { text, title: losTitle(member, checkedAt) }
}
