/**
 * Console hooks for the dev build: emit what the runtime would, to see a room
 * state without staging it on a live server. Loaded by `main.tsx` in dev only.
 *
 *   dev.held()           a press on its way, held by the flood window 8 s
 *   dev.breath()         everyone else seated is ready: the room waits on you
 *                        (seated, between games; seats a stand-in if alone)
 *   dev.inGame('name')   a player's crossed swords; `false` takes them off
 *   dev.standIn(ally)    a made-up player joins, seated on that ally team
 *   dev.ranks()          eight of them, one at each rank, four a side: in the
 *                        skirmish on its page, else in the server room
 *   dev.vacated('a', 1)  a player gone from the running game: a ghost on team 2
 *                        (`null`: their whole team gone)
 *   dev.party('a', 'b')  a party of ours with them in it; no names ends it
 *   dev.partyIn('a')     one of our party walks into a lobby we are not in,
 *                        the fullest or `dev.partyIn('a', 'title')`; nobody
 *                        named: the first of ours, else a stand-in
 *   dev.partyInvite('a') a party with them in it asks us in
 *   dev.emit(delta)      any delta, to the room's server
 *
 * A fake lasts until the server's next word on the same thing. Reloading the
 * page drops them all: the runtime hands the page its real state again.
 *
 * While the console has the focus, a notice goes to the desktop. To see the
 * lobby's own: `setTimeout(dev.partyIn, 3000)`, and click back into the lobby.
 */
import type { BattleStatusView } from './ipc/bindings/BattleStatusView'
import type { BattleView } from './ipc/bindings/BattleView'
import type { Delta } from './ipc/bindings/Delta'
import type { PartiesView } from './ipc/bindings/PartiesView'
import type { UserView } from './ipc/bindings/UserView'
import { oursAmong } from './lib/party'
import { freeTeam } from './lib/roster'
import { applyDelta } from './store/apply'
import {
	lobby,
	mainServer,
	myRoom,
	roomServer,
	roomSession,
} from './store/lobby'

/** Applies `deltas` as the runtime's own, filed under the room's server. */
export function emit(...deltas: Delta[]): void {
	const server = roomServer()
	if (server === undefined) throw new Error('not in a room')
	for (const delta of deltas) applyDelta(delta, server)
}

function mine() {
	const session = roomSession()
	const my = session?.myBattle
	if (!session || !my) throw new Error('not in a room')
	const me = session.me ?? ''
	return { my, me, seat: session.users[me]?.battleStatus ?? null }
}

const seatOf = (name: string, status: BattleStatusView): Delta => ({
	type: 'memberStatus',
	data: { name, status, teamColour: 0 },
})

/**
 * A press held by the flood window for `ms`: Ready flipped while seated, Play
 * while watching. Then the line "leaves" and stays on its way a moment, as a
 * real one waits for its answer, before the room is as it was.
 */
export function held(ms = 8000): void {
	const { my, seat } = mine()
	// Read now: the store merges each change into this same object.
	const back = {
		readyOnItsWay: my.readyOnItsWay,
		seatOnItsWay: my.seatOnItsWay,
	}
	const wish = seat?.player
		? { readyOnItsWay: !seat.ready }
		: { seatOnItsWay: { player: true, allyTeam: 0 } }
	emit({
		type: 'myBattle',
		data: { ...my, ...wish, heldUntilMs: Date.now() + ms },
	})
	const now = () => mine().my
	setTimeout(() => {
		emit({ type: 'myBattle', data: { ...now(), heldUntilMs: null } })
		setTimeout(
			() => emit({ type: 'myBattle', data: { ...now(), ...back } }),
			400,
		)
	}, ms)
}

/**
 * Everyone else seated ready and synced, and us not: the room waiting on us
 * alone. One of them is unready for a moment first, so a second call breathes
 * again; our own button stays asked, yellow, throughout.
 */
export function breath(): void {
	const { me, seat } = mine()
	if (!seat?.player) throw new Error('take a seat first')
	// `readiness` asks nothing while a game runs: its end unreadies everyone.
	if (roomSession()?.gameRunning)
		throw new Error('a game is running here; nothing is asked until it ends')
	const seatedOthers = () => {
		const users = roomSession()?.users ?? {}
		return (myRoom()?.members ?? []).flatMap((name) => {
			const status = users[name]?.battleStatus
			return name !== me && status?.player ? [{ name, status }] : []
		})
	}
	// Alone in the room, nobody could be waiting: seat somebody who can.
	if (seatedOthers().length === 0) standIn(seat.allyTeam)
	const others = seatedOthers()
	const everyone = (firstReady: boolean) =>
		others.map(({ name, status }, i) =>
			seatOf(name, { ...status, ready: firstReady || i > 0, sync: 'synced' }),
		)
	emit(seatOf(me, { ...seat, ready: false }), ...everyone(false))
	setTimeout(() => emit(...everyone(true)), 50)
}

/** The name `standIn` joins under. */
const STAND_IN = 'dev-stand-in'

/**
 * A made-up player who joins the room seated on `allyTeam`, for states that
 * need somebody else. Their row stays until the page is reloaded.
 */
export function standIn(allyTeam = 0, name = STAND_IN, rank = 0): void {
	const { my } = mine()
	const room = myRoom()
	if (!room) throw new Error('not in a room')
	emit(
		{ type: 'userAdded', data: fake(name, rank, my.id) },
		{ type: 'member', data: { id: my.id, name, joined: true } },
		// Nobody is moving: our own seat is taken too.
		seatOf(
			name,
			seated(freeTeam(room, roomSession()?.users ?? {}, null), allyTeam),
		),
	)
}

/** A made-up person, not yet seated. */
const fake = (
	name: string,
	rank: number,
	battleId: number | null,
): UserView => ({
	name,
	country: 'SE',
	userId: null,
	lobbyClient: 'modlobby',
	status: { inGame: false, away: false, rank, moderator: false, bot: false },
	battleStatus: null,
	battleId,
})

const seated = (team: number, allyTeam: number): BattleStatusView => ({
	ready: false,
	team,
	allyTeam,
	player: true,
	handicap: 0,
	sync: 'synced',
	side: 0,
})

const RANKS = [0, 1, 2, 3, 4, 5, 6, 7]

/**
 * A stand-in at each of the eight ranks, four a side: every chevron at once.
 * On the Skirmish page they join the skirmish, which is carried whole, so it
 * is resent with them in it; anywhere else they join the server room.
 */
export function ranks(): void {
	const skirmish = lobby.skirmish
	if (location.hash !== '#/skirmish' || !skirmish) {
		for (const rank of RANKS) standIn(rank % 2, `dev-rank-${rank + 1}`, rank)
		return
	}
	// A team id nobody in the skirmish holds, one each.
	const taken = new Set([
		...skirmish.users.map((user) => user.battleStatus?.team),
		...skirmish.battle.bots.map((bot) => bot.status.team),
	])
	const freshTeam = () => {
		let team = 0
		while (taken.has(team)) team += 1
		taken.add(team)
		return team
	}
	const extras = RANKS.map((rank) => ({
		...fake(`dev-rank-${rank + 1}`, rank, skirmish.battle.id),
		battleStatus: seated(freshTeam(), rank % 2),
	}))
	applyDelta({
		type: 'skirmish',
		data: {
			...skirmish,
			users: [...skirmish.users, ...extras],
			battle: {
				...skirmish.battle,
				members: [...skirmish.battle.members, ...extras.map((u) => u.name)],
			},
		},
	})
}

/** `name`'s in-game bit, ourselves by default. */
export function inGame(name?: string, on = true): void {
	const session = roomSession()
	const who = name ?? session?.me ?? ''
	const user = session?.users[who]
	if (!user) throw new Error(`nobody called ${who} here`)
	emit({
		type: 'userStatus',
		data: { name: who, status: { ...user.status, inGame: on } },
	})
}

/**
 * A game under way that we walked into, with `name` gone from it and nobody
 * on their ID: their ghost on `allyTeam`, or with the leavers apart when
 * `null`, their whole team gone. Each call adds one. Drawn only where
 * Settings shows leavers for the room.
 */
export function vacated(name = 'alice', allyTeam: number | null = 0): void {
	const game = roomSession()?.gameRunning
	emit({
		type: 'gameRunning',
		data: {
			id: mine().my.id,
			ip: '',
			port: 0,
			added: false,
			playingWith: null,
			...game,
			vacated: [...(game?.vacated ?? []), { name, allyTeam }],
		},
	})
}

/** The server a view means, and our session there. */
function onMain() {
	const server = mainServer()
	const session = server === undefined ? undefined : lobby.servers[server]
	if (server === undefined || !session) throw new Error('not logged in')
	return { server, session }
}

/**
 * The parties on the server a view means, changed as the server would say
 * it. A plain copy: what is held is the store's own, which must not be handed
 * back to it.
 */
function parties(change: (held: PartiesView, me: string) => PartiesView): void {
	const { server, session } = onMain()
	const held: PartiesView = JSON.parse(
		JSON.stringify(session.parties ?? { mine: null, invites: [] }),
	)
	applyDelta({ type: 'parties', data: change(held, session.me ?? '') }, server)
}

/**
 * A party of ours holding `names`; with none, no party. The names of people
 * who are online read best: the panel says where each of them is.
 */
export function party(...names: string[]): void {
	parties((held, me) => ({
		...held,
		mine:
			names.length > 0
				? { id: 'dev-ours', members: [me, ...names], invited: [] }
				: null,
	}))
}

/**
 * One of our party walks into a lobby we are not in: the notice, their place
 * in the panel and the battle list's mark. Whoever is not in the party joins
 * it first. A lobby none of ours is in comes before one that holds some, so
 * each call is news. The lobby is a real one, and so is its Join.
 */
export function partyIn(name?: string, title = ''): void {
	const { server, session } = onMain()
	const others = (session.parties?.mine?.members ?? []).filter(
		(member) => member !== session.me,
	)
	const who = name ?? others[0] ?? STAND_IN
	const followed = (room: BattleView) =>
		oursAmong(session.parties, session.me, room.members).length > 0
	const [room] = Object.values(session.battles)
		.filter(
			(room) =>
				room.id !== session.myBattle?.id &&
				room.title.toLowerCase().includes(title.toLowerCase()),
		)
		.sort(
			(a, b) =>
				Number(followed(a)) - Number(followed(b)) ||
				b.playerCount - a.playerCount,
		)
	if (!room) throw new Error(`no other lobby ${title}`.trim())

	const say = (delta: Delta) => applyDelta(delta, server)
	const from = session.users[who]?.battleId ?? null
	if (!session.users[who]) say({ type: 'userAdded', data: fake(who, 0, null) })
	// Out of their old lobby before they are ours, or that one is news too.
	if (from !== null)
		say({ type: 'member', data: { id: from, name: who, joined: false } })
	if (!others.includes(who)) party(...others, who)
	say({ type: 'member', data: { id: room.id, name: who, joined: true } })
}

/** A party holding `names` asks us in; each call is one more. */
export function partyInvite(...names: string[]): void {
	parties((held, me) => ({
		...held,
		invites: [
			...held.invites,
			{ id: `dev-${held.invites.length}`, members: names, invited: [me] },
		],
	}))
}

Object.assign(window, {
	dev: {
		emit,
		held,
		breath,
		inGame,
		standIn,
		ranks,
		vacated,
		party,
		partyIn,
		partyInvite,
	},
})
