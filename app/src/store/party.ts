import { raise } from '../ipc/alerts'
import type { BattleView } from '../ipc/bindings/BattleView'
import type { PartiesView } from '../ipc/bindings/PartiesView'
import { api, describeError } from '../ipc/client'
import { listed, news } from '../lib/party'
import { pushNotice } from './chat'
import { joinRoom } from './gates'
import { lobby } from './lobby'

type Action = Parameters<typeof api.partyAction>[1]

/**
 * Asks the server for something about a party. Nothing is drawn as done
 * until the server says so, to us as to everyone else in the party; a
 * failure here is the server's or the network's, so it is a warning.
 */
export async function partyAct(
	server: string,
	action: Action,
	target = '',
): Promise<void> {
	try {
		await api.partyAction(server, action, target)
	} catch (error) {
		pushNotice('warning', `party: ${describeError(error)}`, server)
	}
}

/**
 * Goes to the lobby somebody is in. One with a password is the host's
 * business: the list is where a password is asked for. A join the server
 * refuses is said, and leaves the page where it was.
 */
export async function visit(server: string, room: BattleView): Promise<void> {
	if (room.passworded) {
		pushNotice('info', `${room.title} needs a password`)
		location.hash = '#/battles'
		return
	}
	try {
		await joinRoom(server, room.id, null)
	} catch (error) {
		pushNotice('warning', `cannot join ${room.title}: ${describeError(error)}`)
		return
	}
	location.hash = '#/room'
}

/**
 * Says what a change to the parties holds that is news, as loudly as the
 * settings ask: an invitation, with the button that accepts it, and whoever
 * joined ours. An invitation left alone stays where the nav shows it, and
 * so does one from people who are all `ignored`: they do not get to ring.
 */
export function announce(
	server: string,
	before: PartiesView | null,
	after: PartiesView | null,
	me: string | null,
	ignored: readonly string[],
): void {
	const { invited, joined } = news(before, after, me)
	for (const party of invited) {
		if (party.members.every((name) => ignored.includes(name))) continue
		void raise('party', `${listed(party.members)} invited you to a party`, {
			server,
			action: {
				label: 'Accept',
				run: () => void partyAct(server, 'accept', party.id),
				still: () =>
					lobby.servers[server]?.parties?.invites.some(
						(asking) => asking.id === party.id,
					) ?? false,
			},
		})
	}
	for (const name of joined)
		void raise('party', `${name} joined your party`, { server })
}
