import { Channel } from '@tauri-apps/api/core'
import {
	batch,
	createEffect,
	createMemo,
	createRoot,
	createSignal,
	onCleanup,
} from 'solid-js'
import type { BattleStages } from '../ipc/bindings/BattleStages'
import type { BuildOrders } from '../ipc/bindings/BuildOrders'
import type { Footage } from '../ipc/bindings/Footage'
import type { FootageBattle } from '../ipc/bindings/FootageBattle'
import type { FootageNeeds } from '../ipc/bindings/FootageNeeds'
import type { FootageProgress } from '../ipc/bindings/FootageProgress'
import type { Generation } from '../ipc/bindings/Generation'
import type { MyBattleView } from '../ipc/bindings/MyBattleView'
import type { Reel } from '../ipc/bindings/Reel'
import type { WrappedAnswer } from '../ipc/bindings/WrappedAnswer'
import type { WrappedPick } from '../ipc/bindings/WrappedPick'
import type { WrappedProgress } from '../ipc/bindings/WrappedProgress'
import type { WrappedSeason } from '../ipc/bindings/WrappedSeason'
import { api, describeError } from '../ipc/client'
import { IS_WINDOWS } from '../lib/platform'
import { localStore } from '../lib/resize'
import { serverId } from '../lib/servers'
import { joiner } from '../lib/vote'
import type { Working } from '../lib/wrapped/generation'
import { EDITION, celebrates } from '../lib/wrapped/season'
import { type ServerState, lobby } from './lobby'
import { settings } from './settings'

/**
 * The Wrapped tab's year, build orders and saved files, held for the run: a
 * download or a film being saved goes on while another tab is open. Who has
 * seen the film, and whose generation is not finished, is kept beyond the run.
 *
 * Everything here answers something the player did. One thing goes on by
 * itself: a generation that was paused for them to play.
 */

export type Player = { account: number; name: string }

/** BAR's own server, by its id. */
export function barServer(): string | null {
	const bar = settings()?.servers.find((entry) => entry.builtin === 'bar')
	return bar ? serverId(bar.host) : null
}

/** Who is logged in to BAR. */
export function barPlayer(): Player | null {
	const session = lobby.servers[barServer() ?? '']
	const name = session?.me
	const account = name ? session.users[name]?.userId : null
	return name && account ? { account, name } : null
}

export type Year =
	| { phase: 'asking'; progress: WrappedProgress | null }
	| { phase: 'answered'; at: number; answer: WrappedAnswer }
	| { phase: 'failed'; reason: string }

/** How long an answer is not asked about again. Rust holds its own to the same. */
const DAY = 24 * 60 * 60 * 1000

const [years, setYears] = createSignal<Record<number, Year>>({})
export const yearOf = (account: number): Year | undefined => years()[account]

/** Whose year is being fetched, or has been: what the player pressed for. */
const [opened, setOpened] = createSignal<Record<number, 'fetching' | 'done'>>(
	{},
)
export const openedOf = (account: number) => opened()[account]

/**
 * Fetches `account`'s year, unless it is here, and the recordings its film
 * draws build orders from. The film is shown when all of it has been tried.
 */
export async function openYear(account: number): Promise<void> {
	if (openedOf(account) === 'fetching') return
	const set = (now: 'fetching' | 'done') =>
		setOpened((all) => ({ ...all, [account]: now }))
	set('fetching')
	const held = yearOf(account)
	if (!(held?.phase === 'answered' && Date.now() - held.at < DAY))
		await askYear(account)
	const picks = seasonOf(account)?.picks
	if (picks) {
		await addOrders(account, picks)
		await lookForFootage(account, battlesOf(picks))
	}
	set('done')
}

/** Accounts by the year of an edition: the next year's film is another one. */
type Noted = Record<string, number[] | undefined>

function readNoted(name: string): Noted {
	try {
		const held: unknown = JSON.parse(localStore()?.getItem(name) ?? '{}')
		// With one edition there was one list, of 2026's accounts.
		if (Array.isArray(held)) return { 2026: held }
		return held && typeof held === 'object' ? (held as Noted) : {}
	} catch {
		return {}
	}
}

/** What is noted of accounts on this computer, for this edition's film. */
function notes(name: string) {
	const [noted, setNoted] = createSignal(readNoted(name))
	const accounts = () => {
		const held = noted()[EDITION]
		return Array.isArray(held) ? held : []
	}
	const has = (account: number) => accounts().includes(account)
	function set(account: number, on: boolean) {
		if (has(account) === on) return
		const others = accounts().filter((other) => other !== account)
		const now = on ? [...others, account] : others
		setNoted((all) => ({ ...all, [EDITION]: now }))
		try {
			localStore()?.setItem(name, JSON.stringify(noted()))
		} catch {
			// Forgotten at the next start, not broken.
		}
	}
	return { has, set, any: () => accounts().length > 0 }
}

/** Who saw the film to its end: their tab opens at the summary. */
const watched = notes('modlobby.wrappedWatched')
export const watchedOf = watched.has
export const markWatched = (account: number): void => watched.set(account, true)

/** Whose generation was begun and is not finished: it is under way or paused. */
const begun = notes('modlobby.wrappedBegun')
export const begunOf = begun.has

/** Who asked for their film, however far that came. */
const pressed = notes('modlobby.wrappedPressed')

/** Who has opened the tab, 0 being whoever was not logged in to BAR. */
const visited = notes('modlobby.wrappedVisited')
const [firstVisit, setFirstVisit] = createSignal(false)
/** Notes a visit to the tab, until what it returns is called. */
export function visitWrapped(): () => void {
	setFirstVisit(!visited.any())
	visited.set(barPlayer()?.account ?? 0, true)
	return () => setFirstVisit(false)
}

/** Whether what a film asked for is made of is being fetched. */
const [preparing, setPreparing] = createSignal(false)
/**
 * What stands behind the tab's title: a celebration until the first visit to
 * the tab on this computer ends or asks for a film, and dots while one is made.
 */
export function wrappedMark(): 'party' | 'dots' | null {
	if (preparing() || filming().phase === 'busy') return 'dots'
	const fresh = firstVisit() || !visited.any()
	return celebrates() && fresh && !pressed.any() ? 'party' : null
}

/** Whose generation ended, and who has not opened the tab since. */
const unseen = notes('modlobby.wrappedUnseen')
export const unseenOf = unseen.has
export const markSeen = (account: number): void => unseen.set(account, false)
/** What the tab counts for whoever is logged in to BAR. */
export function wrappedCount(): number {
	const player = barPlayer()
	return player && unseenOf(player.account) ? 1 : 0
}

/** Whose film is made: every battle was tried, and some have footage. */
const settled = notes('modlobby.wrappedSettled')
/** Has the film made of what there is: what failed keeps its drawn scenes. */
export const settle = (account: number): void => settled.set(account, true)
/** Whether there is a film to see. */
export const madeOf = (account: number): boolean =>
	filmedAll(account) || settled.has(account)

/**
 * Makes `account`'s film: fetches its year, and films its battles. One that
 * was begun before goes on at its own button alone, and so does one that has
 * another account's in its way. Only on Windows can they be filmed: elsewhere
 * it is the film without footage.
 */
export async function makeVideo(account: number): Promise<void> {
	const further = !begunOf(account)
	pressed.set(account, true)
	setPreparing(true)
	await openYear(account)
	setPreparing(false)
	const picks = seasonOf(account)?.picks
	if (!further || !picks || madeOf(account)) return
	if (!IS_WINDOWS) return settle(account)
	if (filming().phase !== 'busy') await filmBattles(account, picks)
}

export function seasonOf(account: number): WrappedSeason | null {
	const held = yearOf(account)
	return held?.phase === 'answered' && held.answer.state === 'season'
		? held.answer.season
		: null
}

async function askYear(account: number): Promise<void> {
	const set = (year: Year) => setYears((all) => ({ ...all, [account]: year }))
	set({ phase: 'asking', progress: null })
	const progress = new Channel<WrappedProgress>()
	progress.onmessage = (heard) => {
		// The answer may overtake the last word on the download.
		if (yearOf(account)?.phase === 'asking')
			set({ phase: 'asking', progress: heard })
	}
	try {
		const answer = await api.wrappedSeason(account, progress)
		set({ phase: 'answered', at: Date.now(), answer })
	} catch (error) {
		set({ phase: 'failed', reason: describeError(error) })
	}
}

/** Build orders by the account they were read for and the battle. */
const [held, setHeld] = createSignal<Record<string, BuildOrders | 'missing'>>(
	{},
)
const key = (account: number, { gameId }: FootageBattle) =>
	`${account}/${gameId}`

/** Which recording is being fetched, from 1, or 0 for none. */
const [fetching, setFetching] = createSignal(0)
export { fetching }

/** Each pick's build orders, where they are here. */
export function ordersOf(
	account: number,
	picks: readonly WrappedPick[],
): (BuildOrders | null)[] {
	return picks.map((pick) => {
		const orders = held()[key(account, pick)]
		return orders === 'missing' ? null : (orders ?? null)
	})
}

/** How many of the picks' recordings were asked for in vain. */
export const missingOrders = (
	account: number,
	picks: readonly WrappedPick[],
): number =>
	picks.filter((pick) => held()[key(account, pick)] === 'missing').length

/**
 * Fetches the recordings whose build orders are not here, one at a time. The
 * film changes once, when all of them have been tried.
 */
export async function addOrders(
	account: number,
	picks: readonly WrappedPick[],
): Promise<void> {
	if (fetching() > 0) return
	const wanted = picks.filter((_, at) => !ordersOf(account, picks)[at])
	const found: Record<string, BuildOrders | 'missing'> = {}
	for (const [at, pick] of wanted.entries()) {
		setFetching(at + 1)
		found[key(account, pick)] = await ordersIn(account, pick)
	}
	setHeld((all) => ({ ...all, ...found }))
	setFetching(0)
}

/**
 * Reads the orders again whose buildings have no sizes: the search of their
 * battle may have told them since.
 */
async function addSizes(account: number, battles: readonly FootageBattle[]) {
	const found: Record<string, BuildOrders> = {}
	for (const battle of battles) {
		const orders = held()[key(account, battle)]
		if (!orders || orders === 'missing') continue
		if (Object.keys(orders.sizes).length > 0) continue
		const again = await ordersIn(account, battle)
		if (again !== 'missing') found[key(account, battle)] = again
	}
	setHeld((all) => ({ ...all, ...found }))
}

async function ordersIn(
	account: number,
	pick: FootageBattle,
): Promise<BuildOrders | 'missing'> {
	try {
		return await api.wrappedBuildOrders(account, pick.gameId, pick.recording)
	} catch {
		// Its battle keeps the scene drawn without a recording.
		return 'missing'
	}
}

/** The combat footage on this computer, by the account and the pick's place. */
type Combat = { reel: Reel; needs: FootageNeeds; bytes: number }
const [combat, setCombat] = createSignal<Record<number, Combat>>({})

const NO_FOOTAGE: (Footage | null)[] = []
export const footageOf = (account: number): (Footage | null)[] =>
	combat()[account]?.reel.battles ?? NO_FOOTAGE
/** Whether nothing is left to be filmed. */
export const filmedAll = (account: number): boolean =>
	combat()[account]?.reel.whole ?? false
/** What making the rest would download. */
export const footageNeeds = (account: number): FootageNeeds | null =>
	combat()[account]?.needs ?? null
/** How many bytes the footage and searches of all its battles take. */
export const footageBytes = (account: number): number =>
	combat()[account]?.bytes ?? 0

const battlesOf = (picks: readonly FootageBattle[]): FootageBattle[] =>
	picks.map(({ gameId, recording, won }) => ({ gameId, recording, won }))

/** How far each battle is, by the account. */
const [stages, setStages] = createSignal<Record<number, BattleStages[]>>({})
const UNKNOWN: BattleStages = { searched: false, planned: null, filmed: 0 }
export const battleStages = (account: number, place: number): BattleStages =>
	stages()[account]?.[place] ?? UNKNOWN

/** What is on the disk, and how far that is. It asks nobody for anything. */
async function readReel(account: number, battles: FootageBattle[]) {
	const reel = await api.wrappedFootage(account, battles)
	setStages((all) => ({ ...all, [account]: reel.stages }))
	return reel
}

async function lookForFootage(account: number, battles: FootageBattle[]) {
	try {
		const [reel, needs, bytes] = await Promise.all([
			readReel(account, battles),
			api.wrappedFootageNeeds(account, battles),
			api.wrappedFootageSize(account),
		])
		setCombat((all) => ({ ...all, [account]: { reel, needs, bytes } }))
	} catch {
		// The film has its drawn scenes, and making footage says what is wrong.
	}
}

/** The footage being made, or how the last of it went, and whose it is. */
export type Filming =
	| { phase: 'idle' }
	| {
			phase: 'busy'
			account: number
			/** How many engines are at work, by the most heard of at once. */
			engines: number
			progress: (Working & { began: number })[]
	  }
	| {
			phase: 'failed'
			account: number
			reasons: { battle: number; reason: string }[]
	  }

const [filming, setFilming] = createSignal<Filming>({ phase: 'idle' })
export { filming }

/** The one last begun, and what is done when it has ended, however it did. */
let last: Generation | null = null
let ended = Promise.resolve()

/** The last one, where it is paused. */
const paused = () =>
	last && filming().phase !== 'busy' && begunOf(last.account) ? last : null

/**
 * Has Rust hold what is under way or goes on by itself: an update's restart,
 * or the page loaded again, takes it up from there.
 */
async function keep(generation: Generation | null): Promise<void> {
	try {
		await api.noteGeneration(generation)
	} catch {
		// It is offered in the tab, as after any other start.
	}
}

/** What goes on once the player is done, where it was paused for them to play. */
const [goesOn, setGoesOn] = createSignal<Generation | null>(null)
export { goesOn }

/**
 * Films the player's battles, going on from what is finished. The film
 * changes once, when all were tried. Another account's generation is paused
 * for it: there is one at a time.
 */
export async function filmBattles(
	account: number,
	picks: readonly FootageBattle[],
): Promise<void> {
	const now = filming()
	if (now.phase === 'busy') {
		if (now.account === account) return ended
		await pauseGeneration()
		return filmBattles(account, picks)
	}
	setGoesOn(null)
	last = { account, battles: battlesOf(picks) }
	ended = film(last)
	return ended
}

/** Has a page that was loaded again go on with what its earlier self began. */
export async function followGeneration(): Promise<void> {
	try {
		const now = await api.wrappedFilming()
		if (now) void filmBattles(now.account, now.battles)
		else goOnLater(await api.notedGeneration())
	} catch {
		// The app starts without it.
	}
}

async function film({ account, battles }: Generation) {
	setFilming({ phase: 'busy', account, engines: 0, progress: [] })
	begun.set(account, true)
	void keep({ account, battles })
	const progress = new Channel<FootageProgress>()
	// One after the other: some words send us to the disk first.
	let words = Promise.resolve()
	progress.onmessage = (heard) => {
		words = words.then(() => note(account, battles, heard))
	}
	let after: Filming = { phase: 'idle' }
	let tried = false
	let halted = false
	try {
		const failures = await api.wrappedFilm(account, battles, progress)
		const reasons = failures.flatMap((reason, battle) =>
			reason === null ? [] : [{ battle, reason }],
		)
		if (reasons.length > 0) after = { phase: 'failed', account, reasons }
		tried = true
	} catch (error) {
		halted = stopped(error)
		if (!halted)
			after = {
				phase: 'failed',
				account,
				reasons: [{ battle: 0, reason: describeError(error) }],
			}
	}
	await addSizes(account, battles)
	await lookForFootage(account, battles)
	const whole = filmedAll(account)
	if (whole) begun.set(account, false)
	if (whole || (tried && footageOf(account).some(Boolean))) settle(account)
	setFilming(after)
	if (!halted) unseen.set(account, true)
	await keep(null)
}

/** Notes what is said of a battle under way, with how far that brought it. */
async function note(
	account: number,
	battles: FootageBattle[],
	heard: FootageProgress,
) {
	// It is said of every battle, also where there is nothing to download.
	const { engines = [], games = [], maps = [] } = footageNeeds(account) ?? {}
	const downloads = engines.length + games.length + maps.length > 0
	if (heard.work === 'fetching' && !downloads) return
	if (heard.work === 'filming' || heard.share === 1)
		try {
			await readReel(account, battles)
		} catch {
			// As far as it was known to be.
		}
	// The answer may overtake the last word.
	const now = filming()
	if (now.phase !== 'busy' || now.account !== account) return
	const { battle, work } = heard
	const others = now.progress.filter((at) => at.battle !== battle)
	const before = now.progress.find((at) => at.battle === battle)
	const { began, had, from } =
		before?.work === work
			? before
			: {
					began: Date.now(),
					had: battleStages(account, battle).filmed,
					from: heard.share,
				}
	const since = (Date.now() - began) / 1000
	const progress = [...others, { ...heard, began, since, had, from }]
	const working = progress.filter(({ share }) => share < 1).length
	setFilming({ ...now, engines: Math.max(now.engines, working), progress })
}

/** How many battles would be searched side by side, once that is known. */
const [engines, setEngines] = createSignal<number | null>(null)
export { engines }

export async function askEngines(battles: number): Promise<void> {
	try {
		setEngines(await api.wrappedEngines(battles))
	} catch {
		setEngines(1)
	}
}

const stopped = (error: unknown) =>
	(error as { code?: string } | null)?.code === 'stopped'

/** Ends the generation, and is done when it has; what is finished stays. */
export async function pauseGeneration(): Promise<void> {
	await api.wrappedFilmCancel()
	await ended
}

/**
 * Does `run`, which the generation was paused for, and has it go on by itself
 * once the player is done with that. Rust knows first: `run` may be an
 * update's restart.
 */
export async function pausedFor(run: () => unknown): Promise<void> {
	setGoesOn(null)
	await keep(paused())
	try {
		await run()
	} finally {
		setGoesOn(paused())
	}
}

/**
 * Deletes what was filmed and searched of the account's battles. The film goes
 * with it, and a generation is there to be begun: a paused one does not go on
 * by itself any more.
 */
export async function deleteFootage(
	account: number,
	picks: readonly FootageBattle[],
): Promise<void> {
	begun.set(account, false)
	settled.set(account, false)
	if (goesOn()?.account === account) {
		setGoesOn(null)
		await keep(null)
	}
	const now = filming()
	if (now.phase === 'failed' && now.account === account)
		setFilming({ phase: 'idle' })
	try {
		await api.wrappedFootageDelete(account)
	} finally {
		await lookForFootage(account, battlesOf(picks))
	}
}

/** The same for what this start was handed, unless the player began one here. */
export function goOnLater(generation: Generation | null): void {
	if (last) return
	last = generation
	setGoesOn(paused())
}

/** How long the player has to be done before a generation goes on. */
const CLEAR_MS = 10_000

/** Whether we sit in a lobby or queue for a seat, or have just asked to. */
const plays = (my: MyBattleView | null | undefined) =>
	(my?.intent ?? 'spectate') !== 'spectate'

/**
 * Whether we are in the running game on somebody's ID, or have a vote out for
 * it. The lobby has us as a spectator all along.
 */
function joins({ me, myBattle, gameRunning }: ServerState): boolean {
	const vote = myBattle?.vote
	const asked = me && vote?.by === me && joiner(vote.command, me) === me
	return asked || (gameRunning?.playingWith ?? null) !== null
}

/**
 * Has what was paused for the player go on when they are done: no engine of
 * theirs runs or waits for them, and they neither sit nor queue in any lobby,
 * nor have a vote out that would put them in its game. A skirmish is
 * never left, so it counts while its page is open. Nor does it go on while
 * another account is logged in. Returns what stops this.
 */
export function watchPlay(atSkirmish: () => boolean): () => void {
	return createRoot((dispose) => {
		// Remembered, so nothing else that happens starts the wait anew.
		const held = createMemo(
			() =>
				lobby.engine.state === 'running' ||
				Object.values(lobby.servers).some(
					(on) => plays(on.myBattle) || joins(on),
				) ||
				(atSkirmish() && plays(lobby.skirmish?.my)) ||
				(barPlayer() !== null && barPlayer()?.account !== goesOn()?.account),
		)
		createEffect(() => {
			const next = goesOn()
			if (!next || held()) return
			const goOn = () => void filmBattles(next.account, next.battles)
			const timer = setTimeout(goOn, CLEAR_MS)
			onCleanup(() => clearTimeout(timer))
		})
		return dispose
	})
}

/** The one file being saved, or the last that was. */
export type Saving =
	| { phase: 'idle' }
	| { phase: 'busy'; share: number | null }
	| { phase: 'saved'; path: string }
	| { phase: 'failed'; reason: string }

const IDLE: Saving = { phase: 'idle' }
const [saving, setSaving] = createSignal<Saving>(IDLE)
export { saving }

/** What that file is of: the film, or a clip by its id. */
const [saved, setSaved] = createSignal('')
/** How the file of `what` stands. */
export const savingOf = (what: string): Saving =>
	saved() === what ? saving() : IDLE

let stop = new AbortController()
export const cancelSave = () => stop.abort()

/**
 * Runs `job`, which saves the one file of `what` and answers where it is. `job`
 * may say how much is done, from 0 to 1, and heeds its signal.
 */
export async function save(
	what: string,
	job: (
		progress: (share: number) => void,
		signal: AbortSignal,
	) => Promise<string>,
): Promise<void> {
	if (saving().phase === 'busy') return
	stop = new AbortController()
	const { signal } = stop
	batch(() => {
		setSaved(what)
		setSaving({ phase: 'busy', share: null })
	})
	try {
		const path = await job((share) => {
			// The last words of a job that was stopped.
			if (!signal.aborted) setSaving({ phase: 'busy', share })
		}, signal)
		setSaving({ phase: 'saved', path })
	} catch (error) {
		setSaving(
			signal.aborted ? IDLE : { phase: 'failed', reason: describeError(error) },
		)
	}
}
