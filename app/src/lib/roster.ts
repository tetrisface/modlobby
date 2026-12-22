import type { BattleView } from '../ipc/bindings/BattleView'
import type { BotView } from '../ipc/bindings/BotView'
import type { UserView } from '../ipc/bindings/UserView'
import type { VacancyView } from '../ipc/bindings/VacancyView'
import { isVsAi } from './battles'
import { isUnrated, type Skill } from './skill'

/**
 * Who bosses a room, from what BarManager says: every boss, joined with
 * commas (`barmanager.py`, `','.join(spads.getBosses())`).
 */
export function bossesOf(boss: string | null | undefined): string[] {
	return (boss ?? '')
		.split(',')
		.map((name) => name.trim())
		.filter((name) => name !== '')
}

/** Whether `name` is one of the room's bosses. */
export function isBoss(
	boss: string | null | undefined,
	name: string | null | undefined,
): boolean {
	return !!name && bossesOf(boss).includes(name)
}

/**
 * What the roster's order reads of somebody's strength, by name: a skill
 * where the host has sent one, or another rating read the same way.
 */
export type SkillOf = (name: string) => Pick<Skill, 'value' | 'sigma'> | null

/**
 * The room's roster, drawn before the server has said who sits where.
 *
 * Joining a room is a handshake through the host, then a burst of one
 * `CLIENTBATTLESTATUS` per member that can take a second to trickle in.
 * The battle list already knows the members, the room's shape
 * (`s.battle.teams`) and how many of them play, so the teams are laid out
 * from that and the names are seated provisionally, to be corrected as the
 * statuses arrive. The page keeps its shape; only names move.
 */

export type Team = {
	allyTeam: number
	/** Placed by the server; the strongest first, then by name. */
	users: UserView[]
	bots: BotView[]
	/** Seated here as a guess, until the server says where they really sit. */
	guessed: UserView[]
	/** Left the running game with nobody on their ID since: `!joinas` seats. */
	ghosts: string[]
	/** Seats to draw, filled or not: at least the ones taken. */
	expected: number
}

export type Roster = {
	teams: Team[]
	/** Spectators waiting for a seat, first in line first. */
	queue: UserView[]
	/** Everyone else watching: the host first, then by skill, then by name. */
	spectators: UserView[]
	/** Unplaced members with no seat to guess for them; listed as spectators. */
	pending: UserView[]
	/**
	 * The spectator count to show: the list's own while members are still
	 * being placed, since most of the unplaced are players on their way.
	 */
	spectatorCount: number
	/**
	 * Ghosts whose whole team has gone from the room, so there is no team of
	 * the room's to draw them on. Drawn together, apart from the teams.
	 */
	leavers: string[]
}

/**
 * The fewest teams ever drawn. Two, so that a room of one side still has
 * somewhere to drag a player or an AI to; and what an arriving room shows
 * while the server has said nothing about its shape.
 */
export const DEFAULT_TEAMS = 2

const emptyTeam = (allyTeam: number): Team => ({
	allyTeam,
	users: [],
	bots: [],
	guessed: [],
	ghosts: [],
	expected: 0,
})

/**
 * The room as it stands, with the running game's leavers as ghosts: on their
 * team where the room still has it, among the `leavers` where it does not. A
 * ghost is never a seat -- `expected`, the empty seats and the team count
 * leave them out.
 */
export function arrange(
	room: BattleView,
	users: Record<string, UserView>,
	me: string | null = null,
	skillOf: SkillOf = () => null,
	vacated: readonly VacancyView[] = [],
): Roster {
	const roster = seat(room, users, me, skillOf)
	const leavers: string[] = []
	for (const { name, allyTeam } of vacated) {
		// Back in the room and seated, a leaver's own row stands for them.
		if (room.members.includes(name) && users[name]?.battleStatus?.player)
			continue
		const on = roster.teams.find((t) => t.allyTeam === allyTeam)
		if (on) on.ghosts.push(name)
		else leavers.push(name)
	}
	return { ...roster, leavers }
}

function seat(
	room: BattleView,
	users: Record<string, UserView>,
	me: string | null,
	skillOf: SkillOf,
): Omit<Roster, 'leavers'> {
	const teams = new Map<number, Team>()
	const team = (allyTeam: number) => {
		const found = teams.get(allyTeam) ?? emptyTeam(allyTeam)
		teams.set(allyTeam, found)
		return found
	}

	const place = new Map(room.queue.map((name, index) => [name, index]))
	const queue: UserView[] = []
	const spectators: UserView[] = []
	const pending: UserView[] = []
	for (const name of room.members) {
		const user = users[name]
		if (!user) continue
		if (user.battleStatus?.player)
			team(user.battleStatus.allyTeam).users.push(user)
		// The server's word on who waits, whether or not a status has arrived.
		else if (place.has(name)) queue.push(user)
		else if (user.battleStatus) spectators.push(user)
		// An autohost only ever spectates its own room, status or no status.
		else if (user.status.bot) spectators.push(user)
		else pending.push(user)
	}
	for (const bot of room.bots) team(bot.status.allyTeam).bots.push(bot)
	for (let allyTeam = 0; allyTeam < DEFAULT_TEAMS; allyTeam++) team(allyTeam)

	// The queue is the server's order and nothing else. The players and the
	// watchers read by strength, which a skill tag landing late can move --
	// one row, once, since the tags come in the join's own burst. A host that
	// plays is ranked like anyone else on its team.
	queue.sort((a, b) => place.get(a.name)! - place.get(b.name)!)
	for (const t of teams.values()) t.users.sort(bySkill(skillOf))
	spectators.sort(bySkill(skillOf, room.founder))
	pending.sort(bySkill(skillOf, room.founder))
	const watchers = queue.length + spectators.length

	if (pending.length === 0) {
		for (const t of teams.values()) t.expected = t.users.length + t.bots.length
		return {
			teams: sorted(teams),
			queue,
			spectators,
			pending,
			spectatorCount: watchers,
		}
	}

	// Against AI the people are one side, so they are not dealt to the AI's.
	const count =
		room.layout?.teams ??
		(isVsAi(room) ? 1 : Math.max(teams.size, DEFAULT_TEAMS))
	for (let allyTeam = 0; allyTeam < count; allyTeam++) team(allyTeam)
	// `teamSize` is the room's cap, not its roll call: an event host sets it to
	// 100 to mean "no limit", and a hundred empty seats a side is not the shape
	// of an 8v8. How many are really coming is the list's own player count.
	const perTeam = Math.ceil(room.playerCount / count)
	for (const t of teams.values()) {
		const taken = t.users.length + t.bots.length
		// A team past the room's shape has no seats to wait on, only what is on it.
		t.expected = t.allyTeam < count ? Math.max(taken, perTeam) : taken
	}

	// The list said how many play. Those seats get the unplaced names, dealt
	// round the teams in turn; whoever is left over is most likely watching.
	// We arrive as a spectator ourselves, so our own name is never dealt.
	const placed = [...teams.values()].reduce(
		(n, t) => n + t.users.length + t.bots.length,
		0,
	)
	let toSeat = Math.max(0, room.playerCount - placed)
	const dealt = new Set<string>()
	// By name, not strength: a skill says nothing about who plays, and dealing by
	// it would swap who is guessed where as the tags land, for the statuses to
	// swap back a moment later.
	const unplaced = pending
		.filter((user) => user.name !== me)
		.sort((a, b) => a.name.localeCompare(b.name))
	const round = sorted(teams)
	for (let i = 0; toSeat > 0 && i < unplaced.length; ) {
		let seated = false
		for (const t of round) {
			if (toSeat === 0 || i >= unplaced.length) break
			if (emptySeats(t) === 0) continue
			const user = unplaced[i]!
			t.guessed.push(user)
			dealt.add(user.name)
			i += 1
			toSeat -= 1
			seated = true
		}
		if (!seated) break
	}

	return {
		teams: round,
		queue,
		spectators,
		pending: pending.filter((user) => !dealt.has(user.name)),
		spectatorCount: Math.max(room.spectatorCount, watchers),
	}
}

function sorted(teams: Map<number, Team>): Team[] {
	return [...teams.values()].sort((a, b) => a.allyTeam - b.allyTeam)
}

/**
 * The roster's order: `first` on top (the host, for the watchers), then the
 * strongest first, then by name. A skill too uncertain to show (`??`) comes
 * after every number, and no skill at all after that. `localeCompare` folds
 * case, as the chat roster's sort does, so `Zed` does not lead `alice` the
 * way the wire's byte order has it.
 */
function bySkill(skillOf: SkillOf, first: string | null = null) {
	type Key = [tier: number, strength: number]
	const key = (user: UserView): Key => {
		if (user.name === first) return [0, 0]
		const skill = skillOf(user.name)
		if (skill === null) return [3, 0]
		return [isUnrated(skill) ? 2 : 1, -skill.value]
	}
	return (a: UserView, b: UserView): number => {
		const [tierA, strengthA] = key(a)
		const [tierB, strengthB] = key(b)
		return (
			tierA - tierB || strengthA - strengthB || a.name.localeCompare(b.name)
		)
	}
}

/**
 * The lowest team number nobody else holds, so two players never collide.
 * Our own current team is not counted: moving seats is not a collision.
 */
export function freeTeam(
	room: BattleView,
	users: Record<string, UserView>,
	me: string | null,
): number {
	const taken = new Set<number>()
	for (const name of room.members) {
		const status = users[name]?.battleStatus
		if (status?.player && name !== me) taken.add(status.team)
	}
	for (const bot of room.bots) taken.add(bot.status.team)
	let team = 0
	while (taken.has(team)) team += 1
	return team
}

/** Seats a team shows empty, while its players are still on their way. */
/**
 * `BARb`, then `BARb2` -- a name for an AI that the room does not already hold.
 *
 * `claimed` carries names taken earlier in the same batch: the room's own list
 * does not catch up between the messages of a single click.
 */
export function unusedBotName(
	battle: BattleView | undefined,
	base: string,
	claimed: ReadonlySet<string> = new Set(),
): string {
	const taken = new Set((battle?.bots ?? []).map((bot) => bot.name))
	for (const name of claimed) taken.add(name)
	if (!taken.has(base)) return base
	let n = 2
	while (taken.has(`${base}${n}`)) n += 1
	return `${base}${n}`
}

/**
 * Whether an AI is a game mode rather than an opponent.
 *
 * Scavengers and Raptors are a side the game runs, not a player: the room
 * holds one of them, there is no second to copy, and a resource bonus means
 * nothing to a side that has no economy of its own. Known by name, because a
 * row is not told what the game's `luaai.lua` declares.
 */
export function isGameMode(ai: string): boolean {
	return /raptor|scav/i.test(ai)
}

export function emptySeats(team: Team): number {
	return Math.max(
		0,
		team.expected - team.users.length - team.bots.length - team.guessed.length,
	)
}

/** Seats a team has filled: its players, its AIs and those guessed onto it. */
export function filled(team: Team): number {
	return team.users.length + team.bots.length + team.guessed.length
}

/** Rows a team draws: everyone on it, its ghosts and its empty seats. */
export function teamRows(team: Team): number {
	return (
		team.users.length +
		team.bots.length +
		team.guessed.length +
		team.ghosts.length +
		emptySeats(team)
	)
}
