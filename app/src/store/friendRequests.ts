import { raise } from '../ipc/alerts'
import { api, describeError } from '../ipc/client'
import { pushNotice } from './chat'

/** More at once than are worth a line each: one line says how many. */
const MANY = 3

/**
 * Says each friend request once per run. The listing comes again on every
 * login and reconnect, and the same names in it are not news; what has been
 * said stays said until modlobby starts again.
 */
export function createAnnouncer(
	say: (server: string, names: readonly string[]) => void,
): (server: string, requests: readonly string[]) => void {
	const told = new Set<string>()
	return (server, requests) => {
		const fresh = requests.filter((name) => !told.has(`${server} ${name}`))
		for (const name of fresh) told.add(`${server} ${name}`)
		if (fresh.length > 0) say(server, fresh)
	}
}

function say(server: string, names: readonly string[]): void {
	if (names.length > MANY) {
		void raise(
			'friendRequest',
			`${names.length} people want to be friends; answer them on the Chat page`,
			{ server },
		)
		return
	}
	for (const name of names)
		void raise('friendRequest', `${name} wants to be friends`, {
			server,
			action: {
				label: 'Accept',
				run: () =>
					void api
						.friendAction(server, 'accept', name)
						.catch((error) =>
							pushNotice('warning', `accept: ${describeError(error)}`, server),
						),
			},
		})
}

export const announceRequests = createAnnouncer(say)
