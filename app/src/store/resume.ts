/**
 * Coming back from an update's restart to where the player was: the view at
 * once, the lobby as soon as Rust has rejoined it (`resume.rs`), and after
 * that what was being filmed.
 */
import { createSignal } from 'solid-js'
import type { Resumed } from '../ipc/bindings/Resumed'
import type { ResumedLobby } from '../ipc/bindings/ResumedLobby'
import { api, describeError } from '../ipc/client'
import { LAN } from '../lan/lan'
import { pushNotice } from './chat'
import { leaveArrivalToRust } from './join'
import { lobby, roomServer } from './lobby'
import { starting } from './session'
import { goOnLater } from './wrapped'

/**
 * An address as the app writes one. The view was read from a file, and the
 * router trips over an address it cannot decode.
 */
const ADDRESS = /^\/[\w/-]*(\?[^#]*)?$/

/**
 * How long after Rust's answer the lobby may take to show: the answer comes
 * by itself, and what is in the lobby by the channel everything else does.
 */
const SHOWS_WITHIN = 1_000

const [returning, setReturning] = createSignal<ResumedLobby | null>(null)

/**
 * The lobby on its way back, while there is one to wait for: not once we are
 * in a lobby, nor while no login to its server is under way or to come. On the
 * local network that login waits for the host to be heard, which Rust gives a
 * minute at most.
 */
export function rejoining(): ResumedLobby | null {
	const back = returning()
	if (back === null || roomServer() !== undefined) return null
	const session = lobby.servers[back.server]
	const coming =
		starting() ||
		back.server === LAN ||
		(session !== undefined &&
			(session.phase !== null || session.retryAt !== null))
	return coming ? back : null
}

/**
 * Opens the page where the player was. Called ahead of the first draw, so no
 * other view is seen first; an address no view has falls to the default one
 * (`App`).
 */
export async function resume(resumed: Resumed): Promise<void> {
	if (ADDRESS.test(resumed.view))
		history.replaceState(null, '', `#${resumed.view}`)
	setReturning(resumed.lobby)
	leaveArrivalToRust(resumed.lobby)
	try {
		const notice = await api.rejoined()
		if (notice !== null) pushNotice('info', notice)
		else await new Promise((shown) => setTimeout(shown, SHOWS_WITHIN))
	} catch (error) {
		pushNotice('warning', describeError(error))
	}
	setReturning(null)
	if (roomServer() === undefined) leaveArrivalToRust(null)
	// Not before: the seat we come back to holds it.
	goOnLater(resumed.generation)
}
