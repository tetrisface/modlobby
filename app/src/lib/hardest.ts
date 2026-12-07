import type { DownloadStatus } from '../ipc/bindings/DownloadStatus'
import type { EngineProgress } from '../ipc/bindings/EngineProgress'
import type { FamilyClears } from '../ipc/bindings/FamilyClears'
import type { ListedClear } from '../ipc/bindings/ListedClear'
import type { Row } from './pve'
import { type WatchStep, watchStep } from './watch'

/** BAR's page for one replay, which also has its download link. */
export const REPLAY_PAGE = 'https://www.beyondallreason.info/replays?gameId='

/** The service's list of the last 365 days. */
export const RECENT = 'recent'

/** The service's list of the last 30 days, shown before the 365. */
export const MONTH = '30 days'

/** The list of what the people in the lobby have won, ahead of the service's. */
export const LOBBY = 'lobby'

/** The opponents the service keeps lists for, by its names for them. */
export const MODES = ['Raptors', 'Scavengers', 'Barbarian'] as const

/** The mode whose AIs come in families of their own (BARb, SMRTBARb, Apex, ...). */
export const SKIRMISH = 'Barbarian'

/** Each mode's own AI: the family its name stands for. */
const OWN_FAMILIES: Record<string, string | undefined> = {
	Barbarian: 'BARb',
	Raptors: 'RaptorsAI',
	Scavengers: 'ScavengersAI',
}

/** The family a mode's name stands for; the mode itself for one this list lacks. */
export function ownFamily(mode: string): string {
	return OWN_FAMILIES[mode] ?? mode
}

/** An opponent the tab can show: a mode, or one AI family of the skirmish mode. */
export type Opponent = {
	/** `Raptors`, or `Barbarian/SMRTBARb` for a family that is not the mode's own. */
	key: string
	mode: string
	family: string
	label: string
}

/** The key of a mode's family; the mode's own AI is the mode itself. */
export function opponentKey(
	mode: string,
	family: string | null | undefined,
): string {
	return family && family !== ownFamily(mode) ? `${mode}/${family}` : mode
}

/**
 * The opponents on their own tabs, then those under "Others", from the
 * skirmish mode's families: the service decides which AI is busy enough for a
 * tab of its own. A service from before families gives the three modes only.
 */
export function opponents(families: readonly FamilyClears[]): {
	tabs: Opponent[]
	others: Opponent[]
} {
	const tabs: Opponent[] = MODES.map((mode) => ({
		key: mode,
		mode,
		family: ownFamily(mode),
		label: mode,
	}))
	const others: Opponent[] = []
	for (const held of families) {
		if (held.family === ownFamily(SKIRMISH)) continue
		const opponent = {
			key: opponentKey(SKIRMISH, held.family),
			mode: SKIRMISH,
			family: held.family,
			label: held.family,
		}
		if (held.placement === 'others') others.push(opponent)
		else tabs.push(opponent)
	}
	return { tabs, others }
}

/** The word a challenge carries when it rests on fewer games: `medium`, `low`, or none. */
export function tierMark(level: string | null | undefined): string | null {
	return level === 'medium' || level === 'low' ? level : null
}

/** Why a challenge carries its word, for a tooltip. */
export function tierHelp(level: string): string {
	return level === 'low'
		? 'Low confidence: this setup is rarely played, so its challenge could be off by several points either way.'
		: 'Medium confidence: this setup is played less than most, so its challenge is less certain.'
}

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
	if (key === MONTH) return 'Last 30 days'
	return key === RECENT ? 'Last 365 days' : key
}

/** What a list holds, for its button's tooltip. */
export function listHelp(key: string): string {
	if (key === LOBBY)
		return 'The hardest games the people in this lobby have won'
	if (key === MONTH)
		return 'The hardest games won in the 30 days up to the newest recorded game'
	return key === RECENT
		? 'The hardest games won in the last 365 days'
		: `The hardest games won in ${key}, ranked against ${key} only: the game changes, so no year is ranked against another`
}

/** The day a game was played, as the service dated it (UTC). */
export function playedOn(playedAt: string): string {
	return /^\d{4}-\d{2}-\d{2}/.test(playedAt) ? playedAt.slice(0, 10) : ''
}

/** A clear as a row shows it: a lobby's own may be against another family. */
export type ShownClear = ListedClear & { aiFamily?: string | null }

/**
 * The best clears of everyone in the lobby as one list: each game once,
 * hardest first, with the people here who won it in the lobby's order.
 */
export function lobbyClears(rows: readonly Row[]): ShownClear[] {
	const games = new Map<string, Omit<ShownClear, 'rank'>>()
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
