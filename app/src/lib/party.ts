/**
 * A party: the people teiserver's balance keeps on one team.
 *
 * The server tells a party only to its members and to whoever is asked in,
 * so what is here is our own and the ones asking us in; nobody else's is
 * visible. What a lobby adds is where the others are: each is on the user
 * list like anyone, so a party that has gone to a lobby can be followed there.
 */
import type { BattleView } from '../ipc/bindings/BattleView'
import type { PartiesView } from '../ipc/bindings/PartiesView'
import type { PartyView } from '../ipc/bindings/PartyView'
import type { UserView } from '../ipc/bindings/UserView'

type Held = PartiesView | null | undefined

/** Whether `name` is in our party with us. Never ourselves: the mark is the others'. */
export const partied = (parties: Held, name: string, me: string | null) =>
	name !== me && (parties?.mine?.members.includes(name) ?? false)

/** Whether `name` is asked into our party and has yet to answer. */
export const asked = (parties: Held, name: string) =>
	parties?.mine?.invited.includes(name) ?? false

/** Which of our party, other than us, are among `members`: a lobby's, say. */
export const oursAmong = (
	parties: Held,
	me: string | null,
	members: readonly string[],
) =>
	(parties?.mine?.members ?? []).filter(
		(name) => name !== me && members.includes(name),
	)

/** The party asking us in that `name` is in, where there is one. */
export const askedBy = (parties: Held, name: string) =>
	parties?.invites.find((party) => party.members.includes(name))

type People = Record<string, { status: Pick<UserView['status'], 'bot'> }>

/**
 * Whether an invitation could reach `name`: the server asks only someone who
 * is online, an autohost is nobody to play beside, and whoever is in ours or
 * asked already needs no asking.
 */
const askable = (
	name: string,
	users: People,
	parties: Held,
	me: string | null,
) =>
	name !== me &&
	users[name] !== undefined &&
	!users[name].status.bot &&
	!partied(parties, name, me) &&
	!asked(parties, name)

/** The friends an invitation could go to now, by name. */
export function friendsToAsk(
	friends: readonly string[],
	users: People,
	parties: Held,
	me: string | null,
): string[] {
	return friends
		.filter((name) => askable(name, users, parties, me))
		.sort((a, b) => a.localeCompare(b))
}

/** Typing less than this finds nobody: one letter matches half the server. */
const TYPED = 2

/**
 * Everyone online an invitation could go to whose name holds what was
 * typed: that very name first, then friends, capped so it stays a list.
 */
export function matchesToAsk(
	typed: string,
	users: People,
	friends: readonly string[],
	parties: Held,
	me: string | null,
	cap = 8,
): string[] {
	const needle = typed.trim().toLowerCase()
	if (needle.length < TYPED) return []
	const known = new Set(friends)
	return Object.keys(users)
		.filter(
			(name) =>
				name.toLowerCase().includes(needle) &&
				askable(name, users, parties, me),
		)
		.sort(
			(a, b) =>
				// The name typed whole is who was meant, friend or not.
				Number(b.toLowerCase() === needle) -
					Number(a.toLowerCase() === needle) ||
				Number(known.has(b)) - Number(known.has(a)) ||
				a.localeCompare(b),
		)
		.slice(0, cap)
}

/**
 * What a change holds that is worth saying: each party that started asking
 * us in, and each person who joined the party we were already in. Ours as we
 * walk into it names nobody: who is there is what we came for.
 */
export function news(
	before: Held,
	after: Held,
	me: string | null,
): { invited: PartyView[]; joined: string[] } {
	const asking = new Set(before?.invites.map((party) => party.id))
	const was = before?.mine
	const now = after?.mine
	return {
		invited: (after?.invites ?? []).filter((party) => !asking.has(party.id)),
		joined:
			was && now && was.id === now.id
				? now.members.filter(
						(name) => name !== me && !was.members.includes(name),
					)
				: [],
	}
}

/** Where each of the others in our party is: a lobby's id, or `null` in none. */
export type Whereabouts = Record<string, number | null>

export function whereabouts(
	party: PartyView | null | undefined,
	me: string | null,
	users: Record<string, Pick<UserView, 'battleId'> | undefined>,
): Whereabouts {
	const others = (party?.members ?? []).filter((name) => name !== me)
	return Object.fromEntries(
		others.map((name) => [name, users[name]?.battleId ?? null]),
	)
}

/**
 * The lobbies our party walked into since `before`: each one that holds some
 * of ours now and held none of ours then, where we do not stand ourselves.
 * One entry a lobby, naming everyone of ours in it: three friends following
 * each other into a lobby is one piece of news, said when the first arrives.
 */
export function arrivals(
	before: Whereabouts,
	after: Whereabouts,
	mine: number | null,
): { battle: number; names: string[] }[] {
	const held = new Set(Object.values(before))
	const fresh = new Map<number, string[]>()
	for (const [name, battle] of Object.entries(after)) {
		if (battle === null || battle === mine || held.has(battle)) continue
		fresh.set(battle, [...(fresh.get(battle) ?? []), name])
	}
	return [...fresh].map(([battle, names]) => ({ battle, names }))
}

/** Where one of ours is, against where we stand. */
export type Place<B> =
	| { kind: 'here' }
	| { kind: 'lobby'; battle: B }
	/** Online and in no lobby, or in one the list does not have. */
	| { kind: 'idle' }

export function placeOf<B = BattleView>(
	user: Pick<UserView, 'battleId'> | undefined,
	battles: Record<number, B>,
	mine: number | null,
): Place<B> {
	const id = user?.battleId ?? null
	if (id === null) return { kind: 'idle' }
	if (id === mine) return { kind: 'here' }
	const battle = battles[id]
	return battle === undefined ? { kind: 'idle' } : { kind: 'lobby', battle }
}

const NAMES = new Intl.ListFormat('en', { type: 'conjunction' })

/** `alice, bob, and carol`. */
export const listed = (names: readonly string[]) => NAMES.format(names)
