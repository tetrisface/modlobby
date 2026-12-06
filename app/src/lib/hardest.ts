import type { DownloadStatus } from '../ipc/bindings/DownloadStatus'
import type { EngineProgress } from '../ipc/bindings/EngineProgress'
import type { ListedClear } from '../ipc/bindings/ListedClear'
import type { Row } from './pve'
import { type WatchStep, watchStep } from './watch'

/** BAR's page for one replay, which also has its download link. */
export const REPLAY_PAGE = 'https://www.beyondallreason.info/replays?gameId='

/** The service's list of the last 365 days. */
export const RECENT = 'recent'

/** The list of what the people in the lobby have won, ahead of the service's. */
export const LOBBY = 'lobby'

/** The opponents the service keeps lists for, by its names for them. */
export const MODES = ['Raptors', 'Scavengers', 'Barbarian'] as const

/** A BAR replay id: 32 lowercase hex digits, safe in an address. */
export function isReplayId(text: string): boolean {
	return /^[0-9a-f]{32}$/.test(text)
}

/** BAR's page for the replay, or `null` for anything that is not a replay id. */
export function replayPage(gameId: string): string | null {
	return isReplayId(gameId) ? `${REPLAY_PAGE}${gameId}` : null
}

/** A list's name on its button: `This lobby`, `Last 365 days`, or its year. */
export function listLabel(key: string): string {
	if (key === LOBBY) return 'This lobby'
	return key === RECENT ? 'Last 365 days' : key
}

/** What a list holds, for its button's tooltip. */
export function listHelp(key: string): string {
	if (key === LOBBY)
		return 'The hardest games the people in this lobby have won'
	return key === RECENT
		? 'The hardest games won in the last 365 days'
		: `The hardest games won in ${key}, ranked against ${key} only: the game changes, so no year is ranked against another`
}

/** The day a game was played, as the service dated it (UTC). */
export function playedOn(playedAt: string): string {
	return /^\d{4}-\d{2}-\d{2}/.test(playedAt) ? playedAt.slice(0, 10) : ''
}

/**
 * The best clears of everyone in the lobby as one list: each game once,
 * hardest first, with the people here who won it in the lobby's order.
 */
export function lobbyClears(rows: readonly Row[]): ListedClear[] {
	const games = new Map<string, Omit<ListedClear, 'rank'>>()
	for (const row of rows) {
		for (const clear of row.player?.accomplishments.challenges.bestClears ??
			[]) {
			if (!isReplayId(clear.gameId)) continue
			const held = games.get(clear.gameId)
			if (held) held.winners.push(row.name)
			else games.set(clear.gameId, { ...clear, winners: [row.name] })
		}
	}
	return [...games.values()]
		.sort((a, b) => b.challenge - a.challenge)
		.map((clear, index) => ({ rank: index + 1, ...clear }))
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
