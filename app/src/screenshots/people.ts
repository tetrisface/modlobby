/**
 * Made-up people and the lobbies they sit in. Every name is invented; none is
 * anybody's account.
 */
import type { BattleStatusView } from '../ipc/bindings/BattleStatusView'
import type { BattleView } from '../ipc/bindings/BattleView'
import type { ServerSnapshot } from '../ipc/bindings/ServerSnapshot'
import type { UserView } from '../ipc/bindings/UserView'

export const ME = 'Kestrel'

const NAMES = `
Bramblewick NovaFrost TidePilot Ironclad_7 quietstorm Mossback Halcyon Vexa
Driftwood Saltmarsh Orrery Pallas Cinderjack Lumen GraniteFox Fenwick Starling
Wrenfield Okapi Tamsin Brisk Quillon Marrow Juniper Cobalt_ Rook Sable Thistle
Alder Zephyrine Kodiak Emberline Pike Lark Cairn Basalt Heron Mistral Corvid
Larchmont Tarn Oriel Peregrine Sorrel Vantage Wicket Yarrow Bastion Calyx
Dunlin Eskar Flint_ Gannet Hollis Isola Jetsam Kelpie Loam Mire Nettle Osprey
Pumice Quarry Rime Spindle Tansy Umber Vole Whimbrel Xylo Yew Zircon Acorn
Bittern Coppice Dorado Egret Fallow Gorse Hazel Inkwell Jackdaw Kittiwake
Linnet Merle Nightjar Ouzel Pipit Redstart Siskin Turnstone Wheatear Anvil
Barrow Cinnabar Delve Ember_9 Furrow Glint Hearth Ivory Jasper Knoll Lattice
Meridian Nimbus Onyx Parsley Quartz Rowan Saffron Teasel Ursa Verbena Willow
`
	.trim()
	.split(/\s+/)
const COUNTRIES = ['SE', 'DE', 'US', 'FR', 'PL', 'GB', 'NL', 'CA', 'BR', 'FI']

export type Room = {
	title: string
	map: string
	players: number
	spectators?: number
	max: number
	/** How many teams the players are split over; one, against an AI. */
	teams?: number
	/** What sets it apart: a game on, a password, a lock. */
	is?: 'running' | 'passworded' | 'locked'
}

function user(
	name: string,
	at: number,
	battleId: number | null,
	over: Partial<UserView> = {},
): UserView {
	return {
		name,
		country: COUNTRIES[at % COUNTRIES.length] ?? '??',
		userId: 1000 + at,
		lobbyClient: at % 3 === 0 ? 'modlobby' : 'Chobby',
		status: {
			inGame: false,
			away: false,
			rank: (at * 5) % 8,
			moderator: false,
			bot: false,
		},
		battleStatus: null,
		battleId,
		...over,
	}
}

function dealName(at: number): string {
	const name = NAMES[at]
	if (!name) throw new Error('more people than names: add some')
	return name
}

/** The `index`th in a lobby: the players first, then whoever watches. */
function seat(index: number, room: Room): BattleStatusView {
	const player = index < room.players
	return {
		ready: player && index % 5 !== 3,
		team: index,
		allyTeam: player ? index % (room.teams ?? 1) : 0,
		player,
		handicap: 0,
		sync: 'synced',
		side: index % 2,
	}
}

/**
 * One server's session: its lobbies, everyone in them, and us -- in the lobby
 * `mine` names, first in line, or in none. `skip` deals the names from
 * further down the list, so two servers do not share people.
 */
export function session(
	server: string,
	rooms: Room[],
	{ skip = 0, mine }: { skip?: number; mine?: string } = {},
): ServerSnapshot {
	let dealt = skip
	const users: UserView[] = []
	const battles = rooms.map((room, at): BattleView => {
		const id = 100 + skip + at
		const founder = `Host[EU${at + 1}]`
		const members = Array.from(
			{ length: room.players + (room.spectators ?? 0) },
			(_, index) => {
				const ours = room.title === mine && index === 0
				const name = ours ? ME : dealName(dealt++)
				users.push(
					user(name, dealt, id, {
						// The server says how people sit in our own lobby alone.
						battleStatus: room.title === mine ? seat(index, room) : null,
					}),
				)
				return name
			},
		)
		const host = user(founder, 0, id, { lobbyClient: 'SPADS' })
		users.push({
			...host,
			status: { ...host.status, bot: true, inGame: room.is === 'running' },
		})
		return {
			id,
			founder,
			ip: '',
			port: 0,
			maxPlayers: room.max,
			passworded: room.is === 'passworded',
			locked: room.is === 'locked',
			mapHash: '',
			mapName: room.map,
			engineName: 'Recoil',
			engineVersion: '2026.07.04',
			title: room.title,
			gameName: 'Beyond All Reason test-31134-8b3ae4c',
			members: [founder, ...members].sort(),
			// The host's bot watches too.
			spectatorCount: 1 + (room.spectators ?? 0),
			playerCount: room.players,
			layout: null,
			bots: [],
			startRects: [],
			queue: [],
		}
	})
	if (mine === undefined) users.push(user(ME, 0, null))
	return {
		server,
		phase: 'ready',
		retryIn: null,
		me: ME,
		users,
		battles,
		myBattle: null,
		gameRunning: null,
		channels: [],
		friends: { friends: [], requests: [], sent: [], ignored: [] },
		parties: { mine: null, invites: [] },
	}
}
