import { api } from '../../ipc/client'
import { battleKey } from '../../lib/battles'
import type { Running } from '../../lib/running'
import { BATTLE_ROOM } from '../../store/chat'
import { playsOnline } from '../../store/build'
import {
	anyConnected,
	lobby,
	myRoom,
	roomServer,
	roomSession,
	sessions,
} from '../../store/lobby'
import { rejoining } from '../../store/resume'
import { running } from '../../store/running'
import type { RoomCaps, RoomModel } from './model'

/** A room on the server: someone else's, run by SPADS, full of people. */
const ONLINE: RoomCaps = {
	spads: true,
	// Even a boss's word is SPADS's to apply.
	runs: false,
	chat: true,
	ready: true,
	// SPADS starts the game; what this end does is join the one that started.
	startsGame: false,
	tellsBots: 'own',
	leave: true,
	// The host's room, and `!map` is how anyone asks it to change.
	picksContent: false,
	// Read at draw time rather than fixed here: the answer arrives from the
	// shell a moment after the window does.
	get plays() {
		return playsOnline()
	},
	// Somebody else's room; there is nothing of ours here to open.
	opensToLan: false,
}

/**
 * The room we are in on the server.
 *
 * A thin reading of the mirrored state, so that what the room draws is what it
 * has always drawn -- this exists to be swapped for another implementation,
 * not to change anything.
 */
export function onlineRoom(): RoomModel {
	return {
		battle: () => myRoom(),
		my: () => roomSession()?.myBattle ?? null,
		users: () => roomSession()?.users ?? {},
		me: () => roomSession()?.me ?? null,
		content: () => lobby.content,
		check: () => lobby.contentCheck,
		running: () => roomSession()?.gameRunning ?? null,
		started,
		exit,
		log: BATTLE_ROOM,
		place: roomServer,
		caps: ONLINE,
		io: {
			...api,
			renameRoom: (title) => api.sayBattle(`!rename ${title}`),
			setMap: (name) => api.sayBattle(`!map ${name}`),
			setStartPos: (startPos) => api.sayBattle(`!set startPosType ${startPos}`),
			setBotOption: (name, key, value) => {
				const bot = myRoom()?.bots.find((held) => held.name === name)
				const { [key]: _, ...others } = bot?.options ?? {}
				return tellBot(
					name,
					value === '' ? others : { ...others, [key]: value },
				)
			},
			tellBot,
		},
		// A preset is read from and written to a room, so outside one there is
		// nothing to offer -- which is what greys Save and Load on the page.
		presets: () => (myRoom() === undefined ? null : api),
	}
}

/**
 * The BAR plugin's own command, as BAR's lobby sends it. It takes the whole set
 * and keeps nothing of the one before, and only from whoever added the AI. The
 * host says back what it kept, which is where the room's record comes from.
 */
function tellBot(name: string, options: Record<string, string>): Promise<void> {
	return api.sayBattle(`!aiProfile ${name} ${JSON.stringify(options)}`)
}

function started(): Running | null {
	const server = roomServer()
	const id = roomSession()?.gameRunning?.id
	if (server === undefined || id === undefined) return null
	return running()[battleKey(server, id)] ?? null
}

function exit(): string | null {
	// Rust is putting us back in it, after an update's restart.
	if (rejoining() !== null) return null
	// No connection at all -- logged out, or a launch that reopened on a stale
	// `#/room` hash. Either way there is no room here to be in. Waiting for
	// `ready` instead would leave an empty shell on screen indefinitely.
	if (!anyConnected()) return '/'
	// Connected and in no room. Gated on every session being `ready` so a
	// reconnect, which has not replayed `myBattle` yet, does not throw you out
	// of the room you are standing in — whichever server it is on.
	const settled = sessions().every(
		([, session]) => session.phase === null || session.phase === 'ready',
	)
	if (settled && roomServer() === undefined) return '/battles'
	return null
}
