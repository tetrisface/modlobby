/**
 * Choosing which rooms to show, and in what order.
 *
 * The default order is Chobby's, ported from `BattleListWindow:CompareItems`
 * (`battle_list_window.lua:960`), because a room's position in that list is
 * something people navigate by muscle memory. What we add on top is the
 * ability to sort by a column instead, which Chobby has no way to do.
 */

import type { BattleView } from '../ipc/bindings/BattleView'
import type { BattleList } from '../ipc/bindings/BattleList'
import type { BattleSort } from '../ipc/bindings/BattleSort'
import type { ModeFilter } from '../ipc/bindings/ModeFilter'
import type { UserView } from '../ipc/bindings/UserView'
import { wordAt } from './compose'
import { ordered } from './reorder'
import { hasEveryWord, wordsOf } from './search'

export type Row = {
	/** Which server the room is on. */
	server: string
	/** The room across every server; see `battleKey`. */
	key: string
	battle: BattleView
	running: boolean
	/** Whether anyone in the room is a friend. */
	hasFriend: boolean
	/** Whether the room's friends-only gate turned us away; see `store/gates`. */
	refusedAtGate: boolean
	/** The room's median rank, 0-7; see `medianChevron`. */
	chev: number | null
	/** Mods on top of the game; see `isModded`. */
	modded: boolean
	/** The people watching, the autohost left out; see `spectators`. */
	spectators: number
}

/** A room's name across every server: two servers can each have a battle 12. */
export const battleKey = (server: string, id: number) => `${server}/${id}`

/**
 * How many people are watching a room.
 *
 * The server counts an autohost among its own room's spectators, since that
 * is how it sits there (`lobby-core`'s `Battle::from_opened`), and the player
 * count is built on that. But a bot watching is nobody watching, so what is
 * shown leaves it out. A person hosting is counted like anyone else: they
 * are a spectator only when they really are one.
 */
export function spectators(
	battle: Pick<BattleView, 'founder' | 'spectatorCount'>,
	users: Record<string, Pick<UserView, 'status'>>,
): number {
	const hostIsBot = users[battle.founder]?.status.bot ?? false
	return Math.max(0, battle.spectatorCount - Number(hostIsBot))
}

/**
 * How a room's shape is said out loud: `2x8` is `8v8`. One team of several is
 * co-op when it plays AI; people against people in that shape keep the raw
 * `1v16`, which at least claims nothing the room is not.
 */
export function layoutLabel(battle: BattleView): string {
	const { layout } = battle
	if (!layout) return ''
	const { teams, teamSize } = layout
	if (teams >= 2) return Array(teams).fill(teamSize).join('v')
	// Bots are only known for the room we are in; the title is the rest.
	const vsAi = battle.bots.length > 0 || isVsAi(battle)
	return teamSize > 1 && vsAi ? 'coop' : `1v${teamSize}`
}

/**
 * Whether a room looks like it is against AI.
 *
 * A room's bots only arrive once you have joined it (`spring_out.ex:651`, sent
 * with the join reply), so the title is genuinely all the list has to go on.
 * Chobby matches three phrases; this matches the same three case-insensitively
 * and adds the ones BAR's autohosts actually use.
 */
const VS_AI =
	/\bvs\.?\s*(ai|scavengers?|raptors?|chickens?|bots?)\b|\bpve\b|\bcoop\b/i

export function isVsAi(battle: BattleView): boolean {
	return VS_AI.test(battle.title)
}

/**
 * Chobby's search: one word is a substring of any field, several words must
 * each appear somewhere, in any field and any order
 * (`battle_list_window.lua:1030-1085`). The people in the room are fields
 * too, so a name finds the room its player is in.
 */
export function matches(
	battle: BattleView,
	query: string | readonly string[],
): boolean {
	return hasEveryWord(
		[
			battle.title,
			battle.mapName,
			battle.founder,
			battle.gameName,
			...battle.members,
		].join(' '),
		query,
	)
}

export function keep(
	row: Row,
	filters: BattleList,
	query: string | readonly string[],
): boolean {
	const { battle } = row
	if (filters.friendsOnly && !row.hasFriend) return false
	if (!filters.showPassworded && battle.passworded) return false
	if (!filters.showLocked && battle.locked) return false
	if (!filters.showRunning && row.running) return false
	if (!filters.showEmpty && idle(row)) return false
	if (!matchesMode(row, filters.mode)) return false
	return matches(battle, query)
}

/**
 * What the search may finish the word under the caret with: the title's
 * words, the map as the list names it, the game and the people of every room
 * the filters and the rest of the query leave on screen, so a completion never
 * asks for a room nobody can see. `shown` names the maps, as `shownMapNames`
 * does.
 */
export function searchKeys(
	rows: readonly Row[],
	filters: BattleList,
	query: string,
	caret: number,
	shown: (maps: readonly string[]) => ReadonlyMap<string, string>,
): string[] {
	const { from } = wordAt(query, caret)
	const rest = wordsOf(`${query.slice(0, from)} ${query.slice(caret)}`)
	const on = rows.filter((row) => keep(row, filters, rest))
	const maps = shown(on.map((row) => row.battle.mapName))
	const once = new Map<string, string>()
	for (const { battle } of on) {
		for (const key of [
			...titleWords(battle.title),
			maps.get(battle.mapName) ?? battle.mapName,
			battle.gameName,
			...battle.members,
		]) {
			const folded = key.toLowerCase()
			if (!once.has(folded)) once.set(folded, key)
		}
	}
	return [...once.values()]
}

/** A title's words without the punctuation around them: `(Ranked!)` is `Ranked`. */
const titleWords = (title: string) =>
	title
		.split(/\s+/)
		.map((word) => word.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, ''))
		.filter(Boolean)

/**
 * What people mean by empty. A running room with nobody in it is still worth
 * watching; Chobby's comparator draws the same line.
 */
const idle = (row: Row) => row.battle.playerCount === 0 && !row.running

function matchesMode(row: Row, mode: ModeFilter): boolean {
	if (mode === 'all') return true
	// An idle modded room has no side yet: whoever walks in makes it one, so
	// both filters keep it.
	if (row.modded && idle(row)) return true
	return mode === 'pve' ? isVsAi(row.battle) : !isVsAi(row.battle)
}

/**
 * Whether a room plays with mods on top of its game.
 *
 * The list never sees a room's script tags, which is where a host announces
 * its mods, so this reads what it can see: the room is on the mods server,
 * whose hosts all run them; its game is not BAR at all; or its title says
 * so, which is how our autohosts name their rooms and how any host can opt
 * in -- the same reading the PvE filter takes off a title.
 */
const SAYS_MODS = /\bmutators?\b|\bmods\b|\bmodded\b/i

export function isModded(
	battle: BattleView,
	server: string,
	modsServer: string | null,
): boolean {
	return (
		server === modsServer ||
		!/^beyond all reason\b/i.test(battle.gameName) ||
		SAYS_MODS.test(battle.title)
	)
}

/**
 * Whether a room's friends-only gate keeps us out: it said no, and nobody in
 * the room is a friend. Teiserver lets in a friend of anyone there, watchers
 * included (`consul_server.ex`, `on_friendlist?`).
 */
export const barred = (row: Row) => row.refusedAtGate && !row.hasFriend

/**
 * Which of Chobby's bands a room is in, lowest first: open rooms, then
 * running, then idle ones (no game, nobody seated), then the rooms closed to
 * us — locked, or barred — split the same way, then every passworded room as
 * one band. Relevance sorts by it before anything else.
 */
export function band(row: Row): number {
	if (row.battle.passworded) return 8
	const closed = row.battle.locked || barred(row)
	const idle = !row.running && row.battle.playerCount === 0
	return (closed ? 4 : 0) + (idle ? 2 : 0) + (row.running ? 1 : 0)
}

/**
 * Where a room's server stands in the order the reader gave the servers. One
 * they never placed stands after the rest, and with no order at all every
 * server stands level.
 */
function place(row: Row, servers: readonly string[]): number {
	const at = servers.indexOf(row.server)
	return at === -1 ? servers.length : at
}

/**
 * Chobby's order: by band, then the server's place, then player count inside
 * a band; the id breaks the tie so the order never flickers between updates.
 * Passworded rooms go by title.
 */
function relevance(a: Row, b: Row, servers: readonly string[]): number {
	const apart = band(a) - band(b) || place(a, servers) - place(b, servers)
	if (apart !== 0) return apart
	if (a.battle.passworded)
		return a.battle.title.toLowerCase() < b.battle.title.toLowerCase() ? -1 : 1

	if (a.battle.playerCount !== b.battle.playerCount)
		return b.battle.playerCount - a.battle.playerCount

	return watchers(a, b) || b.battle.id - a.battle.id
}

/**
 * Relevance's second key: more spectators first.
 *
 * Among rooms with the same number of players, the one people are watching is
 * the more interesting one. The column sorts keep their plain id tie-break —
 * this is the default order's opinion, not a rule about every column.
 */
function watchers(a: Row, b: Row): number {
	return b.spectators - a.spectators
}

/** The two made orders run one way, the notable rooms first; a column flips. */
export const fixed = (sort: BattleSort) =>
	sort === 'relevance' || sort === 'modded'

const BY: Record<
	Exclude<BattleSort, 'relevance' | 'modded'>,
	(row: Row) => string | number
> = {
	players: (row) => row.battle.playerCount,
	title: (row) => row.battle.title.toLowerCase(),
	map: (row) => row.battle.mapName.toLowerCase(),
	rank: (row) => row.chev ?? -1,
}

export function compare(
	a: Row,
	b: Row,
	sort: BattleSort,
	descending: boolean,
	/** The servers, first to last; only the two made orders read it. */
	servers: readonly string[] = [],
) {
	if (sort === 'relevance') return relevance(a, b, servers)
	// The modded rooms ahead of everything, then Chobby's order: an empty
	// modded autohost under three hundred busy rooms is as good as hidden.
	if (sort === 'modded')
		return Number(b.modded) - Number(a.modded) || relevance(a, b, servers)

	const key = BY[sort]
	const left = key(a)
	const right = key(b)
	if (left === right) return a.battle.id - b.battle.id

	const order = left < right ? -1 : 1
	return descending ? -order : order
}

export function arrange(
	rows: Row[],
	filters: BattleList,
	query: string,
	servers: readonly string[] = [],
): Row[] {
	const words = wordsOf(query)
	return rows
		.filter((row) => keep(row, filters, words))
		.sort((a, b) =>
			compare(a, b, filters.sort, filters.sortDescending, servers),
		)
}

/** Every sort, with what the list calls it and what a hover explains. */
export const SORTS: ReadonlyArray<{
	key: BattleSort
	label: string
	tip: string
}> = [
	{
		key: 'relevance',
		label: 'Relevance',
		tip: "Chobby's order: open rooms, then the fuller and the more watched",
	},
	{
		key: 'modded',
		label: 'Modded',
		tip: 'Relevance, with rooms that play with mods ahead of the rest',
	},
	{ key: 'players', label: 'Players', tip: 'How many are playing' },
	{ key: 'title', label: 'Title', tip: 'By name' },
	{ key: 'map', label: 'Map', tip: 'By map' },
	{ key: 'rank', label: 'Rank', tip: "The room's median rank" },
]

export const MODES: ReadonlyArray<{ key: ModeFilter; label: string }> = [
	{ key: 'all', label: 'All' },
	{ key: 'pvp', label: 'PvP' },
	{ key: 'pve', label: 'PvE' },
]

/**
 * The rows in a held order, for while the pointer is over the list.
 *
 * On a busy evening the list re-sorts every few seconds, which means the room
 * you are reaching for jumps away as you reach. So while the pointer is inside
 * the list the *order* holds still and only the rows' contents update; the
 * fresh order applies the moment the pointer leaves. `held` is the order being
 * preserved, as battle keys:
 *
 * - a held key whose room has closed simply drops out — a row cannot outlive
 *   its room, and the collapse is the one movement that cannot be helped;
 * - a room the held order does not know is appended at the bottom, in its own
 *   sorted order, rather than teleporting into the middle;
 * - a room in `moved` takes its place by the fresh sort among the held rooms,
 *   which everything else keeps.
 */
export function stabilize(
	sorted: Row[],
	held: readonly string[],
	/**
	 * Rooms that may leave their held place: each goes in just above the first
	 * held room the fresh sort puts below it. See `regrouped`.
	 */
	moved: ReadonlySet<string> = new Set(),
): Row[] {
	const byKey = new Map(sorted.map((row) => [row.key, row]))
	const rank = new Map(sorted.map((row, index) => [row.key, index]))
	// The same "saved order, applied to what is actually there" rule the chat
	// tabs follow, over battle keys instead of room names.
	const staying = ordered(
		[...byKey.keys()].filter((key) => !moved.has(key)),
		held.filter((key) => !moved.has(key)),
	)
	const moving = [...moved]
		.filter((key) => byKey.has(key))
		.sort((a, b) => rank.get(a)! - rank.get(b)!)
	// `ordered` puts the held rooms first; the ones opened since stay under them.
	const known = new Set(held)
	let end = staying.filter((key) => known.has(key)).length
	for (const key of moving) {
		const below = staying.findIndex(
			(other, at) => at < end && rank.get(other)! > rank.get(key)!,
		)
		staying.splice(below === -1 ? end : below, 0, key)
		end += 1
	}
	return staying.flatMap((key) => byKey.get(key) ?? [])
}

/**
 * The held rooms whose band changed since the order was taken: a game that
 * started, a room that locked or emptied. Held where it was, a room that
 * started its game sits among the open ones for as long as the pointer stays
 * in the list, which reads as a room to join.
 *
 * Where the pointer is plays no part. Sparing the room under it would put that
 * room back in its held place the moment the pointer reached it, leaving
 * another room under the pointer, and release it again when the pointer moved
 * on: the rows would chase the pointer.
 */
export function regrouped(
	sorted: readonly Row[],
	/** Each held room's band when the order was taken, by key. */
	bands: ReadonlyMap<string, number>,
): Set<string> {
	return new Set(
		sorted
			.filter((row) => {
				const was = bands.get(row.key)
				return was !== undefined && was !== band(row)
			})
			.map((row) => row.key),
	)
}

/**
 * The middle chevron of the people in a room.
 *
 * Chevrons are the only measure of a player the list is ever given. Nothing
 * on the wire carries a rating: `ADDUSER` is name and country, `CLIENTSTATUS`
 * is a 0-7 rank, `s.user.whois` answers with a colour and an icon, and real
 * OpenSkill reaches a client only as script tags for the one room it is in.
 * So this is what a room's strength has to be read off, and it is a poor
 * proxy: teiserver computes the rank from hours played plus contributor role
 * (`cache_user.ex:1137`), which is how long people have been here, not how
 * well they play.
 *
 * Median rather than mean, because one 7 among five 1s averages to a room
 * that nobody in it resembles. An even count lands on a half — the hours
 * behind the chevrons never leave the server, so there is nothing here to
 * break the tie with, and `3.5` says that where rounding would pick a side.
 */
export function medianChevron(ranks: readonly number[]): number | null {
	if (ranks.length === 0) return null
	const sorted = [...ranks].sort((a, b) => a - b)
	const mid = sorted.length >> 1
	if (sorted.length % 2 === 1) return sorted[mid]!
	return (sorted[mid - 1]! + sorted[mid]!) / 2
}
