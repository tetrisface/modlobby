import type { BattleView } from '../ipc/bindings/BattleView'
import type { LanRoomView } from '../ipc/bindings/LanRoomView'
import { api } from '../ipc/client'
import { battleKey, type Row } from '../lib/battles'
import { serverId } from '../lib/servers'
import { roomServer } from '../store/lobby'
import type { RoomCaps, RoomModel } from '../views/room/model'
import { onlineRoom } from '../views/room/online'
import { lanApi } from './api'

/** The servers entry that is the local network, as `serverId` names it. */
export const LAN = 'lan'

export const isLan = (entry: { host: string }): boolean =>
	serverId(entry.host) === LAN

/**
 * What a LAN room may do, for whoever is in it.
 *
 * Nobody hosts it but a person, so the SPADS surfaces are off. The founder
 * runs it: the room obeys their word alone (`crates/lan` `Room::command`),
 * and they start the game, since it is their engine that runs it. Everyone
 * else changes only their own seat and their own AIs. Two readings are live,
 * because who the founder is arrives with the room.
 *
 * The game and engine are the ones it was opened with, and an AI keeps no
 * options of its own here, so nobody picks content.
 *
 * Nobody is waiting on a ready flag either -- the founder presses Start when
 * they like -- so there is no button for one, and the room reports everyone
 * ready rather than leaving a red mark beside every name.
 */
export function lanCaps(founder: () => boolean): RoomCaps {
	return {
		spads: false,
		get runs() {
			return founder()
		},
		chat: true,
		ready: false,
		get startsGame() {
			return founder()
		},
		leave: true,
		picksContent: false,
		// Our own host takes no command for it, and `ADDBOT` has no room for it.
		tellsBots: 'none',
		plays: true,
		// Already open; this is what the button makes.
		opensToLan: false,
	}
}

/**
 * The room on the LAN: the online room, read the same way, with the two
 * things that differ. Starting is the host's engine coming up as the game
 * server, not a request to a host; and the title is the one the room was
 * opened with.
 */
export function lanRoom(): RoomModel {
	const base = onlineRoom()
	const founder = () => {
		const battle = base.battle()
		const me = base.me()
		return !!battle && me !== null && battle.founder === me
	}
	return {
		...base,
		caps: lanCaps(founder),
		io: {
			...base.io,
			launch: () => (founder() ? lanApi.start() : api.launch()),
			renameRoom: () =>
				Promise.reject(
					new Error('a room on the LAN keeps the name it opened with'),
				),
		},
	}
}

/** The room we joined, on a server or on the LAN. */
export const joinedRoom = (): RoomModel =>
	roomServer() === LAN ? lanRoom() : onlineRoom()

/**
 * Rooms heard on the network as rows of the battle list, tagged with the LAN
 * server. The one we are in is left out: the session lists it already, as
 * the room it is, and a second row would be the same room twice.
 */
export function lanRows(
	rooms: readonly LanRoomView[],
	inRoom: { founder: string; title: string } | null,
): Row[] {
	return rooms
		.filter(
			(room) =>
				inRoom === null ||
				room.host !== inRoom.founder ||
				room.title !== inRoom.title,
		)
		.map((room) => ({
			server: LAN,
			key: battleKey(LAN, room.id),
			battle: battleOf(room),
			running: false,
			hasFriend: false,
			refusedAtGate: false,
			// Nobody on the LAN has a server-given rank.
			chev: null,
			modded: false,
			// A found room's host is a person, and `battleOf` counts no watchers.
			spectators: 0,
		}))
}

/** What the list draws a found room as, before anybody has joined it. */
function battleOf(room: LanRoomView): BattleView {
	return {
		id: room.id,
		founder: room.host,
		ip: room.address,
		port: room.port,
		maxPlayers: room.maxPlayers,
		passworded: room.passworded,
		locked: false,
		mapHash: '0',
		mapName: room.map,
		engineName: 'Recoil',
		engineVersion: room.engineVersion,
		title: room.title,
		gameName: room.game,
		members: [room.host],
		spectatorCount: 0,
		playerCount: room.players,
		layout: null,
		bots: [],
		startRects: [],
		queue: [],
	}
}
