import type { FamilyProgress } from '../ipc/bindings/FamilyProgress'

/**
 * How far an AI with no win chance is from one, in the lobby's words: the
 * service counts each AI's games every release, and both the score panel and
 * the hardest clears say where that AI stands rather than only "no model".
 *
 * Reaching a count earns a test, not a number: at `needed` games the service
 * tries a win chance on the AI's newest games and serves it only if it beats a
 * plain guess, so the help says so.
 */

const COUNT = new Intl.NumberFormat('en')
const MONTH = new Intl.DateTimeFormat('en', {
	month: 'long',
	year: 'numeric',
	timeZone: 'UTC',
})
const YEAR_MS = 365 * 24 * 60 * 60 * 1000

function day(text: string | null): number {
	return text && /^\d{4}-\d{2}-\d{2}$/.test(text)
		? Date.parse(`${text}T00:00:00Z`)
		: Number.NaN
}

/** The share of the way there, in whole percent; never 100 before arrival. */
export function progressShare(progress: FamilyProgress): number | null {
	if (progress.games == null || !progress.needed) return null
	return Math.min(99, Math.floor((100 * progress.games) / progress.needed))
}

/**
 * When the count arrives at the recent pace, as a month; '' when that is not
 * clear. The service sends a day only when its pace makes the month clear, and
 * a day past a year (from a service before that rule) is no forecast either:
 * no date reads better than a guessed one.
 */
export function arrivalText(progress: FamilyProgress): string {
	const at = day(progress.expectedDay)
	if (Number.isNaN(at)) return ''
	const from = day(progress.asOf)
	if (!Number.isNaN(from) && at - from > YEAR_MS) return ''
	return `about ${MONTH.format(at)} at the current pace`
}

/** `760 of the 1,498 games it needs (50%), about January 2027 at the current pace`, or ''. */
export function progressClause(progress: FamilyProgress): string {
	const share = progressShare(progress)
	if (progress.games == null || !progress.needed || share == null) return ''
	const arrival = arrivalText(progress)
	const count = `${COUNT.format(progress.games)} of the ${COUNT.format(progress.needed)} games it needs (${share}%)`
	return arrival ? `${count}, ${arrival}` : count
}

/** One sentence on where the AI stands; '' for one that has a win chance. */
export function progressText(progress: FamilyProgress): string {
	const clause = progressClause(progress)
	const counted = clause ? `: ${clause}` : ''
	switch (progress.stage) {
		case 'tracking':
			return `${progress.family} is not tracked as an AI of its own yet${counted}.`
		case 'collecting':
			return `No win chance for ${progress.family} yet${counted}.`
		case 'not_passed':
			return `${progress.family} has the games, but its win chance did not pass the service’s accuracy test this release.`
		default:
			return ''
	}
}

/** What the stage means, for a tooltip. */
export function progressHelp(progress: FamilyProgress): string {
	const needed =
		progress.needed == null ? '' : `${COUNT.format(progress.needed)} `
	switch (progress.stage) {
		case 'tracking':
			return `Once ${progress.family} has ${needed}games against it alone, the service tracks it as an AI of its own: figures for its exact settings and everyone’s records against it. A win chance needs more games after that.`
		case 'collecting':
			return `At ${needed}games the service tests a win chance for ${progress.family} on its newest games, and serves it only if it beats a plain guess: reaching the count earns a test, not a number. A date is given only when the last four weeks’ pace makes it clear, and assumes that pace holds.`
		case 'not_passed':
			return `The service tests ${progress.family}’s win chance again with every release, as more games come in.`
		default:
			return ''
	}
}
