import { joiner } from '../../lib/vote'
import type { RoomModel } from './model'

/** Whether we sit, by our own newest word ahead of the server's. */
export function isSeated(room: RoomModel): boolean {
	const me = room.me()
	const status = me === null ? undefined : room.users()[me]?.battleStatus
	return room.my()?.seatOnItsWay?.player ?? status?.player ?? false
}

/** Whether a SPADS command brings our engine up once it is run. */
function engages(room: RoomModel, command: string): boolean {
	// For the others, while we watch.
	if (/^(force)?start(\s|$)/i.test(command)) return isSeated(room)
	const me = room.me()
	return me !== null && joiner(command, me) === me
}

/**
 * Whether a line said in the lobby puts us in a game: a start while we sit, a
 * seat, or a yes to a vote for either. Known by the commands the lobby's own
 * buttons send, whoever types them; SPADS's shorthands (`!y`) are not.
 */
export function putsUsInGame(room: RoomModel, line: string): boolean {
	const said = line.trim()
	// A skirmish answers `!start` itself. A LAN lobby only says to press Start.
	if (!room.caps.spads)
		return !room.caps.chat && /^!(force)?start\b/i.test(said)
	if (/^\$joinq\b/i.test(said)) return !isSeated(room)
	if (/^!vote\s+y(es?)?$/i.test(said))
		return engages(room, room.my()?.vote?.command ?? '')
	const command = /^!(?:(?:cv|callvote)\s+)?(.+)/i.exec(said)?.[1]
	return command !== undefined && engages(room, command)
}
