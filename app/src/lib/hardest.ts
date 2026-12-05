import type { BestClear } from '../ipc/bindings/BestClear'
import type { DownloadStatus } from '../ipc/bindings/DownloadStatus'
import type { EngineProgress } from '../ipc/bindings/EngineProgress'
import type { Row } from './pve'
import { type WatchStep, watchStep } from './watch'

/** BAR's page for one replay, which also has its download link. */
export const REPLAY_PAGE = 'https://www.beyondallreason.info/replays?gameId='

/** The service's list of the last 365 days. */
export const RECENT = 'recent'

/** A BAR replay id: 32 lowercase hex digits, safe in an address. */
export function isReplayId(text: string): boolean {
	return /^[0-9a-f]{32}$/.test(text)
}

/** BAR's page for the replay, or `null` for anything that is not a replay id. */
export function replayPage(gameId: string): string | null {
	return isReplayId(gameId) ? `${REPLAY_PAGE}${gameId}` : null
}

/** A list's name on its button: `Last 365 days`, or its year. */
export function listLabel(key: string): string {
	return key === RECENT ? 'Last 365 days' : key
}

/** What a list holds, for its button's tooltip. */
export function listHelp(key: string): string {
	return key === RECENT
		? 'The hardest games won in the last 365 days'
		: `The hardest games won in ${key}, ranked against ${key} only: the game changes, so no year is ranked against another`
}

/** The day a game was played, as the service dated it (UTC). */
export function playedOn(playedAt: string): string {
	return /^\d{4}-\d{2}-\d{2}/.test(playedAt) ? playedAt.slice(0, 10) : ''
}

/** `Won by A`, `Won by A and B`, `Won by A, B and C`. */
export function winnersText(winners: readonly string[]): string {
	if (winners.length === 0) return ''
	if (winners.length === 1) return `Won by ${winners[0]}`
	return `Won by ${winners.slice(0, -1).join(', ')} and ${winners[winners.length - 1]}`
}

/** One of a room member's best clears, as the room's own table shows it. */
export type OwnClear = {
	name: string
	clear: BestClear
	/** The first of the person's rows, which carries their name. */
	first: boolean
}

/**
 * The best clears of everyone in the room, in the order the room lists
 * them, hardest first within each. Anyone without one is left out.
 */
export function roomBest(rows: readonly Row[]): OwnClear[] {
	return rows.flatMap((row) =>
		(row.player?.accomplishments.challenges.bestClears ?? [])
			.filter((clear) => isReplayId(clear.gameId))
			.map((clear, index) => ({ name: row.name, clear, first: index === 0 })),
	)
}

/**
 * Where a Watch of somebody else's replay has got: the replay itself comes
 * first, from BAR's archive, then its engine, game and map as any Watch.
 */
export function remoteWatchStep(
	engine: EngineProgress | null,
	download: DownloadStatus,
): WatchStep {
	if (engine === null && download.state !== 'running') {
		return {
			label: 'Replay',
			fraction: null,
			title: 'Fetching the replay from BAR’s archive',
		}
	}
	return watchStep('for this replay', engine, download)
}
