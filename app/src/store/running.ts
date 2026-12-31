import { createEffect, createSignal } from 'solid-js'
import { api } from '../ipc/client'
import { type Row, battleKey, isVsAi } from '../lib/battles'
import { type Running, told, track } from '../lib/running'
import { lobby, readyServers, sessions } from './lobby'

/**
 * How long each running game has been going.
 *
 * A store rather than component state because it has two sources that meet
 * here: what this window watched happen, and the one thing the server ever
 * says about it — SPADS's welcome message, which arrives as a delta from a
 * room you walked into. See `lib/running` for why those are not the same kind
 * of answer.
 */
/** By battle list key, since two servers can each have a battle 12. */
const [running, setRunning] = createSignal<Record<string, Running>>({})

export { running }

/**
 * Whichever games are going right now, and for each room whether its server
 * had been looked at before (see `track`).
 */
export function noteRunning(
	keys: ReadonlySet<string>,
	settled: (key: string) => boolean,
): void {
	// A game that ended takes its answer with it: the next one in that room is a
	// different game, and worth asking about again.
	for (const key of checked.keys()) if (!keys.has(key)) checked.delete(key)
	setRunning((held) => track(held, keys, settled, Date.now()))
}

/**
 * Notes every game that starts or ends, on every server, for as long as its
 * owner lives: the app's shell, so that a restart is seen on every tab.
 *
 * It reads each room's founder and their in-game bit and nothing else, so any
 * other status line costs nothing. A room only heard on the network is not
 * timed: it does not say whether its game is going (`lanRows`).
 */
export function watchGames(): void {
	/**
	 * The servers whose rooms have been looked at while logged in. Anything
	 * running at a server's first look was already running before it, and a
	 * server whose session dropped looks for the first time again when it is
	 * back: its games kept going while we were away.
	 */
	let looked = new Set<string>()

	createEffect(() => {
		const serverOf = new Map(
			sessions().flatMap(([server, { battles, users }]) =>
				Object.values(battles)
					.filter(({ founder }) => users[founder]?.status.inGame)
					.map(({ id }) => [battleKey(server, id), server] as const),
			),
		)
		const before = looked
		noteRunning(new Set(serverOf.keys()), (key) =>
			before.has(serverOf.get(key) ?? ''),
		)
		looked = new Set(readyServers())
	})
}

/** What a host told us, which beats anything we watched. */
export function noteToldStart(
	server: string,
	id: number,
	secondsAgo: number,
): void {
	const key = battleKey(server, id)
	checked.set(key, Date.now())
	if (asking() === key) setAsking(null)
	setRunning((held) => told(held, key, secondsAgo, Date.now()))
}

/**
 * Asking a host how long its game has been going.
 *
 * This is a private message to a real account, so it is rationed the way
 * Chobby rations it (`gui_tooltip.lua:250-266`): at most one every 400ms, and
 * only for the room the pointer is on when that moment arrives, so running the
 * cursor down the list sends one message rather than thirty. The clock runs
 * on its own from the start a host gave us, so it is not asked again until
 * that answer is `RECHECK_EVERY` old.
 */
let wanted: { server: string; key: string; founder: string } | null = null
let nextAsk = 0
let timer: ReturnType<typeof setTimeout> | undefined

/**
 * The room a question is out for, so the row can say so.
 *
 * A host may simply never answer — it is a private message to an autohost, not
 * a request with a status code — so this clears itself after a while rather
 * than waiting for a reply that is not coming.
 */
const [asking, setAsking] = createSignal<string | null>(null)
export { asking }

/** Long enough for a host to reply, short enough not to sit there lying. */
const GIVE_UP_AFTER = 8000
let giveUp: ReturnType<typeof setTimeout> | undefined

export function askAboutGame(
	server: string,
	key: string,
	founder: string,
): void {
	if (fresh(key)) return
	wanted = { server, key, founder }
	if (timer) return
	const wait = Math.max(0, nextAsk - Date.now())
	timer = setTimeout(() => {
		timer = undefined
		const ask = wanted
		wanted = null
		if (!ask || fresh(ask.key)) return
		nextAsk = Date.now() + ASK_EVERY
		setAsking(ask.key)
		clearTimeout(giveUp)
		giveUp = setTimeout(() => setAsking(null), GIVE_UP_AFTER)
		void api.requestGameStatus(ask.server, ask.founder).catch(() => {
			// A host that will not answer is not worth a notice; the estimate stands.
			setAsking(null)
		})
	}, wait)
}

const ASK_EVERY = 400

/** How often a recheck goes out, and how long an answer is taken to hold. */
export const RECHECK_EVERY = 4 * 60_000

/** When each running game's host last answered, or was asked in a recheck. */
const checked = new Map<string, number>()
let lastRecheck = 0

const checkedAt = (key: string) => checked.get(key) ?? Number.NEGATIVE_INFINITY
const fresh = (key: string) => Date.now() - checkedAt(key) < RECHECK_EVERY

/**
 * Asks two hosts how long their games have been going, one PvE and one PvP,
 * at most once every `RECHECK_EVERY`.
 *
 * A safety net for what `watchGames` cannot see: a game from before the login
 * has only a floor, and an end and a start in one message read as no change.
 * The time that has run longest without a check is the likeliest to be wrong.
 * Counting from the check rather than the start lets the next room have its
 * turn when the longest game really is that long. A room is never asked two
 * rounds running, and a host who is a person never is: they would get the
 * question as chat.
 *
 * None of this is activity, which only input is (`lib/activity`), so a lobby
 * left on the list still logs out.
 */
export function recheckGames(rows: readonly Row[]): void {
	const now = Date.now()
	if (document.visibilityState === 'hidden') return
	if (now - lastRecheck < RECHECK_EVERY) return
	const due = rows.filter(
		({ running, key, server, battle }) =>
			running &&
			checkedAt(key) < lastRecheck &&
			lobby.servers[server]?.users[battle.founder]?.status.bot,
	)
	lastRecheck = now

	const knownFrom = ({ key }: Row) =>
		Math.max(checkedAt(key), running()[key]?.since ?? now)
	for (const pve of [true, false]) {
		const [longest] = due
			.filter((row) => isVsAi(row.battle) === pve)
			.sort((a, b) => knownFrom(a) - knownFrom(b))
		if (!longest) continue
		checked.set(longest.key, now)
		// As for a hover: a host that will not answer is not worth a notice.
		void api
			.requestGameStatus(longest.server, longest.battle.founder)
			.catch(() => {})
	}
}
