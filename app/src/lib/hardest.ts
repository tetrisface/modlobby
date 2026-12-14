import type { ClearSetup } from '../ipc/bindings/ClearSetup'
import type { DownloadStatus } from '../ipc/bindings/DownloadStatus'
import type { EngineProgress } from '../ipc/bindings/EngineProgress'
import type { FamilyClears } from '../ipc/bindings/FamilyClears'
import type { ListedClear } from '../ipc/bindings/ListedClear'
import type { ModOption } from '../ipc/bindings/ModOption'
import type { SetupTweak } from '../ipc/bindings/SetupTweak'
import type { Row } from './pve'
import { label, sameValue, wordsFor } from './setup'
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
 * Every opponent there are lists for: the modes, then the skirmish mode's
 * families. Those with lists come before those that can only say how far
 * they are from a win chance; within each, the busy ones before the rarer
 * the service places under `others`. A service from before families gives
 * the three modes only.
 */
export function opponents(families: readonly FamilyClears[]): Opponent[] {
	const modes: Opponent[] = MODES.map((mode) => ({
		key: mode,
		mode,
		family: ownFamily(mode),
		label: mode,
	}))
	const listless = (held: FamilyClears) => Number(held.lists.length === 0)
	const rarer = (held: FamilyClears) => Number(held.placement === 'others')
	const rest = families
		.filter((held) => held.family !== ownFamily(SKIRMISH))
		.sort((a, b) => listless(a) - listless(b) || rarer(a) - rarer(b))
		.map((held) => ({
			key: opponentKey(SKIRMISH, held.family),
			mode: SKIRMISH,
			family: held.family,
			label: held.family,
		}))
	return [...modes, ...rest]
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

/** One setting of a listed clear, in words, as its hover lists it. */
export type SetupLine = {
	key: string
	name: string
	value: string
	/** Today's default, and the one it was played under where that differs. */
	note: string
	/** Not today's default, so a lobby has to set it. */
	set: boolean
}

/**
 * A listed clear's settings in words, by the game's own option table: what a
 * load has to set first, then what is BAR's default by now, each by name. The
 * service lists those that differ from either default, so each carries both
 * under one Default heading: `1000`, or `0 (was -255)` where the default
 * changed since the game.
 */
export function setupLines(
	setup: ClearSetup,
	catalogue: readonly ModOption[],
): SetupLine[] {
	const options = new Map(catalogue.map((option) => [option.key, option]))
	return setup.settings
		.map((setting) => {
			const option = options.get(setting.key)
			const words = (text: string | null) =>
				text === null ? '?' : option ? wordsFor(option, text) : text
			const changed =
				setting.defaultThen !== null &&
				!sameValue(option, setting.defaultThen, setting.defaultNow)
			const now = words(setting.defaultNow)
			return {
				key: setting.key,
				name: option ? label(option) : setting.key,
				value: words(setting.value),
				note: changed ? `${now} (was ${words(setting.defaultThen)})` : now,
				set: !sameValue(option, setting.value, setting.defaultNow),
			}
		})
		.sort(
			(a, b) => Number(b.set) - Number(a.set) || a.name.localeCompare(b.name),
		)
}

/**
 * Whether a tweak slot holds a tweak. Base64 of even one byte pads to 4
 * characters, so anything shorter is a cleared slot, as SPADS's `0`: the
 * same as its empty default.
 */
function holdsTweak(tweak: SetupTweak): boolean {
	return tweak.bytes >= 4
}

/** One tweak of a listed clear, in a setting's columns, as its hover lists it. */
export type TweakLine = {
	/** The slot's name: `Tweak Units 3`. */
	name: string
	/** The tweak's own name, from its leading comment. */
	tweak: string | null
	size: string
	/** The slot's default, `""` in every slot BAR has. */
	note: string
}

/**
 * A listed clear's tweaks as its settings are listed: the slot, the tweak in
 * it, and the slot's default. A cleared slot equals that default and is left
 * out.
 */
export function tweakLines(
	setup: ClearSetup,
	catalogue: readonly ModOption[],
): TweakLine[] {
	const options = new Map(catalogue.map((option) => [option.key, option]))
	return setup.tweaks.filter(holdsTweak).map((tweak) => {
		const option = options.get(tweak.slot)
		return {
			name: option ? label(option) : tweak.slot,
			tweak: tweak.name,
			size: `${(tweak.bytes / 1024).toFixed(1)} KB`,
			note: '""',
		}
	})
}

/**
 * A listed clear's opponent and how many tweaks it ran: `16 AIs · 70% bonus
 * · 13 tweaks`. Against `mode`'s Raptors or Scavengers the AIs are not
 * counted: they play as one side, however many hold it. A service from before
 * tweaks were listed only says there were some.
 */
export function setupSummary(setup: ClearSetup, mode: string): string {
	const count = mode === SKIRMISH ? setup.enemyAiCount : null
	const bonus = setup.aiBonusPercent
	const tweaks = setup.tweaks.filter(holdsTweak).length
	return [
		count === null ? null : `${count} ${count === 1 ? 'AI' : 'AIs'}`,
		bonus === null ? null : `${Math.round(bonus)}% bonus`,
		tweaks > 0
			? `${tweaks} ${tweaks === 1 ? 'tweak' : 'tweaks'}`
			: setup.customTweaks && setup.tweaks.length === 0
				? 'custom tweaks'
				: null,
	]
		.filter((part) => part !== null)
		.join(' · ')
}

/** A clear as a row shows it: a lobby's own may be against another family. */
export type ShownClear = ListedClear & { aiFamily?: string | null }

/**
 * The best clears of everyone in the lobby as one list: each game once,
 * hardest first, with the people here who won it in the lobby's order.
 *
 * A player's best clears span the mode's AI families, and the service names a
 * clear's family only when it is not the mode's own (BARb). The lobby itself
 * can be against another (SMRTBARb), so a row names its family whenever that
 * is not the lobby's `family` (the mode's own when the service named none): a
 * BARb game in a SMRTBARb lobby reads `· BARb`.
 */
export function lobbyClears(
	rows: readonly Row[],
	mode: string,
	family?: string | null,
): ShownClear[] {
	const own = ownFamily(mode)
	const lobby = family ?? own
	const games = new Map<string, Omit<ShownClear, 'rank'>>()
	for (const row of rows) {
		for (const clear of row.player?.accomplishments.challenges.bestClears ??
			[]) {
			if (!isReplayId(clear.gameId)) continue
			const held = games.get(clear.gameId)
			if (held) {
				held.winners.push(row.name)
				continue
			}
			const against = clear.aiFamily ?? own
			games.set(clear.gameId, {
				...clear,
				aiFamily: against === lobby ? null : against,
				winners: [row.name],
				setup: null,
			})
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
