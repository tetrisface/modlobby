import { api } from '../ipc/client'
import { pushNotice } from '../store/chat'

/**
 * The sandbox refused a game other than BAR: said once, with the way on,
 * running that game outside the sandbox from now on (Settings › Mods lists
 * it, with Revoke). The player presses Play again after.
 */
export function offerRunOutside(game: string, label: string, text: string) {
	pushNotice('error', text, null, {
		label: `Run ${label} outside the sandbox`,
		run: () => {
			api.runGameOutsideSandbox(game, label).catch(() => {})
		},
	})
}

/** A launch error the runtime has already told the view about, with its offer. */
export const refusedBySandbox = (error: unknown) =>
	(error as { code?: string } | null)?.code === 'sandboxRefused'
