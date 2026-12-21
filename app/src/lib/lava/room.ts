/**
 * A room's lava ratings, kept current while the page shows the room.
 *
 * Asked again whenever who is in the room or its tweaks change, and once a
 * minute besides. Each ask stays on this machine: the app holds the mirrored
 * document and re-checks it with the server at its own pace (`crates/lava`).
 */

import { type Accessor, createEffect, createSignal, onCleanup } from 'solid-js'
import type { LavaMember } from '../../ipc/bindings/LavaMember'
import type { LavaRoom } from '../../ipc/bindings/LavaRoom'

export const LAVA_REFRESH_MS = 60_000

/** What, when it changes, makes the answer worth asking for again. */
export type LavaKey = () => string

export function createLavaRoom(
	key: LavaKey,
	ask: () => Promise<LavaRoom | null>,
): Accessor<LavaRoom | null> {
	const [lava, setLava] = createSignal<LavaRoom | null>(null)
	let latest = 0
	const refresh = async () => {
		const asked = ++latest
		try {
			const answer = await ask()
			// A slower, older answer never overwrites a newer one.
			if (asked === latest) setLava(answer)
		} catch {
			if (asked === latest) setLava(null)
		}
	}
	createEffect(() => {
		key()
		void refresh()
	})
	const timer = setInterval(() => void refresh(), LAVA_REFRESH_MS)
	onCleanup(() => clearInterval(timer))
	return lava
}

/** Lookup by name, for rows. */
export function memberOf(
	lava: LavaRoom | null,
	name: string,
): LavaMember | undefined {
	return lava?.members.find((member) => member.name === name)
}
